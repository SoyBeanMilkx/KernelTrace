use super::*;
mod directory;
use cortex_core::engine::index::TRACE_PAGE_SIZE;
use cortex_core::engine::search_index::{COLUMNS, Events, Key, LEGACY_COLUMNS};
pub(super) use directory::{Directory, lookup};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Seek, SeekFrom};

const CHUNK: usize = 16384;
const LEGACY: &[u8] = b"CORTEX-SEARCH\x01";
const MAGIC: &[u8] = b"CORTEX-SEARCH\x02";

fn path(ctx: &Context) -> PathBuf {
	let mut name = ctx.path.as_os_str().to_owned();
	name.push(".cidx");
	PathBuf::from(name)
}

struct Layout {
	header: Vec<u8>,
	columns: usize,
	threads: Vec<(u32, usize)>,
	size: u64,
	steps: u64,
}

impl Layout {
	fn new(ctx: &Context, index: &TraceIndex, magic: &[u8]) -> Self {
		let mut header = magic.to_vec();
		let columns = if magic == LEGACY { LEGACY_COLUMNS } else { COLUMNS };
		let mut hash = Sha256::new();
		hash.update(ctx.identity.as_bytes());
		hash.update((TRACE_PAGE_SIZE as u64).to_le_bytes());
		let mut threads = Vec::new();
		let mut size = (MAGIC.len() + 32) as u64;
		let mut steps = 0;
		for t in index.status().threads {
			let blocks = t.step_count.div_ceil(TRACE_PAGE_SIZE as u64) as usize;
			hash.update(t.tid.to_le_bytes());
			hash.update(t.step_count.to_le_bytes());
			threads.push((t.tid, blocks));
			size += (blocks.div_ceil(64) * 8 + blocks.div_ceil(CHUNK) * 32) as u64 * columns as u64;
			steps += t.step_count;
		}
		header.extend_from_slice(&hash.finalize());
		Self {
			header,
			columns,
			threads,
			size,
			steps,
		}
	}

	fn chunks(&self) -> impl Iterator<Item = (u32, usize, usize)> + '_ {
		self.threads.iter().flat_map(|&(tid, blocks)| {
			(0..blocks)
				.step_by(CHUNK)
				.map(move |start| (tid, start, (blocks - start).min(CHUNK)))
		})
	}

	fn open(&self, mut file: File) -> io::Result<File> {
		file.rewind()?;
		let mut header = vec![0; self.header.len()];
		file.read_exact(&mut header)?;
		if header != self.header || directory::offset(&mut file)? != self.size {
			return Err(io::ErrorKind::InvalidData.into());
		}
		file.seek(SeekFrom::Start(self.header.len() as u64))?;
		Ok(file)
	}

	fn write(&self, index: &TraceIndex, q: &Query, file: &mut File) -> Result<[u8; 32]> {
		let mut output = BufWriter::with_capacity(1 << 20, file);
		output.write_all(&self.header)?;
		let mut hash = Sha256::new();
		let mut offset = self.header.len() as u64;
		for (tid, start, count) in self.chunks() {
			let mut rows = Vec::with_capacity(count.div_ceil(64));
			for i in (0..count).step_by(1024) {
				q.check()?;
				rows.extend(index.search_columns(tid, start + i, (count - i).min(1024))?);
			}
			let mut bytes = Vec::with_capacity(rows.len() * 8);
			for column in 0..COLUMNS {
				bytes.clear();
				for row in &rows {
					bytes.extend_from_slice(&row[column].to_le_bytes());
				}
				let tag = checksum(&self.header, offset, &bytes);
				output.write_all(&tag)?;
				output.write_all(&bytes)?;
				hash.update(tag);
				hash.update(&bytes);
				offset += (32 + bytes.len()) as u64;
			}
		}
		output.flush()?;
		Ok(hash.finalize().into())
	}

	fn verify(&self, temp: &Path, expected: [u8; 32], q: &Query) -> Result<()> {
		let mut input = BufReader::with_capacity(1 << 20, self.open(File::open(temp)?)?.take(self.size - self.header.len() as u64));
		let mut hash = Sha256::new();
		loop {
			q.check()?;
			let bytes = input.fill_buf()?;
			if bytes.is_empty() {
				break;
			}
			hash.update(bytes);
			let len = bytes.len();
			input.consume(len);
		}
		if <[u8; 32]>::from(hash.finalize()) != expected {
			return Err(error("CORRUPT_INPUT", "Search index verification failed"));
		}
		Ok(())
	}

	fn read(&self, mut input: File, query: &Query, columns: &[usize], events: &[usize]) -> Result<BTreeMap<u32, Vec<u64>>> {
		let mut offset = self.header.len() as u64;
		let mut result = BTreeMap::new();
		for (tid, start, count) in self.chunks() {
			query.check()?;
			let words = count.div_ceil(64);
			let stride = (32 + words * 8) as u64;
			if query.n("tid").is_none_or(|id| id == tid) {
				let mask = result.entry(tid).or_insert_with(Vec::new);
				let base = start / 64;
				mask.resize(base + words, u64::MAX);
				let mut bytes = vec![0; stride as usize];
				let mut event_bits = vec![0; if events.is_empty() { 0 } else { words }];
				for &column in columns.iter().chain(events) {
					let pos = offset + column as u64 * stride;
					input.seek(SeekFrom::Start(pos))?;
					input.read_exact(&mut bytes)?;
					let (tag, bits) = bytes.split_at(32);
					if checksum(&self.header, pos, bits) != tag {
						return Err(error("CORRUPT_INPUT", "Search index checksum mismatch"));
					}
					let values = bits.as_chunks::<8>().0.iter().copied().map(u64::from_le_bytes);
					if events.contains(&column) {
						for (word, value) in event_bits.iter_mut().zip(values) {
							*word |= value;
						}
					} else {
						for (word, value) in mask[base..].iter_mut().zip(values) {
							*word &= value;
						}
					}
				}
				for (word, value) in mask[base..].iter_mut().zip(event_bits) {
					*word &= value;
				}
			}
			offset += self.columns as u64 * stride;
		}
		Ok(result)
	}
}

