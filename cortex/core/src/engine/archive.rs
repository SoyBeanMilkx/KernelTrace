use super::strings::TraceString;
use bincode::Options;
use lz4_flex::frame::{FrameDecoder, FrameEncoder, FrameInfo};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::sync::atomic::{AtomicBool, Ordering};
use tempfile::NamedTempFile;

use super::archive_symbols::{self, ArchiveSymbols};
use super::backing::Backing;
use super::callgraph::CallGraphBuilder;
use super::flow_archive::{Attachments, FlowStore};
use super::index::{Source, Thread, Workspace};
use crate::format::elf::StaticImage;
use crate::model::{MapRegionInfo, TraceSessionInfo};

const MAGIC: &[u8; 8] = b"CORTATR5";
const MEMORY_RULES: (u32, u32, u32) = (u32::MAX, u32::MAX, 3);
const SNAP_READ_ERRORS: (u32, u32, u32) = (u32::MAX, u32::MAX, 5);
const VEC_MISSING: (u32, u32, u32) = (u32::MAX, u32::MAX, 6);
const ORIGIN: (u32, u32, u32) = (u32::MAX, u32::MAX, 7);
type Parts = (Source, TraceSessionInfo, Vec<MapRegionInfo>, FlowStore);
const FOOTER_LEN: i64 = 24;

fn invalid(message: &'static str) -> io::Error {
	io::Error::new(io::ErrorKind::InvalidData, message)
}

fn decode_error(error: bincode::Error) -> io::Error {
	if let bincode::ErrorKind::Io(e) = *error {
		e
	} else {
		io::Error::new(io::ErrorKind::InvalidData, error)
	}
}

fn frame_error(error: io::Error) -> io::Error {
	if error.get_ref().is_some_and(|e| e.is::<lz4_flex::frame::Error>()) {
		io::Error::new(io::ErrorKind::InvalidData, error)
	} else {
		error
	}
}

pub(super) struct Archive {
	pub symbols: ArchiveSymbols,
	legacy_memory: bool,
	file: File,
	data_len: u64,
	directory: u64,
	end: u64,
}

struct Directory {
	input: mpsc::Receiver<io::Result<Vec<u8>>>,
	recycle: mpsc::Sender<Vec<u8>>,
	block: Vec<u8>,
	pos: usize,
}

impl Directory {
	fn feed(
		mut source: impl BufRead,
		cancelled: &AtomicBool,
		output: mpsc::Sender<io::Result<Vec<u8>>>,
		spare: mpsc::Receiver<Vec<u8>>,
	) {
		while let Ok(mut buffer) = spare.recv() {
			let data = if cancelled.load(Ordering::Relaxed) {
				Err(io::Error::other("operation cancelled"))
			} else {
				source.fill_buf().map_err(frame_error).map(|chunk| {
					buffer.clear();
					buffer.extend_from_slice(&chunk[..chunk.len().min(256 << 10)]);
					buffer
				})
			};
			let size = data.as_ref().map_or(0, Vec::len);
			if output.send(data).is_err() || size == 0 {
				break;
			}
			source.consume(size);
		}
	}
}

impl Read for Directory {
	fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
		if self.pos == self.block.len() {
			let _ = self.recycle.send(std::mem::take(&mut self.block));
			self.block = self.input.recv().map_err(|_| invalid("ATR decoder stopped"))??;
			self.pos = 0;
		}
		let count = buf.len().min(self.block.len() - self.pos);
		buf[..count].copy_from_slice(&self.block[self.pos..self.pos + count]);
		self.pos += count;
		Ok(count)
	}

	#[inline]
	fn read_exact(&mut self, mut buf: &mut [u8]) -> io::Result<()> {
		if let Some(src) = self.block[self.pos..].get(..buf.len()) {
			buf.copy_from_slice(src);
			self.pos += buf.len();
			return Ok(());
		}
		while !buf.is_empty() {
			let n = self.read(buf)?;
			if n == 0 {
				return Err(invalid("truncated ATR directory"));
			}
			buf = &mut buf[n..];
		}
		Ok(())
	}
}

