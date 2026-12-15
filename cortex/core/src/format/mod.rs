mod capture;
pub mod elf;
pub mod ksym;
pub mod maps;
pub mod reader;
pub mod vectors;
pub mod writer;

use crate::model::{MemAccess, SymbolLibInfo, TrailerMetaInfo, VaRange};

pub const KTRACE_FILE_MAGIC: u32 = 0x4652_544B;
pub const KTRACE_FILE_VERSION_V1: u32 = 1;
pub const KTRACE_FILE_VERSION_V2: u32 = 2;
pub const KTRACE_HEADER_SIZE: usize = 416;
pub const KTRACE_MAX_RANGES: usize = 16;
pub const KTRACE_REG_COUNT: usize = 33;
pub const KTRACE_RECORD_HDR_SIZE: usize = 40;

pub const KTRACE_TRAILER_MAGIC: u32 = 0x5452_544B;
pub const KTRACE_TRAILER_VERSION: u32 = 1;
pub const KTRACE_TRAILER_FOOTER_SIZE: usize = 32;
pub const KTRACE_TLV_HDR_SIZE: usize = 8;

pub const KT_TLV_META: u32 = 1;
pub const KT_TLV_MAPS: u32 = 2;
pub const KT_TLV_SYMS: u32 = 3;
pub const KT_TLV_SUBSET: u32 = 0x4354_5801;

pub const KTRACE_REC_FULL_REGS: u16 = 1 << 0;
pub const KTRACE_REC_ATOMIC_SKIP: u16 = 1 << 1;
pub const KTRACE_REC_EXT_RETURN: u16 = 1 << 2;
pub const KTRACE_REC_LOOP_BREAK: u16 = 1 << 3;
pub const KTRACE_REC_CALL_RETURN: u16 = 1 << 4;
pub const KTRACE_REC_FUNC_RETURN: u16 = 1 << 5;
pub const KTRACE_REC_MEM_SNAP: u16 = 1 << 6;
pub const KTRACE_REC_VEC_REGS: u16 = 1 << 7;
pub const KTRACE_REC_VEC_HI: u16 = 1 << 8;
pub const REC_GAP: u16 = 1 << 15;
pub const DISCONTINUITY: u16 = REC_GAP | KTRACE_REC_ATOMIC_SKIP | KTRACE_REC_LOOP_BREAK;

pub fn mark_gap(flags: &mut u16, uncertain: bool) {
	if uncertain && *flags & KTRACE_REC_FULL_REGS != 0 {
		*flags |= REC_GAP;
	}
}

#[derive(Debug, Clone)]
pub struct KtrHeader {
	pub magic: u32,
	pub version: u32,
	pub target_pid: i32,
	pub module_base: u64,
	pub entry_pc: u64,
	pub module_name: String,
	pub ranges: Vec<VaRange>,
}

impl KtrHeader {
	pub fn contains_va(&self, va: u64) -> bool {
		if self.ranges.is_empty() {
			return va >= self.module_base;
		}
		self.ranges.iter().any(|r| va >= r.start && va < r.end)
	}

	pub fn offset_of(&self, va: u64) -> u64 {
		va.saturating_sub(self.module_base)
	}
}

#[derive(Debug, Clone)]
pub struct KtrTrailerFooter {
	pub trailer_offset: u64,
	pub trailer_size: u64,
	pub tlv_count: u32,
	pub flags: u32,
	pub magic: u32,
	pub version: u32,
}

#[derive(Debug, Clone, Default)]
pub struct KtrTrailer {
	pub capture: crate::model::Capture,
	pub meta: Option<TrailerMetaInfo>,
	pub maps_raw: Option<String>,
	pub maps: maps::ProcMaps,
	pub symbols: ksym::SymbolStore,
	pub sym_libs: Vec<SymbolLibInfo>,
	pub raw_sym_blobs: Vec<Vec<u8>>,
	pub invalid_symbols: Vec<u64>,
}

#[derive(Debug, Clone)]
pub struct RawRecord {
	pub timestamp: u64,
	pub pc: u64,
	pub reg_mask: u64,
	pub tid: u32,
	pub insn: u32,
	pub cpu: u16,
	pub flags: u16,
	pub invocation_id: u32,
	pub reg_vals: [u64; KTRACE_REG_COUNT],
	pub reg_count: u8,
}

impl RawRecord {
	pub fn reg_slice(&self) -> &[u64] {
		&self.reg_vals[..self.reg_count as usize]
	}
}

pub fn decode_snap_accesses(va: u64, byte_len: usize, words: &[u64]) -> Vec<MemAccess> {
	let total = byte_len.min(words.len() * 8);
	let mut out = Vec::with_capacity(total.div_ceil(8) + 2);
	let mut off = 0usize;
	while off < total {
		let rem = total - off;
		let size = if rem >= 8 {
			8
		} else if rem >= 4 {
			4
		} else if rem >= 2 {
			2
		} else {
			1
		};
		let mut value = 0u64;
		for i in 0..size {
			let pos = off + i;
			let byte = (words[pos / 8] >> ((pos % 8) * 8)) & 0xff;
			value |= byte << (i * 8);
		}
		out.push(MemAccess {
			addr: va.wrapping_add(off as u64),
			value: Some(value),
			size: size as u8,
			kind: crate::model::AccessKind::Snapshot,
		});
		off += size;
	}
	out
}

pub(crate) fn read_u16_le(buf: &[u8], off: usize) -> u16 {
	u16::from_le_bytes(buf[off..off + 2].try_into().unwrap())
}

pub(crate) fn read_u32_le(buf: &[u8], off: usize) -> u32 {
	u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

pub(crate) fn read_i32_le(buf: &[u8], off: usize) -> i32 {
	i32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
}

pub(crate) fn read_u64_le(buf: &[u8], off: usize) -> u64 {
	u64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

pub(crate) fn read_i64_le(buf: &[u8], off: usize) -> i64 {
	i64::from_le_bytes(buf[off..off + 8].try_into().unwrap())
}

pub(crate) fn read_cstr(buf: &[u8]) -> String {
	let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
	String::from_utf8_lossy(&buf[..end]).into_owned()
}
