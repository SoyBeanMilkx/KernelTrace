use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::error::{CortexError, Result};
use crate::format::elf::MainSoSymbols;
use crate::format::ksym::{KsymTable, SymbolStore};
use crate::format::maps::ProcMaps;
use crate::format::{
	KT_TLV_MAPS, KT_TLV_META, KT_TLV_SUBSET, KT_TLV_SYMS, KTRACE_FILE_MAGIC, KTRACE_FILE_VERSION_V1,
	KTRACE_FILE_VERSION_V2, KTRACE_HEADER_SIZE, KTRACE_MAX_RANGES, KTRACE_RECORD_HDR_SIZE,
	KTRACE_REC_VEC_HI, KTRACE_REC_VEC_REGS, KTRACE_REG_COUNT, KTRACE_TLV_HDR_SIZE,
	KTRACE_TRAILER_FOOTER_SIZE, KTRACE_TRAILER_MAGIC, KTRACE_TRAILER_VERSION,
	KtrHeader, KtrTrailer, KtrTrailerFooter, RawRecord, read_cstr,
	read_i32_le, read_u16_le, read_u32_le, read_u64_le,
};
use crate::model::{ResolvedAddr, SymbolLibInfo, TraceSessionInfo, VaRange};

const STREAM_BUF_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct KtrFile {
	pub path: PathBuf,
	pub file_bytes: u64,
	pub records_start: u64,
	pub records_end: u64,
	pub header: KtrHeader,
	pub footer: Option<KtrTrailerFooter>,
	pub trailer: KtrTrailer,
	pub main_so: Option<MainSoSymbols>,
	pub(crate) supplements: SymbolStore,
	pub(crate) origin: Option<Vec<u8>>,
}

impl KtrFile {
	pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
		let path_buf = path.as_ref().to_path_buf();
		let mut file = File::open(&path_buf)?;
		let meta = file.metadata()?;
		let file_bytes = meta.len();
		let origin = path_buf.canonicalize().ok().zip(meta.modified().ok()).and_then(|(path, modified)| {
			bincode::serialize(&(path, file_bytes, modified, meta.created().ok())).ok()
		});
		if file_bytes < KTRACE_HEADER_SIZE as u64 {
			return Err(CortexError::InvalidFormat(
				"file smaller than ktr header".into(),
			));
		}

		let mut hdr_buf = [0u8; KTRACE_HEADER_SIZE];
		file.read_exact(&mut hdr_buf)?;
		let header = parse_header(&hdr_buf)?;

		let mut footer = None;
		let mut trailer = KtrTrailer::default();
		let mut records_end = file_bytes;

		if header.version >= KTRACE_FILE_VERSION_V2
			&& file_bytes >= (KTRACE_HEADER_SIZE + KTRACE_TRAILER_FOOTER_SIZE) as u64
		{
			file.seek(SeekFrom::End(-(KTRACE_TRAILER_FOOTER_SIZE as i64)))?;
			let mut ftr_buf = [0u8; KTRACE_TRAILER_FOOTER_SIZE];
			file.read_exact(&mut ftr_buf)?;
			if let Some(parsed_ftr) = parse_footer(&ftr_buf, file_bytes) {
				trailer = parse_trailer(&mut file, &parsed_ftr)?;
				records_end = parsed_ftr.trailer_offset;
				footer = Some(parsed_ftr);
			}
		}