impl Archive {
	pub fn open(path: &Path) -> io::Result<Parts> {
		let file = File::open(path)?;
		let (flows, end) = FlowStore::open(path, &file)?;
		Self::read(path, file, flows, end)
	}

	pub fn cached(path: &Path, origin: &[u8]) -> io::Result<Option<Parts>> {
		let file = File::open(path)?;
		let (mut flows, end) = FlowStore::open(path, &file)?;
		if flows.entry(ORIGIN)?.as_deref() != Some(origin) {
			return Ok(None);
		}
		Self::read(path, file, flows, end).map(Some)
	}

	fn read(path: &Path, mut file: File, mut flows: FlowStore, base_end: u64) -> io::Result<Parts> {
		let end = base_end
			.checked_sub(FOOTER_LEN as u64)
			.ok_or_else(|| invalid("invalid ATR footer"))?;
		file.seek(SeekFrom::Start(end))?;
		let mut footer = [0u8; FOOTER_LEN as usize];
		file.read_exact(&mut footer)?;
		let data_len = u64::from_le_bytes(footer[..8].try_into().unwrap());
		let directory = u64::from_le_bytes(footer[8..16].try_into().unwrap());
		if data_len >= directory || directory >= end {
			return Err(invalid("invalid ATR directory offset"));
		}
		file.seek(SeekFrom::Start(data_len))?;
		let mut reader = BufReader::new((&mut file).take(directory - data_len));
		flows.version = Some(footer[23].wrapping_sub(b'0'));
		match &footer[16..] {
			b"CORTATR1" | b"CORTATR2" | b"CORTATR3" | b"CORTATR4" => {
				return rebuild_legacy(path, reader, flows);
			}
			tag if tag == MAGIC => {}
			_ => return Err(invalid("Unrecognized ATR format or version")),
		}
		let (mut session, maps): (TraceSessionInfo, Vec<MapRegionInfo>) = bincode::DefaultOptions::new()
			.with_fixint_encoding()
			.with_limit(directory - data_len)
			.deserialize_from(&mut reader)
			.map_err(decode_error)?;
		if reader.read(&mut [0])? != 0 {
			return Err(invalid("unexpected ATR header data"));
		}
		if let Some(bytes) = flows.entry(VEC_MISSING)? {
			let count = bytes.try_into().map_err(|_| invalid("invalid Q/V missing count"))?;
			session.capture.vec_missing = Some(u64::from_le_bytes(count));
		}
		if let Some(bytes) = flows.entry(SNAP_READ_ERRORS)? {
			let count = bytes.try_into().map_err(|_| invalid("invalid snapshot read error count"))?;
			session.capture.snap_read_errors = Some(u32::from_le_bytes(count));
		}
		session.path = path.to_string_lossy().into_owned();
		Ok((
			Source::Atr(Box::new(Self {
				legacy_memory: flows.entry(MEMORY_RULES)?.as_deref() != Some(b"simd1"),
				symbols: ArchiveSymbols::load(&mut flows, &session)?,
				file,
				data_len,
				directory,
				end,
			})),
			session,
			maps,
			flows,
		))
	}

	pub fn restore(&self, cancelled: &AtomicBool) -> io::Result<Workspace> {
		let mut file = &self.file;
		file.seek(SeekFrom::Start(self.directory))?;
		let reader = BufReader::with_capacity(64 << 10, file.take(self.end - self.directory));
		std::thread::scope(|scope| {
			let (output, input) = mpsc::channel();
			let (recycle, spare) = mpsc::channel();
			for _ in 0..2 {
				let _ = recycle.send(Vec::new());
			}
			std::thread::Builder::new()
				.name("atr-directory".into())
				.spawn_scoped(scope, move || Directory::feed(FrameDecoder::new(reader), cancelled, output, spare))?;
			self.restore_directory(Directory { input, recycle, block: Vec::new(), pos: 0 })
		})
	}

