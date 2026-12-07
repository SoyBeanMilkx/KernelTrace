use std::collections::HashMap;

use crate::model::MapRegionInfo;

#[derive(Debug, Clone)]
pub struct MapEntry {
	pub start: u64,
	pub end: u64,
	pub perms: String,
	pub file_offset: u64,
	pub path: String,
	pub basename: String,
}

#[derive(Debug, Clone, Default)]
pub struct ProcMaps {
	entries: Vec<MapEntry>,
	module_bases: HashMap<String, u64>,
}

impl ProcMaps {
	pub fn parse(text: &str) -> Self {
		let mut entries = Vec::new();
		let mut module_bases: HashMap<String, u64> = HashMap::new();

		for raw_line in text.lines() {
			let line = raw_line.trim();
			if line.is_empty() {
				continue;
			}
			let mut parts = line.splitn(6, char::is_whitespace).filter(|s| !s.is_empty());
			let Some(range_str) = parts.next() else { continue };
			let Some(perms) = parts.next() else { continue };
			let Some(off_str) = parts.next() else { continue };
			let Some(_dev) = parts.next() else { continue };
			let Some(_inode) = parts.next() else { continue };
			let path = parts.next().map(str::trim).unwrap_or("").to_string();

			let Some((s_hex, e_hex)) = range_str.split_once('-') else { continue };
			let Ok(start) = u64::from_str_radix(s_hex, 16) else { continue };
			let Ok(end) = u64::from_str_radix(e_hex, 16) else { continue };
			let Ok(file_offset) = u64::from_str_radix(off_str, 16) else { continue };
			if end <= start {
				continue;
			}

			let clean_path = path.strip_suffix(" (deleted)").unwrap_or(&path);
			let basename = clean_path
				.rsplit('/')
				.next()
				.unwrap_or(clean_path)
				.to_string();

			if !clean_path.is_empty() && clean_path.starts_with('/') {
				let candidate_base = start.saturating_sub(file_offset);
				module_bases
					.entry(clean_path.to_string())
					.and_modify(|cur| {
						if start < *cur && file_offset == 0 {
							*cur = start;
						} else if candidate_base < *cur {
							*cur = candidate_base;
						}
					})
					.or_insert(candidate_base);
			}

			entries.push(MapEntry {
				start,
				end,
				perms: perms.to_string(),
				file_offset,
				path,
				basename,
			});
		}

		entries.sort_by_key(|e| e.start);
		Self { entries, module_bases }
	}

	pub fn len(&self) -> usize {
		self.entries.len()
	}

	pub fn is_empty(&self) -> bool {
		self.entries.is_empty()
	}

	pub fn entries(&self) -> &[MapEntry] {
		&self.entries
	}

	pub fn to_region_infos(&self) -> Vec<MapRegionInfo> {
		self.entries
			.iter()
			.map(|e| MapRegionInfo {
				start: e.start,
				end: e.end,
				perms: e.perms.clone(),
				file_offset: e.file_offset,
				path: e.path.clone(),
			})
			.collect()
	}

	pub fn find(&self, va: u64) -> Option<&MapEntry> {
		let idx = self.entries.partition_point(|e| e.start <= va);
		if idx == 0 {
			return None;
		}
		let cand = &self.entries[idx - 1];
		if va >= cand.start && va < cand.end {
			Some(cand)
		} else {
			None
		}
	}

	pub fn module_offset(&self, entry: &MapEntry, va: u64) -> u64 {
		let clean = entry.path.strip_suffix(" (deleted)").unwrap_or(&entry.path);
		if let Some(&base) = self.module_bases.get(clean) {
			if va >= base {
				return va - base;
			}
		}
		(va - entry.start) + entry.file_offset
	}
}
