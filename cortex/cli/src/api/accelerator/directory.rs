use super::*;

const MAX: u64 = 4 << 20;

#[derive(serde::Serialize, serde::Deserialize)]
struct Table {
	data: Value,
	scope: Value,
	rows: Vec<Value>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(in crate::api) struct Directory {
	has_image: bool,
	tables: BTreeMap<String, Table>,
}

impl Directory {
	fn capture(&mut self, ctx: &Context, query: &Query, cmd: &str, mut args: Value) -> Result<()> {
		query.check()?;
		if args["view"] != "overview" {
			args["page_size"] = json!(4096);
		}
		let mut q = Query::new(cmd, args, Value::Null)?;
		q.deadline = query.deadline;
		let page = match cmd {
			"info" => catalog::run(ctx, &q)?,
			_ => analysis::run(ctx, &q)?,
		};
		if page.next.is_some() || (q.view("") != "overview" && !page.warnings.is_empty()) || page.rows.len() > q.max_bytes {
			return Ok(());
		}
		let rows = serde_json::from_slice(&[b"[".as_slice(), &page.rows, b"]"].concat())?;
		self.tables.insert(
			q.key,
			Table {
				data: page.data,
				scope: page.scope,
				rows,
			},
		);
		Ok(())
	}
}

fn tag(ctx: &Context, magic: &[u8], at: u64, bytes: &[u8]) -> [u8; 32] {
	let mut hash = Sha256::new();
	hash.update(magic);
	hash.update(ctx.identity.as_bytes());
	hash.update(at.to_le_bytes());
	hash.update(bytes);
	hash.finalize().into()
}

pub(super) fn write(ctx: &Context, q: &Query, file: &mut File, at: u64) -> Result<()> {
	let index = ctx.index()?;
	let mut directory = Directory {
		has_image: index.has_static_image()?,
		tables: BTreeMap::new(),
	};
	for view in ["overview", "threads", "invocations"] {
		directory.capture(ctx, q, "info", json!({"view":view}))?;
	}
	for group in ["module", "thread"] {
		directory.capture(ctx, q, "stats", json!({"group":group}))?;
	}
	if let [thread] = index.status().threads.as_slice() {
		directory.capture(ctx, q, "info", json!({"view":"invocations","tid":thread.tid}))?;
		directory.capture(ctx, q, "stats", json!({"group":"module","tid":thread.tid}))?;
	}
	let mut bytes = serde_json::to_vec(&directory)?;
	if bytes.len() as u64 > MAX {
		directory.tables.retain(|_, table| table.rows.is_empty());
		bytes = serde_json::to_vec(&directory)?;
	}
	if bytes.len() as u64 > MAX {
		return Err(error("RESOURCE_EXHAUSTED", "Index directory too large"));
	}
	file.write_all(&bytes)?;
	file.write_all(&tag(ctx, MAGIC, at, &bytes))?;
	file.write_all(&(bytes.len() as u32).to_le_bytes())?;
	file.flush()?;
	Ok(())
}

pub(super) fn offset(file: &mut File) -> io::Result<u64> {
	let end = file.seek(SeekFrom::End(-4))?;
	let mut buf = [0; 4];
	file.read_exact(&mut buf)?;
	let len = u32::from_le_bytes(buf) as u64;
	end.checked_sub(32 + len)
		.filter(|_| len <= MAX)
		.ok_or_else(|| io::ErrorKind::InvalidData.into())
}

pub(super) fn read(ctx: &Context, path: &Path) -> Result<Directory> {
	let mut file = File::open(path)?;
	let at = offset(&mut file)?;
	let mut magic = [0; MAGIC.len()];
	file.rewind()?;
	file.read_exact(&mut magic)?;
	let mut data = Vec::new();
	file.seek(SeekFrom::Start(at))?;
	file.take(MAX + 36).read_to_end(&mut data)?;
	if (magic != MAGIC && magic != LEGACY) || data.len() < 36 {
		return Err(error("CORRUPT_INPUT", "Invalid search directory"));
	}
	let (bytes, footer) = data.split_at(data.len() - 36);
	if tag(ctx, &magic, at, bytes) != footer[..32] {
		return Err(error("CORRUPT_INPUT", "Search directory checksum mismatch"));
	}
	Ok(serde_json::from_slice(bytes)?)
}

impl Context {
	fn directory(&self) -> Result<Option<&Directory>> {
		if !self.so.is_empty() || self.reader()?.archive_version() != Some(5) {
			return Ok(None);
		}
		Ok(self.directory.get_or_init(|| read(self, &path(self)).ok()).as_ref())
	}

	pub fn has_static_image(&self) -> Result<bool> {
		if let Some(dir) = self.directory()? {
			return Ok(dir.has_image);
		}
		Ok(self.index()?.has_static_image()?)
	}
}

pub(in crate::api) fn lookup(ctx: &Context, q: &Query) -> Result<Option<Page>> {
	let eligible = match q.cmd.as_str() {
		"info" => !q.flag("fast") && matches!(q.view(""), "overview" | "threads" | "invocations"),
		"stats" => matches!(q.s("group"), Some("module" | "thread")) && q.u("start").is_none() && q.u("end").is_none(),
		_ => false,
	};
	if !eligible {
		return Ok(None);
	}
	let Some(dir) = ctx.directory()? else {
		return Ok(None);
	};
	let Some(table) = dir.tables.get(&q.key) else {
		return Ok(None);
	};
	let mut page = Page::new(table.data.clone());
	page.scope = table.scope.clone();
	if q.cmd == "info" && q.view("") == "overview" {
		let session = ctx.reader()?.session_info();
		page.data["capture"] = catalog::capture(session);
		page.data["counts"]["capture_steps"] = catalog::capture_steps(session);
		page.data["counts"]["symbols"] = json!(ctx.symbol_count()?.map(|n| n.to_string()));
		page.data["index"]["revision"] = ctx.source()["trace_id"].clone();
		page.data["index"]["rules_version"] = json!("2");
		catalog::symbol_status(ctx, &mut page)?;
	}
	if q.shape.list() {
		page.list(q, table.rows.len(), |i| Ok(table.rows[i].clone()))?;
	}
	Ok(Some(page))
}
