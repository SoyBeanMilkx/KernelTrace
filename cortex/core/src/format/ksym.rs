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
	pub raw_name: &'a str,
	pub sym_offset: u64,
	pub in_sym_offset: u64,
}

#[derive(Default)]
struct DisplayName(String);

impl std::fmt::Write for DisplayName {
	fn write_str(&mut self, text: &str) -> std::fmt::Result {
		if self.0.len() + text.len() > 8192 {
			return Err(std::fmt::Error);
		}
		self.0.push_str(text);
		Ok(())
	}
}

fn demangle(name: &str) -> Option<String> {
	if !name.starts_with("_Z") || name.len() > 4096 {
		return None;
	}
	let sym = cpp_demangle::Symbol::new(name).ok()?;
	let options = cpp_demangle::DemangleOptions::new().no_params().no_return_type();
	let mut label = DisplayName::default();
	sym.structured_demangle(&mut label, &options).ok()?;
	Some(label.0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KsymTable {
	pub so_name: String,
	pub src_size: u64,
	pub src_mtime: i64,
	entries: Vec<SymbolEntry>,
	display: HashMap<u32, String>,
}

impl KsymTable {
	pub fn entries(&self) -> &[SymbolEntry] {
		&self.entries
	}

	pub fn display_name<'a>(&'a self, entry: &'a SymbolEntry) -> &'a str {
		self.display.get(&entry.offset).unwrap_or(&entry.name)
	}

	pub fn from_entries(so_name: String, mut entries: Vec<SymbolEntry>) -> Self {
		entries.sort_by_key(|e| e.offset);
		entries.dedup_by_key(|e| e.offset);
		let display = entries.iter().filter_map(|e| Some((e.offset, demangle(&e.name)?))).collect();
		Self {
			display,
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

		let mut table = Self::from_entries(so_name, entries);
		table.src_size = src_size;
		table.src_mtime = src_mtime;
		Ok(table)
	}

	pub(crate) fn validate_attachment<'a>(&self, paths: impl Iterator<Item = &'a str>,
		recorded: Option<&Self>, previous: Option<&Self>, main: bool) -> Result<()> {
		let name = &self.so_name;
		let mut paths = paths.map(|p| p.trim_end_matches(" (deleted)"))
			.filter(|p| p.rsplit('/').next() == Some(name.as_str()));
		if let Some(path) = paths.next() {
			if paths.any(|p| p != path) {
				return Err(CortexError::InvalidArg(format!("Ambiguous module name {name}")));
			}
		} else if !main && recorded.is_none() {
			return Err(CortexError::InvalidArg(format!("Module {name} was not recorded")));
		}
		if recorded.into_iter().chain(previous).any(|t| !self.covers(t)) {
			return Err(CortexError::InvalidArg(format!("SO does not match recorded size or symbols for {name}")));
		}
		Ok(())
	}

	pub(crate) fn covers(&self, recorded: &Self) -> bool {
		self.so_name == recorded.so_name
			&& (recorded.src_size == 0 || self.src_size == recorded.src_size)
			&& recorded.entries.iter().all(|entry| self.entries
				.binary_search_by_key(&entry.offset, |e| e.offset)
				.is_ok_and(|i| self.entries[i] == *entry))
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
			raw_name: &cand.name,
			name: self.display_name(cand),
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