		if header.version == KTRACE_FILE_VERSION_V2 && footer.is_none() {
			return Err(CortexError::InvalidFormat("Truncated KTR or invalid v2 footer".into()));
		}
		Ok(Self {
			path: path_buf,
			file_bytes,
			records_start: KTRACE_HEADER_SIZE as u64,
			records_end,
			header,
			footer,
			trailer,
			main_so: None,
			supplements: SymbolStore::default(),
			origin,
		})
	}

	pub fn attach_so(&mut self, path: &Path) -> Result<()> {
		let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
		if self.header.module_name.rsplit('/').next() == Some(name) {
			return self.attach_main_so(path);
		}
		let table = MainSoSymbols::load_file(path, name)?.functions
			.ok_or_else(|| CortexError::InvalidArg(format!("No functions in {name}")))?;
		table.validate_attachment(
			self.trailer.maps.entries().iter().map(|m| m.path.as_str()),
			self.trailer.symbols.get(name), self.supplements.get(name), false,
		)?;
		self.supplements.insert(table);
		Ok(())
	}

	pub fn attach_main_so<P: AsRef<Path>>(&mut self, so_path: P) -> Result<()> {
		let syms = MainSoSymbols::load_file(so_path, &self.header.module_name)?;
		self.main_so = Some(syms);
		Ok(())
	}

	pub fn session_info(&self) -> TraceSessionInfo {
		let total_steps = self
			.trailer
			.meta
			.as_ref()
			.map(|m| m.total_steps)
			.or_else(|| self.trailer.capture.subset.as_ref().map(|s| s.steps))
			.unwrap_or(0);
		TraceSessionInfo {
			path: self.path.to_string_lossy().into_owned(),
			version: self.header.version,
			target_pid: self.header.target_pid,
			module_name: self.header.module_name.clone(),
			module_base: self.header.module_base,
			entry_pc: self.header.entry_pc,
			total_steps,
			file_bytes: self.file_bytes,
			ranges: self.header.ranges.clone(),
			threads: Vec::new(),
			is_demo: false,
			meta: self.trailer.meta.clone(),
			map_count: self.trailer.maps.len() as u32,
			sym_libs: self.trailer.sym_libs.clone(),
			loaded_steps: 0,
			capture: self.trailer.capture.clone(),
		}
	}

	pub fn record_stream(&self) -> Result<RecordStream> {
		self.open_stream(self.records_start, STREAM_BUF_BYTES)
	}

	pub fn record_stream_at(&self, offset: u64) -> Result<RecordStream> {
		self.open_stream(offset, 128 << 10)
	}

	fn open_stream(&self, offset: u64, capacity: usize) -> Result<RecordStream> {
		if !(self.records_start..=self.records_end).contains(&offset) {
			return Err(CortexError::InvalidArg("Record offset outside KTR body".into()));
		}
		let mut file = File::open(&self.path)?;
		file.seek(SeekFrom::Start(offset))?;
		Ok(RecordStream {
			reader: BufReader::with_capacity(capacity, RecordFile { file, elapsed: Default::default() }),
			pos: offset,
			end: self.records_end,
		})
	}

	pub fn resolve_va(&self, va: u64) -> ResolvedAddr {
		if self.header.contains_va(va) {
			let rel = self.header.offset_of(va);
			if let Some(main_so) = &self.main_so {
				if let Some(plt) = main_so.lookup_plt(rel) {
					return ResolvedAddr {
						va,
						module: self.header.module_name.clone(),
						module_offset: rel,
						symbol: Some(plt.to_string()),
						symbol_offset: 0,
						is_external: true,
					};
				}
				if let Some((name, off)) = main_so.lookup_func(rel) {
					return ResolvedAddr {
						va,
						module: self.header.module_name.clone(),
						module_offset: rel,
						symbol: Some(name.to_string()),
						symbol_offset: off,
						is_external: false,
					};
				}
			}
			return ResolvedAddr {
				va,
				module: self.header.module_name.clone(),
				module_offset: rel,
				symbol: None,
				symbol_offset: 0,
				is_external: false,
			};
		}

		if let Some(entry) = self.trailer.maps.find(va) {
			let rel = self.trailer.maps.module_offset(entry, va);
			let mod_name = if entry.basename.is_empty() {
				entry.path.clone()
			} else {
				entry.basename.clone()
			};
			if let Some(hit) = self.supplements.get(&mod_name)
				.or_else(|| self.trailer.symbols.get(&mod_name))
				.and_then(|t| t.lookup(rel)) {
				return ResolvedAddr {
					va,
					module: mod_name,
					module_offset: rel,
					symbol: Some(hit.name.to_string()),
					symbol_offset: hit.in_sym_offset,
					is_external: true,
				};
			}
			return ResolvedAddr {
				va,
				module: mod_name,
				module_offset: rel,
				symbol: None,
				symbol_offset: 0,
				is_external: true,
			};
		}

		ResolvedAddr {
			va,
			module: String::new(),
			module_offset: 0,
			symbol: None,
			symbol_offset: 0,
			is_external: true,
		}
	}
}

struct RecordFile {
	file: File,
	elapsed: std::time::Duration,
}

impl Read for RecordFile {
	fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
		let start = std::time::Instant::now();
		let result = self.file.read(buf);
		self.elapsed += start.elapsed();
		result
	}
}

