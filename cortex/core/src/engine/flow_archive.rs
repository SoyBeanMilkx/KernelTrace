use super::archive_lock::Lock;
use lz4_flex::frame::{FrameDecoder, FrameEncoder, FrameInfo};
use same_file::Handle;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::NamedTempFile;

const HEADER: &[u8; 8] = b"ATRGRAPH";
const COMMIT: &[u8; 8] = b"ATRGEND1";
const HEADER_LEN: u64 = 24;
const BASE_FOOTER: usize = 24;
const TRAILER_LEN: u64 = 16 + BASE_FOOTER as u64;
pub(super) const MAX_GRAPH: u64 = 512 << 20;
pub(super) type Key = (u32, u32, u32);
pub(super) type Attachments = BTreeMap<Key, Vec<u8>>;
type Entries = BTreeMap<Key, (u64, u32)>;

fn invalid() -> io::Error {
	io::Error::new(
		io::ErrorKind::InvalidData,
		"Invalid ATR control flow record",
	)
}

fn base_magic(bytes: &[u8]) -> bool {
	matches!(bytes, b"CORTATR1" | b"CORTATR2" | b"CORTATR3" | b"CORTATR4" | b"CORTATR5")
}

fn base_end(file: &mut File) -> io::Result<u64> {
	let len = file.metadata()?.len();
	let mut end = len;
	let mut buffer = vec![0; 64 << 10];
	loop {
		let n = end.min(buffer.len() as u64) as usize;
		if n < 8 {
			return Err(invalid());
		}
		let start = end - n as u64;
		file.seek(SeekFrom::Start(start))?;
		file.read_exact(&mut buffer[..n])?;
		for i in (0..=n - 8).rev() {
			let pos = start + i as u64;
			let marker = &buffer[i..i + 8];
			if marker == COMMIT && pos >= 8 {
				file.seek(SeekFrom::Start(pos - 8))?;
				let mut offset = [0; 8];
				file.read_exact(&mut offset)?;
				let base = u64::from_le_bytes(offset);
				if base >= 24 && base <= pos - 8 {
					file.seek(SeekFrom::Start(base - 8))?;
					file.read_exact(&mut offset)?;
					if base_magic(&offset) {
						return Ok(base);
					}
				}
			} else if base_magic(marker) && pos >= 16 {
				if pos >= 24 {
					let mut preceding = [0; 8];
					file.seek(SeekFrom::Start(pos - 24))?;
					file.read_exact(&mut preceding)?;
					if &preceding == COMMIT {
						continue;
					}
				}
				let mut offsets = [0; 16];
				file.seek(SeekFrom::Start(pos - 16))?;
				file.read_exact(&mut offsets)?;
				let data = u64::from_le_bytes(offsets[..8].try_into().unwrap());
				let directory = u64::from_le_bytes(offsets[8..].try_into().unwrap());
				if data < directory && directory < pos - 16 {
					return Ok(pos + 8);
				}
			}
		}
		if start == 0 || len - start > MAX_GRAPH + HEADER_LEN + TRAILER_LEN {
			return Err(invalid());
		}
		end = start + 7;
	}
}

struct Saved {
	path: PathBuf,
	file: File,
	base: u64,
	end: u64,
	entries: Entries,
}

impl Saved {
	fn refresh(&mut self) -> io::Result<bool> {
		let len = self.file.metadata()?.len();
		while len.saturating_sub(self.end) >= HEADER_LEN {
			let mut header = [0; HEADER_LEN as usize];
			self.file.seek(SeekFrom::Start(self.end))?;
			self.file.read_exact(&mut header)?;
			if &header[..8] != HEADER {
				return Ok(false);
			}
			let word = |i| u32::from_le_bytes(header[i..i + 4].try_into().unwrap());
			let (key, size) = ((word(8), word(12), word(16)), word(20));
			let start = self.end + HEADER_LEN;
			if u64::from(size) > MAX_GRAPH {
				return Ok(false);
			}
			let next = start + u64::from(size) + TRAILER_LEN;
			if next > len {
				break;
			}
			self.file.seek(SeekFrom::Start(next - TRAILER_LEN))?;
			let mut trailer = [0; TRAILER_LEN as usize];
			self.file.read_exact(&mut trailer)?;
			if trailer[..8] != self.base.to_le_bytes()
				|| &trailer[8..16] != COMMIT
				|| !base_magic(&trailer[32..])
			{
				return Ok(false);
			}
			self.entries.insert(key, (start, size));
			self.end = next;
		}
		Ok(true)
	}

