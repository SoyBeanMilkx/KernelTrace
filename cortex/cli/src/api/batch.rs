use super::*;
use std::fs::{File, OpenOptions};

struct Log {
	file: File,
	offset: u64,
}

impl Log {
	fn create(path: &str) -> Result<Self> {
		let mut options = OpenOptions::new();
		options.create_new(true).write(true);
		#[cfg(unix)]
		{
			use std::os::unix::fs::OpenOptionsExt;
			options.mode(0o600);
		}
		let file = options.open(path).map_err(|e| {
			if e.kind() == io::ErrorKind::AlreadyExists {
				error("OUTPUT_EXISTS", "Choose an unused --result-file path")
			} else {
				e.into()
			}
		})?;
		Ok(Self { file, offset: 0 })
	}

	fn append(&mut self, out: &mut dyn Write, bytes: &[u8], id: Option<&str>, cmd: Option<&str>, code: Option<&str>) -> Result<()> {
		self.file.write_all(bytes)?;
		self.file.flush()?;
		let receipt = json!({
			"schema_version":1, "id":id, "command":cmd, "ok":code.is_none(), "error_code":code,
			"offset":self.offset.to_string(), "bytes":bytes.len().to_string()
		});
		self.offset += bytes.len() as u64;
		writeln!(out, "{receipt}")?;
		out.flush()?;
		Ok(())
	}
}

fn batch_request(ctx: &mut Context, recent: &mut Option<Box<Context>>, q: &mut Query, out: &mut dyn Write) -> Result<()> {
	if let Some(path) = q.s("input").map(Path::new)
		&& path != ctx.path && !same_file::is_same_file(path, &ctx.path).unwrap_or(false) {
		return Err(error("SOURCE_MISMATCH", "args.input differs from the bound batch input"));
	}
	let Some(path) = q.s("other").map(Path::new) else {
		return stream(Some(ctx), q, out);
	};
	if let Some(bound) = &ctx.other {
		if !same_file::is_same_file(path, &bound.path)? {
			return Err(error("SOURCE_MISMATCH", "The diff path differs from the session --other"));
		}
		return stream(Some(ctx), q, out);
	}
	if recent.as_ref().is_none_or(|v| v.path != path && !same_file::is_same_file(&v.path, path).unwrap_or(false)) {
		let right = Context::open(path.to_owned(), Vec::new(), None, None, None)?;
		right.reader()?;
		*recent = Some(Box::new(right));
		ctx.analysis_cache.get_mut().take();
	}
	ctx.other = recent.take();
	let result = stream(Some(ctx), q, out);
	*recent = ctx.other.take();
	result
}

pub(super) fn run(context: &mut Option<Context>, options: &Query, out: &mut dyn Write) -> Result<i32> {
	const MAX: usize = 1 << 20;
	const BOM: &[u8] = b"\xef\xbb\xbf";
	let mut input = io::stdin().lock();
	let mut line = Vec::new();
	let mut status = 0;
	let mut recent = None;
	let mut log = options.s("result_file").map(Log::create).transpose()?;
	let mut buffer = Vec::new();
	loop {
		cancel::reset();
		line.clear();
		let cap = MAX + BOM.len() + 2;
		if input.by_ref().take(cap as u64).read_until(b'\n', &mut line)? == 0 {
			break;
		}
		let overflow = line.len() == cap && !line.ends_with(b"\n");
		if overflow {
			input.skip_until(b'\n')?;
		}
		if line.ends_with(b"\n") {
			line.pop();
		}
		if line.ends_with(b"\r") {
			line.pop();
		}
		let trimmed = line.trim_ascii_start();
		let body = trimmed.strip_prefix(BOM).unwrap_or(trimmed);
		let size = line.len() - (trimmed.len() - body.len());
		if !overflow && size <= MAX && body.trim_ascii().is_empty() {
			continue;
		}
		let value = if !overflow && size <= MAX {
			serde_json::from_slice::<Value>(body).ok()
		} else {
			None
		};
		let req = value.as_ref().unwrap_or(&Value::Null);
		let id = req["id"].as_str().filter(|s| (1..=128).contains(&s.len()));
		let cmd = req["command"].as_str().filter(|s| s.len() <= 64);
		let mut query = None;
		buffer.clear();
		let sink: &mut dyn Write = if log.is_some() { &mut buffer } else { &mut *out };
		let result = (|| {
			let bad = || error("INVALID_REQUEST", "Expected one JSON object with id, command and args");
			if req.as_object().is_none_or(|o| o.len() != 3) || !req["args"].is_object() {
				return Err(bad());
			}
			let cmd = cmd.ok_or_else(bad)?;
			let mut args = req["args"].clone();
			if cmd != "schema" && args.get("output").is_none() && options.s("output").is_some() {
				args["output"] = json!(options.output());
			}
			let q = query.insert(Query::new(cmd, args, json!(id.ok_or_else(bad)?))?);
			if q.cmd == "schema" {
				return stream(None, q, sink);
			}
			q.metrics |= options.flag("metrics");
			if options.flag("progress") {
				q.args["progress"] = json!(true);
			}
			if q.cmd == "session" && q.view("") == "close" {
				let ctx = context.as_mut().ok_or_else(|| error("SOURCE_REQUIRED", "No open session"))?;
				batch_request(ctx, &mut recent, q, sink)?;
				*context = None;
				recent = None;
				return Ok(());
			}
			if let Some(ctx) = context {
				return batch_request(ctx, &mut recent, q, sink);
			}
			let path = q.s("input").ok_or_else(|| error("SOURCE_REQUIRED", "Provide the batch input on startup or in args.input"))?;
			let mut ctx = open_input(PathBuf::from(path), options)?;
			batch_request(&mut ctx, &mut recent, q, sink)?;
			*context = Some(ctx);
			Ok(())
		})();
		let code = result.as_ref().err().map(|e| e.code);
		if let Err(e) = result {
			if failure(sink, cmd, &json!(id), context.as_ref(), query.as_ref(), e) == 5 && sink.flush().is_err() {
				return Ok(5);
			}
			status = 7;
		}
		if let Some(log) = &mut log {
			log.append(out, &buffer, id, cmd, code)?;
		}
	}
	Ok(status)
}