pub struct RecordStream {
	reader: BufReader<RecordFile>,
	pos: u64,
	end: u64,
}

impl RecordStream {
	pub fn next_record(&mut self, out: &mut RawRecord) -> Result<bool> {
		Ok(self
			.read_record(|bytes, mask| {
				out.timestamp = read_u64_le(bytes, 0);
				out.pc = read_u64_le(bytes, 8);
				out.reg_mask = mask;
				out.tid = read_u32_le(bytes, 0x18);
				out.insn = read_u32_le(bytes, 0x1c);
				out.cpu = read_u16_le(bytes, 0x20);
				out.flags = read_u16_le(bytes, 0x22);
				out.invocation_id = read_u32_le(bytes, 0x24);
				out.reg_count = mask.count_ones() as u8;
				for (slot, bytes) in out
					.reg_vals
					.iter_mut()
					.zip(bytes[KTRACE_RECORD_HDR_SIZE..].as_chunks::<8>().0)
				{
					*slot = u64::from_le_bytes(*bytes);
				}
			})?
			.is_some())
	}

	pub fn read_record<T>(
		&mut self,
		decode: impl FnOnce(&[u8], u64) -> T,
	) -> Result<Option<T>> {
		let remaining = self.end - self.pos;
		if remaining == 0 {
			return Ok(None);
		}
		let truncated = || CortexError::InvalidFormat(format!("Truncated record at byte {}", self.pos));
		if remaining < KTRACE_RECORD_HDR_SIZE as u64 {
			return Err(truncated());
		}
		let buf = self.reader.fill_buf()?;
		if buf.len() >= KTRACE_RECORD_HDR_SIZE {
			let (mask, size) = record_layout(buf, self.pos)?;
			if size as u64 > remaining {
				return Err(truncated());
			}
			if buf.len() >= size {
				let value = decode(&buf[..size], mask);
				self.reader.consume(size);
				self.pos += size as u64;
				return Ok(Some(value));
			}
		}
		let mut bytes = [0; KTRACE_RECORD_HDR_SIZE + KTRACE_REG_COUNT * 8];
		self.reader
			.read_exact(&mut bytes[..KTRACE_RECORD_HDR_SIZE])?;
		let (mask, size) = record_layout(&bytes, self.pos)?;
		if size as u64 > remaining {
			return Err(truncated());
		}
		self.reader
			.read_exact(&mut bytes[KTRACE_RECORD_HDR_SIZE..size])?;
		self.pos += size as u64;
		Ok(Some(decode(&bytes[..size], mask)))
	}

	pub(crate) fn read_time(&self) -> std::time::Duration {
		self.reader.get_ref().elapsed
	}

	pub fn position(&self) -> u64 {
		self.pos
	}
}

fn record_layout(bytes: &[u8], pos: u64) -> Result<(u64, usize)> {
	let flags = read_u16_le(bytes, 0x22);
	let mask = read_u64_le(bytes, 0x10);
	if flags & (KTRACE_REC_VEC_REGS | KTRACE_REC_VEC_HI) != 0
		&& (flags & KTRACE_REC_VEC_REGS == 0
			|| flags & !(KTRACE_REC_VEC_REGS | KTRACE_REC_VEC_HI | super::KTRACE_REC_FULL_REGS) != 0
			|| mask > u32::MAX as u64 || read_u32_le(bytes, 0x1c) > u16::MAX as u32) {
		return Err(CortexError::InvalidFormat(format!("Invalid Q/V header at byte {pos}")));
	}
	let count = mask.count_ones() as usize;
	if count > KTRACE_REG_COUNT {
		return Err(CortexError::InvalidFormat(format!(
			"corrupt reg_mask=0x{mask:016x} at offset {pos}"
		)));
	}
	Ok((mask, KTRACE_RECORD_HDR_SIZE + count * 8))
}

