use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FULL_REGS,
	KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK, KTRACE_REC_MEM_SNAP, KTRACE_REG_COUNT, REC_GAP,
};
use crate::model::{AccessKind, MemAccess, TraceStep};
use rayon::prelude::*;

const INSN: usize = 2048;
const CHANGE: usize = INSN + 2048;
const MEMORY: usize = CHANGE + 4096;
const REGISTERS: usize = MEMORY + 2048;
const BYTES: usize = REGISTERS + KTRACE_REG_COUNT;
pub const LEGACY_COLUMNS: usize = BYTES + 256;
const SYSCALLS: usize = LEGACY_COLUMNS;
const EVENTS: usize = SYSCALLS + 64;
const NAMES: [&str; 14] = [
	"call", "return", "branch", "svc", "memory", "snapshot", "control", "full_regs", "atomic_skip",
	"external_return", "loop_break", "call_return", "function_return", "gap",
];
pub const COLUMNS: usize = EVENTS + NAMES.len();

#[derive(Clone, Copy, Default)]
pub struct Events(u16);

impl Events {
	fn new(pc: u64, insn: u32, flags: u16, target: bool, svc: bool, mem: &[MemAccess]) -> Self {
		let flow = classify_flow(pc, insn);
		let call = target || matches!(flow, FlowKind::CallDirect(_) | FlowKind::CallIndirect(_));
		let ret = flags & KTRACE_REC_FUNC_RETURN != 0 || matches!(flow, FlowKind::Return);
		let branch = matches!(flow, FlowKind::BranchDirect(_) | FlowKind::BranchIndirect(_))
			|| matches!(insn & 0x7e00_0000, 0x3400_0000 | 0x3600_0000)
			|| insn & 0xff00_0000 == 0x5400_0000;
		let control = flags & KTRACE_REC_MEM_SNAP == 0 && flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) != 0;
		let snapshot = mem.iter().any(|m| m.kind == AccessKind::Snapshot);
		let fields = [
			call, ret, branch, svc, !mem.is_empty(), snapshot, control,
			flags & KTRACE_REC_FULL_REGS != 0, flags & KTRACE_REC_ATOMIC_SKIP != 0,
			flags & KTRACE_REC_EXT_RETURN != 0, flags & KTRACE_REC_LOOP_BREAK != 0,
			flags & KTRACE_REC_CALL_RETURN != 0, flags & KTRACE_REC_FUNC_RETURN != 0, flags & REC_GAP != 0,
		];
		Self(fields.into_iter().enumerate().fold(0, |bits, (i, set)| bits | (u16::from(set) << i)))
	}

	pub fn of(row: &TraceStep) -> Self {
		Self::new(row.pc, row.insn, row.flags, row.call_target.is_some(), row.svc.is_some(), &row.mem)
	}

	pub fn select<'a>(names: impl Iterator<Item = &'a str>) -> Self {
		let mut events = Self::default();
		for name in names {
			if let Some(id) = NAMES.iter().position(|&s| s == name) {
				events.0 |= 1 << id;
			}
		}
		events
	}

	pub fn matches(self, row: &TraceStep) -> bool {
		self.0 == 0 || self.0 & Self::of(row).0 != 0
	}

	fn ids(self) -> impl Iterator<Item = usize> {
		let mut bits = self.0;
		std::iter::from_fn(move || {
			if bits == 0 {
				return None;
			}
			let id = bits.trailing_zeros() as usize;
			bits &= bits - 1;
			Some(id)
		})
	}

	pub fn columns(self) -> Vec<usize> {
		self.ids().map(|id| EVENTS + id).collect()
	}

	pub fn names(self) -> Vec<&'static str> {
		self.ids().map(|id| NAMES[id]).collect()
	}
}

#[derive(Clone, Copy)]
pub enum Key {
	Pc(u64),
	Insn(u32),
	Changed(usize),
	ChangedTo(usize, u64),
	Equals(usize, u64),
	Svc(u32),
	Event(usize),
	Value(u64),
	Byte(u8),
}

impl Key {
	pub fn legacy(self) -> bool {
		matches!(self, Self::Pc(_) | Self::Insn(_) | Self::Changed(_) | Self::ChangedTo(_, _))
	}