fn checksum(header: &[u8], offset: u64, bits: &[u8]) -> [u8; 32] {
	Sha256::new()
		.chain_update(header)
		.chain_update(offset.to_le_bytes())
		.chain_update(bits)
		.finalize()
		.into()
}

pub(super) fn build(ctx: &Context, q: &Query) -> Result<Page> {
	if ctx.reader()?.archive_version() != Some(5) {
		return Err(invalid("--accelerate requires an existing ATR v5 archive"));
	}
	let name = path(ctx);
	if name.try_exists()? {
		return Err(
			error("OUTPUT_EXISTS", "Search index already exists").details(json!({"path":name,"committed":false}))
		);
	}
	let dir = name
		.parent()
		.filter(|p| !p.as_os_str().is_empty())
		.unwrap_or(Path::new("."));
	let index = ctx.index()?;
	let layout = Layout::new(ctx, index, MAGIC);
	let mut temp = tempfile::NamedTempFile::new_in(dir)?;
	let digest = layout.write(index, q, temp.as_file_mut())?;
	directory::write(ctx, q, temp.as_file_mut(), layout.size)?;
	let temp = temp.into_temp_path();
	layout.verify(&temp, digest, q)?;
	directory::read(ctx, &temp)?;
	let size = temp.metadata()?.len();
	let blocks = layout.threads.iter().map(|(_, len)| len).sum::<usize>();
	let page = Page::new(json!({
		"kind":"search","path":name,"version":2,"file_bytes":size.to_string(),"origin_source_id":ctx.source()["source_id"],
		"indexed_steps":layout.steps.to_string(),"blocks":blocks.to_string(),"verified":true,"committed":true
	}));
	q.preflight(ctx, &page)?;
	temp.persist_noclobber(name).map_err(|e| e.error)?;
	Ok(page)
}

pub(super) struct Candidates {
	key: String,
	cidx: &'static str,
	address: bool,
	masks: BTreeMap<u32, Vec<u64>>,
}