	fn append(&mut self, key: Key, bytes: &[u8]) -> io::Result<()> {
		let _lock = Lock::new(&self.file, true)?;
		self.append_locked(key, bytes)
	}

	fn append_locked(&mut self, key: Key, bytes: &[u8]) -> io::Result<()> {
		if Handle::from_path(&self.path)? != Handle::from_file(self.file.try_clone()?)? {
			return Err(io::Error::other("The open ATR has been replaced"));
		}
		if !self.refresh()? {
			return Err(invalid());
		}
		self.file.seek(SeekFrom::Start(self.end))?;
		let write: io::Result<_> = (|| {
			let entry = append_record(&mut self.file, self.base, key, bytes)?;
			let next = self.file.stream_position()?;
			self.file.set_len(next)?;
			self.file.sync_data()?;
			Ok((entry, next))
		})();
		let (entry, next) = write.inspect_err(|_| {
			let _ = self.file.set_len(self.end);
		})?;
		self.entries.insert(key, entry);
		self.end = next;
		Ok(())
	}
}

fn append_record(
	file: &mut File,
	base: u64,
	(tid, call, version): Key,
	bytes: &[u8],
) -> io::Result<(u64, u32)> {
	let size = u32::try_from(bytes.len()).map_err(|_| invalid())?;
	let start = file.stream_position()?;
	let mut footer = [0; BASE_FOOTER];
	file.seek(SeekFrom::Start(base - BASE_FOOTER as u64))?;
	file.read_exact(&mut footer)?;
	file.seek(SeekFrom::Start(start))?;
	file.write_all(HEADER)?;
	for word in [tid, call, version, size] {
		file.write_all(&word.to_le_bytes())?;
	}
	let offset = file.stream_position()?;
	file.write_all(bytes)?;
	file.write_all(&base.to_le_bytes())?;
	file.write_all(COMMIT)?;
	file.write_all(&footer)?;
	Ok((offset, size))
}

fn read_blob(file: &mut File, (offset, length): (u64, u32)) -> io::Result<Vec<u8>> {
	file.seek(SeekFrom::Start(offset))?;
	let mut bytes = Vec::new();
	file.take(length.into()).read_to_end(&mut bytes)?;
	if bytes.len() != length as usize {
		return Err(invalid());
	}
	Ok(bytes)
}

fn unpack(packed: &[u8]) -> io::Result<String> {
	let mut text = String::new();
	FrameDecoder::new(packed).take(MAX_GRAPH + 1).read_to_string(&mut text)?;
	if text.len() as u64 > MAX_GRAPH { return Err(invalid()); }
	Ok(text)
}

fn pack(text: &str) -> io::Result<Vec<u8>> {
	if text.len() as u64 > MAX_GRAPH { return Err(invalid()); }
	let mut encoder = FrameEncoder::with_frame_info(FrameInfo::new().content_checksum(true), Vec::new());
	encoder.write_all(text.as_bytes())?;
	let bytes = encoder.finish().map_err(io::Error::other)?;
	if bytes.len() as u64 > MAX_GRAPH { return Err(invalid()); }
	Ok(bytes)
}

#[derive(Default)]
pub(super) struct FlowStore {
	pub(super) version: Option<u8>,
	pub(super) archived: bool,
	saved: Option<Saved>,
	scratch: Option<File>,
	staged: Entries,
}

impl FlowStore {
	pub fn open(path: &Path, source: &File) -> io::Result<(Self, u64)> {
		let mut file = OpenOptions::new()
			.read(true)
			.write(true)
			.open(path)
			.or_else(|_| File::open(path))?;
		let _lock = Lock::new(&file, false)?;
		if Handle::from_file(source.try_clone()?)? != Handle::from_file(file.try_clone()?)? {
			return Err(invalid());
		}
		let base = base_end(&mut file)?;
		let mut saved = Saved {
			path: path.to_owned(),
			file,
			base,
			end: base,
			entries: Entries::new(),
		};
		saved.refresh()?;
		Ok((
			Self {
				saved: Some(saved),
				archived: true,
				..Self::default()
			},
			base,
		))
	}

	pub(super) fn entry(&mut self, key: Key) -> io::Result<Option<Vec<u8>>> {
		let packed = if let Some(&entry) = self.staged.get(&key) {
			read_blob(self.scratch.as_mut().unwrap(), entry)?
		} else if let Some(saved) = &mut self.saved {
			if saved.file.metadata()?.len() != saved.end {
				let _lock = Lock::new(&saved.file, false)?;
				saved.refresh()?;
			}
			let Some(&entry) = saved.entries.get(&key) else {
				return Ok(None);
			};
			read_blob(&mut saved.file, entry)?
		} else {
			return Ok(None);
		};
		Ok(Some(packed))
	}

