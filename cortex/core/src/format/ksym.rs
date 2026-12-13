use std::collections::HashMap;

use crate::error::{CortexError, Result};
use crate::format::{read_cstr, read_i64_le, read_u32_le, read_u64_le};

pub const KT_KSYM_MAGIC: u32 = 0x4D59_534B;
pub const KT_KSYM_VERSION: u32 = 1;
pub const KT_KSYM_HEADER_SIZE: usize = 96;
pub const KT_KSYM_ENTRY_SIZE: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SymbolEntry {
	pub offset: u32,
	pub size: u32,
	pub name: String,
}

#[derive(Debug, Clone)]
pub struct SymbolHit<'a> {
	pub name: &'a str,
	pub sym_offset: u64,
	pub in_sym_offset: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KsymTable {
	pub so_name: String,
	pub src_size: u64,
	pub src_mtime: i64,
	entries: Vec<SymbolEntry>,
}

impl KsymTable {
	pub fn entries(&self) -> &[SymbolEntry] {
		&self.entries
	}

	pub fn from_entries(so_name: String, mut entries: Vec<SymbolEntry>) -> Self {
		entries.sort_by_key(|e| e.offset);
		entries.dedup_by_key(|e| e.offset);
		Self {
			so_name,
			src_size: 0,
			src_mtime: 0,
			entries,
		}
	}

	pub fn parse(blob: &[u8]) -> Result<Self> {
		if blob.len() < KT_KSYM_HEADER_SIZE {
			return Err(CortexError::InvalidFormat("ksym blob too short".into()));
		}
		let magic = read_u32_le(blob, 0x00);
		let version = read_u32_le(blob, 0x04);
		if magic != KT_KSYM_MAGIC || version != KT_KSYM_VERSION {
			return Err(CortexError::InvalidFormat(format!(
				"invalid ksym header magic=0x{magic:08x} ver={version}"
			)));
		}
		let src_size = read_u64_le(blob, 0x08);
		let src_mtime = read_i64_le(blob, 0x10);
		let sym_count = read_u32_le(blob, 0x18) as usize;
		let strtab_size = read_u32_le(blob, 0x1C) as usize;
		let so_name = read_cstr(&blob[0x20..0x60]);

		let entries_bytes = sym_count
			.checked_mul(KT_KSYM_ENTRY_SIZE)
			.ok_or_else(|| CortexError::InvalidFormat("ksym entries overflow".into()))?;
		let strtab_off = KT_KSYM_HEADER_SIZE
			.checked_add(entries_bytes)
			.ok_or_else(|| CortexError::InvalidFormat("ksym strtab offset overflow".into()))?;
		let expected_len = strtab_off
			.checked_add(strtab_size)
			.ok_or_else(|| CortexError::InvalidFormat("ksym length overflow".into()))?;
		if blob.len() < expected_len {
			return Err(CortexError::InvalidFormat("ksym blob truncated".into()));
		}

		let strtab = &blob[strtab_off..strtab_off + strtab_size];
		let mut entries = Vec::with_capacity(sym_count);
		for i in 0..sym_count {
			let base = KT_KSYM_HEADER_SIZE + i * KT_KSYM_ENTRY_SIZE;
			let offset = read_u32_le(blob, base);
			let size = read_u32_le(blob, base + 4);
			let name_off = read_u32_le(blob, base + 8) as usize;
			if name_off >= strtab.len() {
				continue;
			}
			let name = read_cstr(&strtab[name_off..]);
			entries.push(SymbolEntry { offset, size, name });
		}

		entries.sort_by_key(|e| e.offset);
		Ok(Self {
			so_name,
			src_size,
			src_mtime,
			entries,
		})
	}

	pub fn len(&self) -> usize {
		self.entries.len()
	}

	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}

	pub fn lookup(&self, rel_offset: u64) -> Option<SymbolHit<'_>> {
		if rel_offset > u32::MAX as u64 || self.entries.is_empty() {
			return None;
		}
		let off = rel_offset as u32;
		let idx = self.entries.partition_point(|e| e.offset <= off);
		if idx == 0 {
			return None;
		}
		let cand = &self.entries[idx - 1];
		let delta = off - cand.offset;
		if cand.size > 0 && delta >= cand.size {
			return None;
		}
		if cand.size == 0 && delta > 0x10000 {
			return None;
		}
		Some(SymbolHit {
			name: &cand.name,
			sym_offset: cand.offset as u64,
			in_sym_offset: delta as u64,
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SymbolStore {
	tables: HashMap<String, KsymTable>,
}

impl SymbolStore {
	pub fn tables(&self) -> impl Iterator<Item = &KsymTable> {
		self.tables.values()
	}

	pub fn insert(&mut self, table: KsymTable) {
		self.tables.insert(table.so_name.clone(), table);
	}

	pub fn get(&self, so_name: &str) -> Option<&KsymTable> {
		self.tables.get(so_name)
	}

	pub fn lookup(&self, so_name: &str, rel_offset: u64) -> Option<SymbolHit<'_>> {
		self.tables.get(so_name)?.lookup(rel_offset)
	}

	pub fn len(&self) -> usize {
		self.tables.len()
	}

	pub fn is_empty(&self) -> bool {
		self.tables.is_empty()
	}
}