	pub fn columns(self) -> [usize; 3] {
		let (value, offset, mask) = match self {
			Self::Pc(pc) => (pc, 0, 2047),
			Self::Insn(word) => (word as u64, INSN, 2047),
			Self::Changed(r) => return [REGISTERS + r; 3],
			Self::ChangedTo(r, value) | Self::Equals(r, value) => (value ^ (r as u64).wrapping_mul(0x9e3779b97f4a7c15), CHANGE, 4095),
			Self::Svc(number) => (u64::from(number), SYSCALLS, 63),
			Self::Event(id) => return [EVENTS + id; 3],
			Self::Value(value) => (value, MEMORY, 2047),
			Self::Byte(value) => return [BYTES + usize::from(value); 3],
		};
		let mut x = value;
		x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
		x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
		x ^= x >> 31;
		[0, 21, 42].map(|shift| offset + ((x >> shift) as usize & mask))
	}
}

impl TraceIndex {
	pub fn search_columns(&self, tid: u32, start: usize, count: usize) -> Result<Vec<Vec<u64>>> {
		let data = self.workspace()?;
		let thread = data
			.threads
			.get(&tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		let pages = thread
			.blocks
			.get(start..start.saturating_add(count))
			.ok_or_else(|| CortexError::InvalidArg("Invalid block range".into()))?;
		pages
			.par_chunks(64)
			.enumerate()
			.map(|(group, blocks)| {
				let mut columns = vec![0u64; COLUMNS];
				for (i, block) in blocks.iter().enumerate() {
					let bit = 1u64 << i;
					let first = ((start + group * 64 + i) * TRACE_PAGE_SIZE) as u64;
					let end = first + block.count as u64;
					let next = thread.segments.partition_point(|&step| step <= first);
					let boundary = thread.segments.get(next).copied().unwrap_or(thread.count) <= end;
					let mut unknown = false;
					let mut events = Events::default();
					let mut insert = |key: Key| {
						for column in key.columns() {
							columns[column] |= bit;
						}
					};
					for (step, row) in block.read(&data.backing, &data.assembly)?.into_iter().enumerate() {
						insert(Key::Pc(row.pc));
						insert(Key::Insn(row.insn));
						events.0 |= Events::new(row.pc, row.insn, row.flags, row.target.is_some(), row.svc.is_some(), &row.mem).0;
						if let Some(svc) = row.svc {
							insert(Key::Svc(svc.number));
						}
						if step == 0 || row.reset.is_some() {
							for (id, &value) in row.reset.as_deref().unwrap_or(&[0; KTRACE_REG_COUNT]).iter().enumerate() {
								insert(Key::Equals(id, value));
							}
						}
						for (id, after) in row.changes {
							insert(Key::Changed(id as usize));
							insert(Key::ChangedTo(id as usize, after));
						}
						for access in row.mem {
							if let Some(value) = access.value && access.size <= 8 {
								insert(Key::Value(value));
								for &byte in &value.to_le_bytes()[..access.size as usize] {
									insert(Key::Byte(byte));
								}
							} else {
								unknown = true;
							}
						}
					}
					for id in events.ids() {
						insert(Key::Event(id));
					}
					if boundary {
						for group in [CHANGE..MEMORY, REGISTERS..BYTES] {
							for word in &mut columns[group] {
								*word |= bit;
							}
						}
					}
					if unknown {
						for group in [MEMORY..REGISTERS, BYTES..LEGACY_COLUMNS] {
							for word in &mut columns[group] {
								*word |= bit;
							}
						}
					}
				}
				Ok(columns)
			})
			.collect()
	}

	pub fn address_blocks(&self, tid: u32, start: u64, last: u64, fold: bool) -> Result<Vec<u64>> {
		let data = self.workspace()?;
		let thread = data
			.threads
			.get(&tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		if start > last || last - start > 65535 {
			return Err(CortexError::InvalidArg("Invalid address window".into()));
		}
		let mut result = vec![0; thread.blocks.len().div_ceil(64)];
		let memory = thread.history(data)?;
		for region in (start >> 4)..=(last >> 4) {
			let lo = start.saturating_sub(region << 4);
			let hi = (last - (region << 4)).min(15);
			let mask = (u16::MAX << lo) & (u16::MAX >> (15 - hi));
			for tag in 0..=if fold { u8::MAX } else { 0 } {
				let key = if fold { super::memory::address::with_tag(region << 4, tag) >> 4 } else { region };
				if let Some(list) = memory.get(&key) {
					for &(block, touched) in list {
						if touched & mask != 0 {
							result[block / 64] |= 1 << (block % 64);
						}
					}
				}
			}
		}
		Ok(result)
	}
}
