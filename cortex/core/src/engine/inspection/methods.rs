use super::{Field, Method, memory::Memory};
use crate::error::Result;
use crate::model::MapRegionInfo;

fn pointer(bytes: &[Option<u8>]) -> Option<u64> {
	let mut value = [0; 8];
	for (dst, src) in value.iter_mut().zip(bytes) {
		*dst = (*src)?;
	}
	Some(u64::from_le_bytes(value))
}

fn function(addr: u64, maps: &[MapRegionInfo], session: &crate::model::TraceSessionInfo) -> String {
	if addr == 0 {
		return "NULL".into();
	}
	if session
		.ranges
		.iter()
		.any(|r| r.start <= addr && addr < r.end)
		&& let Some(offset) = addr.checked_sub(session.module_base)
	{
		return format!("{}+{offset:#x}", session.module_name);
	}
	if let Some(m) = maps.iter().find(|m| {
		m.start <= addr && addr < m.end && m.perms.contains('x') && m.path.starts_with('/')
	}) {
		let base = maps
			.iter()
			.filter(|other| other.path == m.path)
			.filter_map(|other| other.start.checked_sub(other.file_offset))
			.min()
			.unwrap_or(m.start);
		return format!(
			"{}+{:#x}",
			m.path.rsplit('/').next().unwrap_or(&m.path),
			addr - base
		);
	}
	format!("{addr:#x}")
}

pub(super) fn page(memory: &Memory, table: u64, count: usize, start: usize) -> Result<Vec<Method>> {
	let size = count.saturating_sub(start).min(16);
	if size == 0 || table == 0 {
		return Ok(Vec::new());
	}
	let Some(base) = table.checked_add((start as u64).saturating_mul(24)) else {
		return Ok(Vec::new());
	};
	if base.checked_add(size as u64 * 24 - 1).is_none() {
		return Ok(Vec::new());
	}
	let cells = memory.bytes(base, size * 24)?;
	let maps = memory.index.map_regions();
	let session = memory.index.session_info();
	let mut methods = Vec::with_capacity(size);
	for (i, row) in cells.as_chunks::<24>().0.iter().enumerate() {
		let string = |bytes: &[Option<u8>]| -> Result<Field> {
			Ok(match pointer(bytes) {
				Some(addr) => Field::address(memory.string(addr, true)?, addr),
				None => Field::missing(),
			})
		};
		methods.push(Method {
			index: start + i,
			name: string(&row[..8])?,
			signature: string(&row[8..16])?,
			function: pointer(&row[16..]).map_or_else(Field::missing, |addr| {
				Field::address(function(addr, maps, session), addr)
			}),
		});
	}
	Ok(methods)
}