fn parse_header(buf: &[u8; KTRACE_HEADER_SIZE]) -> Result<KtrHeader> {
	let magic = read_u32_le(buf, 0x00);
	if magic != KTRACE_FILE_MAGIC {
		return Err(CortexError::InvalidFormat(format!(
			"invalid ktr magic: 0x{magic:08x}"
		)));
	}
	let version = read_u32_le(buf, 0x04);
	if version != KTRACE_FILE_VERSION_V1 && version != KTRACE_FILE_VERSION_V2 {
		return Err(CortexError::InvalidFormat(format!(
			"unsupported ktr version: {version}"
		)));
	}
	let target_pid = read_i32_le(buf, 0x08);
	let range_count = (read_u32_le(buf, 0x0C) as usize).min(KTRACE_MAX_RANGES);
	let module_base = read_u64_le(buf, 0x10);
	let entry_pc = read_u64_le(buf, 0x18);
	let module_name = read_cstr(&buf[0x20..0xA0]);

	let mut ranges = Vec::with_capacity(range_count);
	for i in 0..range_count {
		let off = 0xA0 + i * 16;
		ranges.push(VaRange {
			start: read_u64_le(buf, off),
			end: read_u64_le(buf, off + 8),
		});
	}

	Ok(KtrHeader {
		magic,
		version,
		target_pid,
		module_base,
		entry_pc,
		module_name,
		ranges,
	})
}

fn parse_footer(
	buf: &[u8; KTRACE_TRAILER_FOOTER_SIZE],
	file_bytes: u64,
) -> Option<KtrTrailerFooter> {
	let trailer_offset = read_u64_le(buf, 0x00);
	let trailer_size = read_u64_le(buf, 0x08);
	let tlv_count = read_u32_le(buf, 0x10);
	let flags = read_u32_le(buf, 0x14);
	let magic = read_u32_le(buf, 0x18);
	let version = read_u32_le(buf, 0x1C);

	if magic != KTRACE_TRAILER_MAGIC || version != KTRACE_TRAILER_VERSION {
		return None;
	}
	if trailer_offset < KTRACE_HEADER_SIZE as u64 {
		return None;
	}
	if trailer_size < KTRACE_TRAILER_FOOTER_SIZE as u64 {
		return None;
	}
	if trailer_offset.checked_add(trailer_size)? != file_bytes {
		return None;
	}

	Some(KtrTrailerFooter {
		trailer_offset,
		trailer_size,
		tlv_count,
		flags,
		magic,
		version,
	})
}

fn parse_trailer(file: &mut File, footer: &KtrTrailerFooter) -> Result<KtrTrailer> {
	let tlv_bytes = (footer.trailer_size - KTRACE_TRAILER_FOOTER_SIZE as u64) as usize;
	file.seek(SeekFrom::Start(footer.trailer_offset))?;
	let mut buf = vec![0u8; tlv_bytes];
	file.read_exact(&mut buf)?;

	let mut trailer = KtrTrailer::default();
	let mut pos = 0usize;

	for _ in 0..footer.tlv_count {
		if pos + KTRACE_TLV_HDR_SIZE > buf.len() {
			return Err(CortexError::InvalidFormat("Truncated TLV header".into()));
		}
		let tlv_type = read_u32_le(&buf, pos);
		let tlv_len = read_u32_le(&buf, pos + 4) as usize;
		pos += KTRACE_TLV_HDR_SIZE;
		if tlv_len > buf.len() - pos {
			return Err(CortexError::InvalidFormat("Truncated TLV payload".into()));
		}
		let payload = &buf[pos..pos + tlv_len];
		pos += tlv_len;

		match tlv_type {
			KT_TLV_META => trailer.parse_meta(payload, footer.trailer_offset - KTRACE_HEADER_SIZE as u64)?,
			KT_TLV_SUBSET => trailer.parse_subset(payload)?,
			KT_TLV_MAPS => {
				let text = String::from_utf8_lossy(payload).into_owned();
				trailer.maps = ProcMaps::parse(&text);
				trailer.maps_raw = Some(text);
			}
			KT_TLV_SYMS => {
				if let Ok(table) = KsymTable::parse(payload) {
					trailer.sym_libs.push(SymbolLibInfo {
						so_name: table.so_name.clone(),
						sym_count: table.len() as u32,
						bytes: payload.len() as u32,
					});
					trailer.symbols.insert(table);
					trailer.raw_sym_blobs.push(payload.to_vec());
				} else {
					trailer.invalid_symbols.push(footer.trailer_offset + (pos - tlv_len - KTRACE_TLV_HDR_SIZE) as u64);
				}
			}
			_ => {}
		}
	}

	if pos != buf.len() {
		return Err(CortexError::InvalidFormat("Incorrect TLV count".into()));
	}
	Ok(trailer)
}
