use super::super::index::TraceIndex;
use super::observations::{self, Write};
use crate::error::Result;
use std::cell::OnceCell;

pub(super) struct Memory<'a> {
	pub index: &'a TraceIndex,
	pub tid: u32,
	pub step: u64,
	invocation: u32,
	writes: OnceCell<Vec<Write>>,
}

impl<'a> Memory<'a> {
	pub fn at(index: &'a TraceIndex, tid: u32, step: u64, invocation: u32) -> Self {
		Self {
			index,
			tid,
			step,
			invocation,
			writes: OnceCell::new(),
		}
	}

	pub fn file(&self, fd: i32) -> Result<Option<super::FileOrigin>> {
		let Some(open) = self.index.file_origin(self.tid, self.step, fd)? else { return Ok(None) };
		let entry = Self::at(self.index, self.tid, open.step, self.invocation);
		let bytes = entry.bytes(open.path, 512)?;
		let end = bytes.iter().take_while(|b| b.is_some_and(|v| v != 0)).count();
		let path = (end > 0 && bytes.get(end) == Some(&Some(0))).then(|| decode_string(&bytes, false));
		Ok(Some(super::FileOrigin { step: open.step, path }))
	}

	fn recent_writes(&self) -> Result<&[Write]> {
		if let Some(writes) = self.writes.get() {
			return Ok(writes);
		}
		let lo = self.step.saturating_sub(256);
		let rows = self
			.index
			.rows(self.tid, lo, (self.step - lo) as usize + 1, None)?;
		let start = rows
			.iter()
			.rposition(|r| r.invocation_id != self.invocation || r.flags & crate::format::DISCONTINUITY != 0)
			.map_or(0, |i| i + 1);
		let mut writes = observations::writes(&rows[start..]);
		writes.retain(|w| w.step < self.step);
		Ok(self.writes.get_or_init(|| writes))
	}

	pub fn bytes(&self, address: u64, size: usize) -> Result<Vec<Option<u8>>> {
		let mut bytes = vec![(None, 0); size];
		let mut observed = vec![false; size];
		if address != 0 {
			for cell in self.index.memory(self.tid, self.step, address, size)? {
				bytes[cell.offset] = (cell.current_value(), cell.stale.map_or(cell.step, |(since, _)| since));
				observed[cell.offset] = true;
			}
		}
		for write in self.recent_writes()? {
			write.apply(address, &mut bytes);
		}
		if address != 0 {
			for (i, cell) in bytes.iter_mut().enumerate() {
				if !observed[i] && cell.0.is_none() && cell.1 == 0 {
					cell.0 = self.index.static_byte(address.wrapping_add(i as u64));
				}
			}
		}
		Ok(bytes.into_iter().map(|v| v.0).collect())
	}

	pub fn complete_utf(&self, address: u64) -> Option<String> {
		if address == 0 {
			return None;
		}
		let mut text = Vec::new();
		for byte in self.bytes(address, 512).ok()? {
			match byte? {
				0 if text.is_empty() => return None,
				0 => return Some(cesu8::from_java_cesu8(&text).ok()?.into_owned()),
				b => text.push(b),
			}
		}
		None
	}

	pub fn string(&self, address: u64, modified_utf: bool) -> Result<String> {
		if address == 0 {
			return Ok("NULL".into());
		}
		let bytes = self.bytes(address, 512)?;
		Ok(decode_string(&bytes, modified_utf))
	}

	fn collect_returned_bytes(
		&self,
		step: u64,
		address: u64,
		len: usize,
	) -> Result<Vec<Option<u8>>> {
		let mut bytes = vec![None; len];
		for (idx, row) in self
			.index
			.rows(self.tid, step, 128, None)?
			.into_iter()
			.enumerate()
		{
			if row.invocation_id != self.invocation || row.flags & crate::format::DISCONTINUITY != 0 {
				break;
			}
			let boundary = row.call_target.is_some()
				|| row.svc.is_some()
				|| row.insn & 0x0e40_0000 == 0x0c00_0000;
			if idx > 0 && boundary {
				break;
			}
			for access in row.mem {
				let off = access.addr.wrapping_sub(address);
				if access.is_write()
					&& access.addr < address.saturating_add(len as u64)
					&& address < access.addr.saturating_add(u64::from(access.size))
				{
					return Ok(bytes);
				}
				let Some(value) = access.value else { continue };
				for i in 0..access.size {
					if let Some(dst) = bytes.get_mut(off.wrapping_add(u64::from(i)) as usize) {
						dst.get_or_insert(value.to_le_bytes()[i as usize]);
					}
				}
			}
			if idx == 0 && boundary {
				break;
			}
		}
		for (i, slot) in bytes.iter_mut().enumerate() {
			if slot.is_none() {
				*slot = self.index.static_byte(address.wrapping_add(i as u64));
			}
		}
		Ok(bytes)
	}

	pub fn returned_string(&self, step: u64, address: u64, modified_utf: bool) -> Result<String> {
		if address == 0 {
			return Ok("NULL".into());
		}
		let bytes = self.collect_returned_bytes(step, address, 512)?;
		Ok(decode_string(&bytes, modified_utf))
	}

	pub fn returned_sized_string(
		&self,
		step: u64,
		address: u64,
		ret_len: Option<u64>,
	) -> Result<String> {
		if address == 0 {
			return Ok("NULL".into());
		}
		let Some(raw_len) = ret_len else {
			return self.returned_string(step, address, false);
		};
		let signed = raw_len as i64;
		if signed < 0 {
			return Ok(format!("{address:#x}"));
		}
		if signed == 0 {
			return Ok("\"\"".into());
		}
		let len = (signed as usize).min(512);
		let truncated = (signed as usize) > 512;
		let bytes = self.collect_returned_bytes(step, address, len)?;
		Ok(decode_sized_string(&bytes, truncated))
	}
}

fn format_bytes(prefix: &[u8], modified_utf: bool) -> String {
	let decoded = if modified_utf {
		cesu8::from_java_cesu8(prefix).ok()
	} else {
		std::str::from_utf8(prefix)
			.ok()
			.map(std::borrow::Cow::Borrowed)
	};
	match decoded {
		Some(s) => format!("{s:?}"),
		None => {
			let mut escaped = String::from("\"");
			for b in prefix.iter().copied() {
				escaped.extend(std::ascii::escape_default(b).map(char::from));
			}
			escaped.push('"');
			escaped
		}
	}
}

fn decode_string(bytes: &[Option<u8>], modified_utf: bool) -> String {
	let prefix: Vec<u8> = bytes
		.iter()
		.copied()
		.map_while(|v| v.filter(|b| *b != 0))
		.collect();
	let end = bytes.get(prefix.len());
	if prefix.is_empty() && end != Some(&Some(0)) {
		return "Bytes not recorded".into();
	}
	let text = format_bytes(&prefix, modified_utf);
	match end {
		Some(Some(0)) => text,
		None => format!("{text} … (preview)"),
		_ => format!("{text} … (missing bytes)"),
	}
}

fn decode_sized_string(bytes: &[Option<u8>], truncated: bool) -> String {
	let prefix: Vec<u8> = bytes.iter().copied().map_while(|v| v).collect();
	if prefix.is_empty() {
		return "Bytes not recorded".into();
	}
	let text = format_bytes(&prefix, false);
	if prefix.len() < bytes.len() {
		format!("{text} … (missing bytes)")
	} else if truncated {
		format!("{text} … (preview)")
	} else {
		text
	}
}
