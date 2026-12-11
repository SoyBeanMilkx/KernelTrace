use super::super::{GAP, ParsedRow, TraceIndex};
use super::effects::{Checked, MAX_EXPANSION};
use crate::arm64::mem::decode_mem_accesses;
use crate::format::KTRACE_REG_COUNT;
use crate::model::MemAccess;
use rustc_hash::FxHashMap;
use std::cell::OnceCell;

type Bytes = FxHashMap<u64, u8>;

fn observe(bytes: &mut Bytes, accesses: &[MemAccess], inputs_only: bool) {
	for m in accesses.iter().rev().filter(|m| !inputs_only || !m.is_write) {
		for (i, value) in m.value.to_le_bytes().into_iter().take(m.size as usize).enumerate() {
			if let Some(addr) = m.addr.checked_add(i as u64) {
				bytes.entry(addr).or_insert(value);
			}
		}
	}
}

// Parsed rows store capture-time snapshots first, followed by reconstructed instruction accesses.
fn snapshots(insn: u32, accesses: &[MemAccess]) -> &[MemAccess] {
	if insn & 0x0a00_0000 != 0x0800_0000 {
		return accesses;
	}
	let ordinary = insn & 0x3a00_0000 == 0x3800_0000 && insn & 0x3f20_0c00 != 0x3820_0000
		|| insn & 0x3e00_0000 == 0x2800_0000
		|| insn & 0x3b00_0000 == 0x1800_0000;
	if !ordinary {
		return &[];
	}
	let regs = [0; KTRACE_REG_COUNT];
	let count = decode_mem_accesses(0, insn, &regs, Some(&regs)).len();
	&accesses[..accesses.len().saturating_sub(count)]
}

pub(super) struct Evidence<'a> {
	pub(super) index: &'a TraceIndex,
	pub(super) tid: u32,
	pub(super) step: u64,
	pub(super) entry: &'a ParsedRow,
	resume: Option<&'a ParsedRow>,
	before: OnceCell<Bytes>,
	after: OnceCell<Bytes>,
	recent: OnceCell<Checked<Bytes>>,
}

impl<'a> Evidence<'a> {
	pub fn new(
		index: &'a TraceIndex,
		tid: u32,
		step: u64,
		entry: &'a ParsedRow,
		resume: Option<&'a ParsedRow>,
	) -> Self {
		Self {
			index,
			tid,
			step,
			entry,
			resume,
			before: OnceCell::new(),
			after: OnceCell::new(),
			recent: OnceCell::new(),
		}
	}

	pub fn pointer(&self, addr: u64) -> Checked<u64> {
		let mut bytes = [0; 8];
		for (i, b) in bytes.iter_mut().enumerate() {
			*b = self.incoming(address(addr, i as u64)?)?;
		}
		Ok(u64::from_le_bytes(bytes))
	}

	// A truncated input snapshot still proves use of the recorded prefix.
	pub fn string_prefix(&self, base: u64) -> (u64, bool) {
		for i in 0..MAX_EXPANSION {
			match address(base, i).and_then(|addr| self.incoming(addr)) {
				Ok(0) => return (i + 1, true),
				Ok(_) => (),
				Err(_) => return (i, false),
			}
		}
		(MAX_EXPANSION, false)
	}

	fn history(&self) -> Checked<Bytes> {
		let mut bytes = Bytes::default();
		if self.entry.flags & GAP != 0 {
			return Ok(bytes);
		}
		let lo = self.step.saturating_sub(256);
		for row in self
			.index
			.rows(self.tid, lo, (self.step - lo) as usize, None)
			.map_err(|_| "Could not read argument history")?
			.iter()
			.rev()
		{
			if row.invocation_id != self.entry.invocation || row.call_is_external || row.svc.is_some() {
				break;
			}
			// A store whose bytes the trace decoder could not reconstruct invalidates older evidence.
			if row.insn & 0x0a00_0000 == 0x0800_0000
				&& row.insn & (1 << 22) == 0
				&& !row.mem.iter().any(|m| m.is_write)
			{
				break;
			}
			let discards_load =
				row.insn & 31 == 31 || row.insn & 0x3e00_0000 == 0x2800_0000 && (row.insn >> 10) & 31 == 31;
			let accesses = if discards_load && !row.mem.iter().any(|m| m.is_write) {
				snapshots(row.insn, &row.mem)
			} else {
				&row.mem
			};
			observe(&mut bytes, accesses, false);
			if row.flags & GAP != 0 {
				break;
			}
		}
		Ok(bytes)
	}

	pub fn post(&self, addr: u64) -> Option<u8> {
		self.after
			.get_or_init(|| {
				let mut bytes = Bytes::default();
				if let Some(row) = self.resume {
					observe(&mut bytes, snapshots(row.insn, &row.mem), true);
				}
				bytes
			})
			.get(&addr)
			.copied()
	}

	fn captured(&self, addr: u64) -> Option<u8> {
		self.before
			.get_or_init(|| {
				let mut bytes = Bytes::default();
				observe(&mut bytes, &self.entry.mem, true);
				bytes
			})
			.get(&addr)
			.copied()
	}

	pub fn byte(&self, addr: u64) -> Checked<u8> {
		match (self.captured(addr), self.post(addr)) {
			(Some(a), Some(b)) if a != b => Err("Input changed across call"),
			(Some(b), _) | (_, Some(b)) => Ok(b),
			_ => self.incoming(addr),
		}
	}

	pub fn incoming(&self, addr: u64) -> Checked<u8> {
		if let Some(b) = self.captured(addr) {
			return Ok(b);
		}
		let recent = self.recent.get_or_init(|| self.history()).as_ref().map_err(|e| *e)?;
		recent
			.get(&addr)
			.copied()
			.or_else(|| self.index.static_byte(addr))
			.ok_or("Argument bytes needed for this call were not recorded")
	}
}

pub(super) fn address(base: u64, offset: u64) -> Checked<u64> {
	if base == 0 {
		return Err("Null string pointer in libc call");
	}
	base.checked_add(offset).ok_or("Invalid libc string address")
}

// Number of non-NUL bytes, capped by the actual argument bound if supplied.
pub(super) fn length(base: u64, limit: u64, mut byte: impl FnMut(u64) -> Checked<u8>) -> Checked<u64> {
	for i in 0..limit.min(MAX_EXPANSION) {
		if byte(address(base, i)?)? == 0 {
			return Ok(i);
		}
	}
	if limit > MAX_EXPANSION {
		return Err("String evidence exceeds 65,536 bytes");
	}
	Ok(limit)
}
