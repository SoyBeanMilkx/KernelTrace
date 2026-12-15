use super::filter_columns::{self, Builder, Packed, Query, Summary};
use super::parsed::{Block, ParsedRow};
use rustc_hash::FxHasher;
use std::fs::File;
use std::hash::Hasher;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

pub(super) type Slot = OnceLock<Box<Entry>>;

pub(super) struct Entry {
	summary: Summary,
	offset: u64,
	size: usize,
	raw_len: usize,
	checksum: u64,
}

#[derive(Default)]
pub(super) struct Scratch {
	compressed: Vec<u8>,
	raw: Vec<u8>,
}

struct Store {
	file: BufWriter<File>,
	length: u64,
	position: u64,
	budget: u64,
}

pub(super) struct Cache {
	directory: PathBuf,
	store: Mutex<Option<Store>>,
	writable: AtomicBool,
}

fn checksum(data: &[u8]) -> u64 {
	let mut hash = FxHasher::default();
	hash.write(data);
	hash.finish()
}

impl Store {
	fn seek(&mut self, offset: u64) -> io::Result<()> {
		if self.position != offset {
			self.file.seek(SeekFrom::Start(offset))?;
			self.position = offset;
		}
		Ok(())
	}

	fn append(&mut self, directory: &Path, bytes: &[u8]) -> io::Result<u64> {
		let size = bytes.len() as u64;
		if self.budget < size {
			self.budget = fs2::available_space(directory)?.saturating_sub(2 << 30).min(64 << 20);
			if self.budget < size {
				return Err(io::ErrorKind::StorageFull.into());
			}
		}
		let offset = self.length;
		self.seek(offset)?;
		self.file.write_all(bytes)?;
		self.budget -= size;
		self.length += size;
		self.position = self.length;
		Ok(offset)
	}

	fn read(&mut self, offset: u64, bytes: &mut [u8]) -> io::Result<()> {
		self.seek(offset)?;
		self.file.flush()?;
		self.position = u64::MAX;
		self.file.get_mut().read_exact(bytes)?;
		self.position = offset + bytes.len() as u64;
		Ok(())
	}
}

impl Cache {
	pub fn new(directory: &Path) -> Self {
		let store = tempfile::tempfile_in(directory).ok().map(|file| Store {
			file: BufWriter::with_capacity(1 << 20, file),
			position: 0,
			length: 0,
			budget: 0,
		});
		Self {
			directory: directory.to_owned(),
			writable: AtomicBool::new(store.is_some()),
			store: Mutex::new(store),
		}
	}

	pub fn writable(&self) -> bool {
		self.writable.load(Ordering::Relaxed)
	}

	pub fn store(&self, block: &Block, page: Packed) {
		let Ok(mut guard) = self.store.lock() else { return };
		let Some(store) = guard.as_mut() else { return };
		if block.search.get().is_some() || !self.writable() {
			return;
		}
		let Ok(offset) = store.append(&self.directory, &page.bytes) else {
			self.writable.store(false, Ordering::Relaxed);
			*guard = None;
			return;
		};
		let _ = block.search.set(Box::new(Entry {
			summary: page.summary,
			offset,
			size: page.bytes.len(),
			raw_len: page.raw_len,
			checksum: checksum(&page.bytes),
		}));
	}

	pub fn populate(&self, block: &Block, rows: &[ParsedRow], module: u64) {
		if self.writable() && block.search.get().is_none() {
			let mut builder = Builder::new(module, rows.len());
			for row in rows {
				builder.push(row);
			}
			self.store(block, builder.pack());
		}
	}

	pub fn scan(
		&self,
		block: &Block,
		base: u64,
		query: &Query,
		bits: &mut [u64],
		scratch: &mut Scratch,
	) -> Option<()> {
		let entry = block.search.get()?;
		if !entry.summary.possible(query) {
			bits.fill(0);
			return Some(());
		}
		scratch.compressed.resize(entry.size, 0);
		self.store.lock().ok()?.as_mut()?.read(entry.offset, &mut scratch.compressed).ok()?;
		if checksum(&scratch.compressed) != entry.checksum {
			return None;
		}
		scratch.raw.resize(entry.raw_len, 0);
		let n = lz4_flex::block::decompress_into(&scratch.compressed, &mut scratch.raw).ok()?;
		if n != entry.raw_len {
			return None;
		}
		filter_columns::scan(&scratch.raw, block.count, base, query, bits)
	}
}