	pub fn get(&mut self, key: Key) -> io::Result<Option<String>> {
		Ok(self.entry(key)?.and_then(|bytes| unpack(&bytes).ok()))
	}

	pub fn document(&mut self, key: Key) -> io::Result<Option<String>> {
		self.entry(key)?.map(|bytes| unpack(&bytes)).transpose()
	}

	pub fn put(&mut self, key: Key, graph: String) -> io::Result<()> {
		let bytes = pack(&graph)?;
		let failure = if let Some(saved) = &mut self.saved {
			match saved.append(key, &bytes) {
				Ok(()) => {
					self.staged.remove(&key);
					return Ok(());
				}
				Err(err) => Some(err),
			}
		} else {
			None
		};
		if self.scratch.is_none() {
			self.scratch = Some(tempfile::tempfile()?);
		}
		let file = self.scratch.as_mut().unwrap();
		let offset = file.seek(SeekFrom::End(0))?;
		file.write_all(&bytes)?;
		self.staged.insert(key, (offset, bytes.len() as u32));
		self.archived = false;
		failure.map_or(Ok(()), Err)
	}

	pub fn update_document<T>(&mut self, key: Key, edit: impl FnOnce(Option<String>) -> io::Result<(String,T)>) -> io::Result<T> {
		if let Some(saved) = &mut self.saved {
			let _lock = Lock::new(&saved.file,true)?;
			if !saved.refresh()? { return Err(invalid()); }
			let document = saved.entries.get(&key).copied().map(|entry| {
				let packed = read_blob(&mut saved.file, entry)?;
				unpack(&packed)
			}).transpose()?;
			let (text,result) = edit(document)?;
			saved.append_locked(key,&pack(&text)?)?;
			return Ok(result);
		}
		let (text,result) = edit(self.document(key)?)?;
		self.put(key,text)?;
		Ok(result)
	}

	pub fn finish_save(
		&mut self,
		mut tmp: NamedTempFile,
		path: &Path,
		attachments: Attachments,
		cancelled: &AtomicBool,
	) -> io::Result<()> {
		let output = tmp.as_file_mut();
		let base = output.stream_position()?;
		let mut entries = Entries::new();
		let mut replace = false;
		let _lock = if let Some(saved) = &mut self.saved {
			let guard = Lock::new(&saved.file, true)?;
			replace =
				Handle::from_path(path).ok() == Some(Handle::from_file(saved.file.try_clone()?)?);
			if !replace
				&& (saved.path == path
					|| same_file::is_same_file(&saved.path, path).unwrap_or(false))
			{
				return Err(io::Error::other(
					"The destination ATR was replaced by another save",
				));
			}
			saved.refresh()?;
			for (&key, &entry) in &saved.entries {
				if cancelled.load(Ordering::Relaxed) {
					return Err(io::Error::other("save cancelled"));
				}
				if !self.staged.contains_key(&key) && !attachments.contains_key(&key) {
					entries.insert(
						key,
						append_record(output, base, key, &read_blob(&mut saved.file, entry)?)?,
					);
				}
			}
			Some(guard)
		} else {
			None
		};
		if let Some(file) = &mut self.scratch {
			for (&key, &entry) in &self.staged {
				if cancelled.load(Ordering::Relaxed) {
					return Err(io::Error::other("save cancelled"));
				}
				entries.insert(
					key,
					append_record(output, base, key, &read_blob(file, entry)?)?,
				);
			}
		}
		for (key, bytes) in attachments {
			if cancelled.load(Ordering::Relaxed) {
				return Err(io::Error::other("save cancelled"));
			}
			if !bytes.is_empty() {
				entries.insert(key, append_record(output, base, key, &bytes)?);
			}
		}
		let end = output.stream_position()?;
		output.sync_all()?;
		if cancelled.load(Ordering::Relaxed) {
			return Err(io::Error::other("save cancelled"));
		}
		let (file, source) = tmp.keep()?;
		std::fs::rename(&source, path).inspect_err(|_| {
			let _ = std::fs::remove_file(&source);
		})?;
		self.archived = true;
		if replace {
			self.saved = Some(Saved {
				path: path.to_owned(),
				file,
				base,
				end,
				entries,
			});
			self.staged.clear();
			self.scratch = None;
		}
		Ok(())
	}
}