	fn restore_directory(&self, mut decoder: Directory) -> io::Result<Workspace> {
		let limit = (self.end - self.directory).saturating_mul(256);
		let options = bincode::DefaultOptions::new()
			.with_fixint_encoding()
			.with_limit(limit);
		let (mut threads, calls, assembly): (BTreeMap<u32, Thread>, CallGraphBuilder, rustc_hash::FxHashMap<u32, crate::arm64::Disasm>) =
			options.deserialize_from(&mut decoder).map_err(decode_error)?;
		let mut strings: Vec<TraceString> = options.deserialize_from(&mut decoder).map_err(decode_error)?;
		let image = StaticImage {
			read_only: options.deserialize_from(&mut decoder).map_err(decode_error)?,
			writable: options.deserialize_from(&mut decoder).map_err(decode_error)?,
		};
		if decoder.read(&mut [0])? != 0 || !threads.values().all(|t| t.valid(self.data_len)) || !calls.valid()
		{
			return Err(invalid("invalid ATR index"));
		}
		for row in &mut strings {
			let thread = threads.get_mut(&row.tid).ok_or_else(|| invalid("invalid ATR string thread"))?;
			if row.step > row.history.last_step || row.history.last_step >= thread.count {
				return Err(invalid("invalid ATR string location"));
			}
			let nodes = calls.nodes(row.tid);
			let invocation_at = |step| {
				let index = nodes.partition_point(|n| n.start_step <= step);
				nodes[..index].last().map(|n| n.invocation_id)
					.ok_or_else(|| invalid("missing ATR string invocation"))
			};
			row.invocation_id = invocation_at(row.step)?;
			if !thread.rebuild_strings && row.step < row.history.last_step {
				let i = thread.segments.partition_point(|&s| s <= row.step);
				for &s in thread.segments[i..].iter().take_while(|&&s| s <= row.history.last_step) {
					if invocation_at(s)? != row.invocation_id {
						thread.rebuild_strings = true;
						break;
					}
				}
			}
		}
		super::strings::sort(&mut strings);
		if self.legacy_memory && assembly.keys().any(|&op| crate::arm64::mem::is_simd_memory(op)) {
			for thread in threads.values_mut() {
				for block in &mut thread.blocks {
					block.legacy_memory = true;
				}
			}
		}
		Ok(Workspace {
			timings: None,
			legacy_strings: Default::default(),
			string_rebuild: Default::default(),
			threads,
			calls,
			assembly,
			backing: Mutex::new(Backing::archive(self.file.try_clone()?, self.data_len)),
			strings,
			so: image.into(),
		})
	}
}

fn rebuild_legacy(
	path: &Path,
	reader: impl Read,
	flows: FlowStore,
) -> io::Result<Parts> {
	let (original, version, pid, module, base, entry, steps, size): (
		String,
		u32,
		i32,
		String,
		u64,
		u64,
		u64,
		u64,
	) = bincode::DefaultOptions::new()
		.with_fixint_encoding()
		.with_limit(1 << 20)
		.deserialize_from(reader)
		.map_err(decode_error)?;
	let original = Path::new(&original);
	let sibling = original
		.file_name()
		.filter(|_| {
			original
				.extension()
				.is_some_and(|ext| ext.eq_ignore_ascii_case("ktr"))
		})
		.map(|name| path.with_file_name(name));
	let mut found = false;
	for candidate in sibling.into_iter().chain([path.with_extension("ktr")]) {
		found |= candidate.is_file();
		let Ok(ktr) = crate::KtrFile::open(candidate) else {
			continue;
		};
		let mut info = ktr.session_info();
		if (
			info.version,
			info.target_pid,
			info.module_base,
			info.entry_pc,
			info.total_steps,
			info.file_bytes,
		) == (version, pid, base, entry, steps, size)
			&& info.module_name == module
		{
			info.path = path.to_string_lossy().into_owned();
			let maps = ktr.trailer.maps.to_region_infos();
			return Ok((Source::Ktr(Box::new(ktr)), info, maps, flows));
		}
	}
	if found {
		return Err(invalid("Legacy ATR does not match the supplied KTR"));
	}
	Err(invalid(
		"Legacy ATR requires its original KTR in the same folder. Reopen and save to upgrade the index.",
	))
}