impl Candidates {
	pub fn load<'a>(
		ctx: &'a Context,
		q: &Query,
		page: &mut Page,
		register: Option<usize>,
		events: Events,
	) -> Result<std::cell::Ref<'a, Self>> {
		if ctx.candidates.borrow().as_ref().is_none_or(|saved| saved.key != q.key) {
			ctx.candidates.replace(Some(Self::build(ctx, q, register, events.columns())?));
		}
		let cached = std::cell::Ref::map(ctx.candidates.borrow(), |v| v.as_ref().unwrap());
		page.data["search_index"] = json!(if cached.address { "used" } else { cached.cidx });
		page.data["address_index"] = json!(if cached.address { "used" } else { "unused" });
		page.data["cidx"] = json!(cached.cidx);
		Ok(cached)
	}

	fn read(&mut self, ctx: &Context, index: &TraceIndex, q: &Query, mut keys: Vec<Key>, mut events: Vec<usize>) -> Result<()> {
		let mut file = File::open(path(ctx))?;
		let mut magic = [0; MAGIC.len()];
		file.read_exact(&mut magic)?;
		if magic == LEGACY {
			keys.retain(|key| key.legacy());
			events.clear();
		} else if magic != MAGIC {
			return Err(error("CORRUPT_INPUT", "Unknown search index format"));
		}
		let layout = Layout::new(ctx, index, &magic);
		let file = layout.open(file)?;
		if !keys.is_empty() || !events.is_empty() {
			let mut columns: Vec<_> = keys.into_iter().flat_map(Key::columns).collect();
			columns.sort_unstable();
			columns.dedup();
			self.masks = layout.read(file, q, &columns, &events)?;
			self.cidx = "used";
		}
		Ok(())
	}

	fn build(ctx: &Context, q: &Query, register: Option<usize>, events: Vec<usize>) -> Result<Self> {
		let index = ctx.index()?;
		let mut keys = Vec::new();
		if let Some(id) = register {
			if let Some(value) = q.u("equals") {
				keys.push(Key::Equals(id, value));
			} else {
				keys.push(Key::Changed(id));
				if let Some(value) = q.u("changed_to") {
					keys.push(Key::ChangedTo(id, value));
				}
			}
		}
		if let Some(number) = q.n("svc") {
			keys.push(Key::Svc(number));
		}
		if let Some(pc) = q.u("pc")
			&& q.u("pc_end").is_none() {
			keys.push(Key::Pc(pc));
		}
		if let Some(insn) = q.n("insn") {
			keys.push(Key::Insn(insn));
		}
		if let Some(value) = q.u("value") {
			keys.push(Key::Value(value));
		}
		if let Some(byte) = q.n("byte") {
			keys.push(Key::Byte(byte as u8));
		}
		let mut candidates = Self { key: q.key.clone(), cidx: "unused", address: false, masks: BTreeMap::new() };
		if (!keys.is_empty() || !events.is_empty()) && index.archive_version() == Some(5)
			&& let Err(e) = candidates.read(ctx, index, q, keys, events) {
			candidates.cidx = match e.code {
				"NOT_FOUND" => "missing",
				"TIMEOUT" | "CANCELLED" => return Err(e),
				_ => "invalid",
			};
		}
		if let Some(address) = q.u("address")
			&& q.u("length").unwrap_or(1) <= 65536 {
			let last = address + (q.u("length").unwrap_or(1) - 1);
			for thread in index.status().threads {
				q.check()?;
				let tid = thread.tid;
				if q.n("tid").is_some_and(|n| n != tid) {
					continue;
				}
				q.prepare_memory(index, tid)?;
				let mask = index.address_blocks(tid, address, last, q.fold_address())?;
				candidates.address = true;
				if let Some(old) = candidates.masks.get_mut(&tid) {
					for (a, b) in old.iter_mut().zip(mask) {
						*a &= b;
					}
				} else {
					candidates.masks.insert(tid, mask);
				}
			}
		}
		Ok(candidates)
	}

	pub fn excluded(&self, tid: u32, block: usize) -> bool {
		self.masks
			.get(&tid)
			.is_some_and(|mask| mask[block / 64] & (1 << (block % 64)) == 0)
	}
}
