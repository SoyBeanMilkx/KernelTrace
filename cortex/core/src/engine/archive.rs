use super::strings::TraceString;
use bincode::Options;
use lz4_flex::frame::{FrameDecoder, FrameEncoder, FrameInfo};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use tempfile::NamedTempFile;

use super::backing::Backing;
use super::flow_archive::FlowStore;
use super::callgraph::CallGraphBuilder;
use super::index::{Thread, Workspace};
use crate::format::elf::StaticImage;
use crate::model::{MapRegionInfo, TraceSessionInfo};

const MAGIC_V3: &[u8; 8] = b"CORTATR3";
const MAGIC_V4: &[u8; 8] = b"CORTATR4";
const FOOTER_LEN: i64 = 24;

fn invalid(message: &'static str) -> io::Error {
	io::Error::new(io::ErrorKind::InvalidData, message)
}

pub(super) struct Archive {
	file: File,
	data_len: u64,
	directory: u64,
	end: u64,
	version: u8,
}

impl Archive {
	pub fn open(path: &Path) -> io::Result<(Self, TraceSessionInfo, Vec<MapRegionInfo>, FlowStore)> {
		let mut file = File::open(path)?;
		let (flows, base_end) = FlowStore::open(path, &file)?;
		let end = base_end.checked_sub(FOOTER_LEN as u64).ok_or_else(|| invalid("invalid ATR footer"))?;
		file.seek(SeekFrom::Start(end))?;
		let mut footer = [0u8; FOOTER_LEN as usize];
		file.read_exact(&mut footer)?;
		let version = match &footer[16..] {
			b"CORTATR1" => 1,
			b"CORTATR2" => 2,
			b"CORTATR3" => 3,
			b"CORTATR4" => 4,
			_ => return Err(invalid("unrecognized ATR format or version")),
		};
		let data_len = u64::from_le_bytes(footer[..8].try_into().unwrap());
		let directory = u64::from_le_bytes(footer[8..16].try_into().unwrap());
		if data_len >= directory || directory >= end {
			return Err(invalid("invalid ATR directory offset"));
		}
		file.seek(SeekFrom::Start(data_len))?;
		let mut reader = BufReader::new((&mut file).take(directory - data_len));
		let (mut session, maps): (TraceSessionInfo, Vec<MapRegionInfo>) =
			bincode::DefaultOptions::new()
				.with_fixint_encoding()
				.with_limit(directory - data_len)
				.deserialize_from(&mut reader)
				.map_err(io::Error::other)?;
		if reader.read(&mut [0])? != 0 {
			return Err(invalid("unexpected ATR header data"));
		}
		session.path = path.to_string_lossy().into_owned();
		Ok((
			Self {
				file,
				data_len,
				directory,
				end,
				version,
			},
			session,
			maps,
			flows,
		))
	}

	pub fn restore(&self, cancelled: &AtomicBool) -> io::Result<Workspace> {
		let mut file = self.file.try_clone()?;
		file.seek(SeekFrom::Start(self.directory))?;
		let reader = BufReader::new((&mut file).take(self.end - self.directory));
		let mut decoder = BufReader::with_capacity(
			256 << 10,
			Checked {
				inner: FrameDecoder::new(reader),
				cancelled,
			},
		);
		let limit = (self.end - self.directory).saturating_mul(256);
		let (threads, calls, assembly): (BTreeMap<u32, Thread>, CallGraphBuilder, _) =
			bincode::DefaultOptions::new()
				.with_fixint_encoding()
				.with_limit(limit)
				.deserialize_from(&mut decoder)
				.map_err(io::Error::other)?;
		let strings = OnceLock::new();
		if self.version >= 2 {
			let rows: Vec<TraceString> = bincode::DefaultOptions::new()
				.with_fixint_encoding()
				.with_limit(limit)
				.deserialize_from(&mut decoder)
				.map_err(io::Error::other)?;
			if rows
				.iter()
				.any(|row| threads.get(&row.tid).is_none_or(|t| row.step >= t.count))
			{
				return Err(invalid("invalid ATR string location"));
			}
			let _ = strings.set(Ok(rows));
		}
		let mut image = StaticImage::default();
		if self.version >= 3 {
			image.read_only = bincode::DefaultOptions::new()
				.with_fixint_encoding()
				.with_limit(limit)
				.deserialize_from(&mut decoder)
				.map_err(io::Error::other)?;
		}
		if self.version >= 4 {
			image.writable = bincode::DefaultOptions::new().with_fixint_encoding().with_limit(limit)
				.deserialize_from(&mut decoder).map_err(io::Error::other)?;
		}
		if decoder.read(&mut [0])? != 0
			|| !threads.values().all(|t| t.valid(self.data_len))
			|| !calls.valid()
		{
			return Err(invalid("invalid ATR index"));
		}
		Ok(Workspace {
			threads,
			calls,
			assembly,
			backing: Mutex::new(Backing::archive(file, self.data_len)),
			strings,
			so: image.into(),
		})
	}
}

pub(super) fn save(
	path: &Path,
	data_len: u64,
	session: &TraceSessionInfo,
	maps: &[MapRegionInfo],
	workspace: &Workspace,
	strings: &[TraceString],
	cancelled: &AtomicBool,
) -> io::Result<NamedTempFile> {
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
	let magic;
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
				strings,
			),
		)
		.map_err(io::Error::other)?;
		let so = workspace.so.read().unwrap();
		bincode::serialize_into(&mut writer, &so.image.read_only).map_err(io::Error::other)?;
		magic = if so.image.writable.is_empty() { MAGIC_V3 } else {
			bincode::serialize_into(&mut writer, &so.image.writable).map_err(io::Error::other)?;
			MAGIC_V4
		};
		writer.flush()?;
	}
	encoder.finish().map_err(io::Error::other)?.flush()?;
	file.write_all(&data_len.to_le_bytes())?;
	file.write_all(&directory.to_le_bytes())?;
	file.write_all(magic)?;
	Ok(tmp)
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

impl<T: Read> Read for Checked<'_, T> {
	fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
		self.check()?;
		self.inner.read(buf)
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