pub(super) fn save(
	path: &Path,
	data_len: u64,
	session: &TraceSessionInfo,
	maps: &[MapRegionInfo],
	workspace: &Workspace,
	source: &Source,
	cancelled: &AtomicBool,
) -> io::Result<(NamedTempFile, Attachments)> {
	if !path
		.extension()
		.is_some_and(|ext| ext.eq_ignore_ascii_case("atr"))
	{
		return Err(invalid("choose a file with the .atr extension"));
	}
	let parent = path
		.parent()
		.filter(|p| !p.as_os_str().is_empty())
		.unwrap_or(Path::new("."));
	let mut tmp = NamedTempFile::new_in(parent)?;
	let file = tmp.as_file_mut();
	let mut buffer = vec![0u8; 2 << 20];
	let mut offset = 0;
	while offset < data_len {
		if cancelled.load(Ordering::Relaxed) {
			return Err(io::Error::other("save cancelled"));
		}
		let count = (data_len - offset).min(buffer.len() as u64) as usize;
		{
			let mut source = workspace
				.backing
				.lock()
				.map_err(|_| io::Error::other("trace is unavailable"))?;
			source.read_at(offset, &mut buffer[..count])?;
		}
		file.write_all(&buffer[..count])?;
		offset += count as u64;
	}
	let mut header = BufWriter::new(&mut *file);
	bincode::serialize_into(&mut header, &(session, maps)).map_err(io::Error::other)?;
	header.flush()?;
	drop(header);
	let directory = file.stream_position()?;
	let mut encoder = FrameEncoder::with_frame_info(
		FrameInfo::new().content_checksum(true),
		BufWriter::with_capacity(1 << 20, &mut *file),
	);
	let mut attachments;
	{
		let mut writer = BufWriter::with_capacity(
			256 << 10,
			Checked {
				inner: &mut encoder,
				cancelled,
			},
		);
		bincode::serialize_into(
			&mut writer,
			&(
				&workspace.threads,
				&workspace.calls,
				&workspace.assembly,
				workspace.observations(|| cancelled.load(Ordering::Relaxed)).map_err(io::Error::other)?,
			),
		)
		.map_err(io::Error::other)?;
		let so = workspace.so.read().unwrap();
		bincode::serialize_into(&mut writer, &so.image.read_only).map_err(io::Error::other)?;
		bincode::serialize_into(&mut writer, &so.image.writable).map_err(io::Error::other)?;
		writer.flush()?;
		attachments = archive_symbols::pack(source, so.replacement.as_ref(), cancelled)?;
		if let Source::Atr(_) = source && !attachments.is_empty() {
			attachments.insert(ORIGIN, Vec::new());
		}
		if let Source::Ktr(ktr) = source {
			let plain = ktr.main_so.is_none() && ktr.supplements.is_empty() && so.replacement.is_none();
			attachments.insert(ORIGIN, ktr.origin.clone().filter(|_| plain).unwrap_or_default());
			attachments.insert(MEMORY_RULES, b"simd1".to_vec());
			if let Some(count) = session.capture.vec_missing {
				attachments.insert(VEC_MISSING, count.to_le_bytes().to_vec());
			}
			if let Some(count) = session.capture.snap_read_errors {
				attachments.insert(SNAP_READ_ERRORS, count.to_le_bytes().to_vec());
			}
		}
	}
	encoder.finish().map_err(io::Error::other)?.flush()?;
	file.write_all(&data_len.to_le_bytes())?;
	file.write_all(&directory.to_le_bytes())?;
	file.write_all(MAGIC)?;
	Ok((tmp, attachments))
}

struct Checked<'a, T> {
	inner: T,
	cancelled: &'a AtomicBool,
}

impl<T> Checked<'_, T> {
	fn check(&self) -> io::Result<()> {
		if self.cancelled.load(Ordering::Relaxed) {
			Err(io::Error::other("operation cancelled"))
		} else {
			Ok(())
		}
	}
}

impl<T: Write> Write for Checked<'_, T> {
	fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
		self.check()?;
		self.inner.write(buf)
	}
	fn flush(&mut self) -> io::Result<()> {
		self.inner.flush()
	}
}
