use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::format::{KTRACE_REC_FULL_REGS, KTRACE_REG_COUNT};
use crate::model::{AccessKind, Confidence, MemAccess};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct RegisterTest {
	pub index: usize,
	pub value: String,
	#[serde(default)]
	pub changed_to: bool,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
	Any,
	Read,
	Write,
	Snapshot,
}

#[derive(Deserialize)]
pub struct MemoryTest {
	pub address: Option<String>,
	pub length: u64,
	pub access: Access,
	pub value: Option<String>,
	#[serde(default)]
	pub byte: bool,
}

#[derive(Deserialize)]
pub struct Query {
	pub tid: u32,
	pub start: u64,
	pub end: u64,
	pub call: Option<u32>,
	#[serde(default)]
	pub include_children: bool,
	pub register: Option<RegisterTest>,
	pub memory: Option<MemoryTest>,
}

#[derive(Serialize)]
pub struct Hit {
	pub step: u64,
	pub call: u32,
	pub pc: String,
	pub instruction: String,
	pub function: String,
	pub kind: Option<AccessKind>,
	pub confidence: Confidence,
	pub address: Option<String>,
	pub size: u8,
	pub value: Option<String>,
}

#[derive(Serialize)]
pub struct Page {
	pub hits: Vec<Hit>,
	pub next: Option<u64>,
}

fn invalid(message: &str) -> CortexError {
	CortexError::InvalidArg(message.into())
}
fn word(text: &str) -> Result<u64> {
	let s = text.trim();
	u64::from_str_radix(
		s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s),
		16,
	)
	.map_err(|_| invalid("Enter a hexadecimal value of at most 64 bits"))
}

pub struct MemoryFilter {
	access: Access,
	range: Option<(u64, u64)>,
	value: Option<u64>,
	byte: bool,
}

pub enum MemoryMatch {
	Miss,
	Unknown,
	Hit { start: u64, size: u8, byte_offsets: Vec<u8> },
}

impl MemoryFilter {
	pub fn new(test: MemoryTest) -> Result<Self> {
		let range = test
			.address
			.map(|text| {
				let address = word(&text)?;
				let last = test
					.length
					.checked_sub(1)
					.and_then(|n| address.checked_add(n))
					.ok_or_else(|| invalid("Invalid address range"))?;
				Ok::<_, CortexError>((address, last))
			})
			.transpose()?;
		let value = test.value.as_deref().map(word).transpose()?;
		if test.byte && value.is_some_and(|v| v > 255) {
			return Err(invalid("A byte must fit in 8 bits"));
		}
		Ok(Self {
			access: test.access,
			range,
			value,
			byte: test.byte,
		})
	}

	pub fn evaluate(&self, item: &MemAccess) -> MemoryMatch {
		if !matches!(
			(self.access, item.kind),
			(Access::Any, _)
				| (Access::Read, AccessKind::Read)
				| (Access::Write, AccessKind::Write)
				| (Access::Snapshot, AccessKind::Snapshot)
		) {
			return MemoryMatch::Miss;
		}
		let (lo, hi) = self.range.unwrap_or((0, u64::MAX));
		let first = lo.max(item.addr);
		let last = hi.min(item.addr.saturating_add(u64::from(item.size) - 1));
		if first > last {
			return MemoryMatch::Miss;
		}
		let mut byte_offsets = Vec::new();
		if let Some(wanted) = self.value {
			let Some(value) = item.value else { return MemoryMatch::Unknown };
			if self.byte {
				for at in first..=last {
					let offset = (at - item.addr) as u8;
					if value >> (8 * offset) & 255 == wanted {
						byte_offsets.push(offset);
					}
				}
				if byte_offsets.is_empty() {
					return MemoryMatch::Miss;
				}
			} else if value != wanted {
				return MemoryMatch::Miss;
			}
		}
		MemoryMatch::Hit { start: first, size: (last - first + 1) as u8, byte_offsets }
	}

	fn matches(&self, item: &MemAccess, mut emit: impl FnMut(u64, u8, Option<u64>)) {
		let MemoryMatch::Hit { start, size, byte_offsets } = self.evaluate(item) else { return };
		if byte_offsets.is_empty() {
			let value = item.value.map(|v| (v >> (8 * (start - item.addr))) & (u64::MAX >> (8 * (8 - size))));
			emit(start, size, value);
		} else {
			for offset in byte_offsets {
				emit(item.addr + u64::from(offset), 1, self.value);
			}
		}
	}
}

impl TraceIndex {
	pub fn condition_page(&self, query: Query, cursor: u64, limit: usize) -> Result<Page> {
		let data = self.workspace()?;
		let thread = data
			.threads
			.get(&query.tid)
			.ok_or_else(|| invalid("Unknown thread"))?;
		let mut start = query.start.max(cursor);
		let mut end = query.end;
		if query.end >= thread.count || query.start > end {
			return Err(invalid("Invalid step range"));
		}
		if let Some(call) = query.call {
			let node = data
				.calls
				.node(query.tid, call)
				.ok_or_else(|| invalid("Unknown call"))?;
			start = start.max(node.body_start());
			end = end.min(node.end_step);
		}
		if query.register.is_none() && query.memory.is_none() {
			return Err(invalid("Choose a search condition"));
		}
		let register = query
			.register
			.map(|r| {
				if r.index >= KTRACE_REG_COUNT {
					return Err(invalid("Invalid register"));
				}
				Ok((r.index, word(&r.value)?, r.changed_to))
			})
			.transpose()?;
		let memory = query.memory.map(MemoryFilter::new).transpose()?;
		let range = memory.as_ref().and_then(|m| m.range);
		let names = self.names.read().unwrap();
		let mut page = Page {
			hits: Vec::new(),
			next: None,
		};
		let mut block = start as usize / TRACE_PAGE_SIZE;
		let mut read = 0;
		while start <= end && (block as u64) <= end / TRACE_PAGE_SIZE as u64 {
			if let Some((a, b)) = range
				&& (b >> 4) - (a >> 4) < 64
			{
				let history = thread.history(data)?;
				let next = ((a >> 4)..=(b >> 4))
					.filter_map(|key| {
						let list = history.get(&key)?;
						list.get(list.partition_point(|&(i, _)| i < block)).map(|v| v.0)
					})
					.min();
				let Some(next) = next else { break };
				block = next;
			}
			let base = (block * TRACE_PAGE_SIZE) as u64;
			if base > end {
				break;
			}
			if read == 16 {
				page.next = Some(base);
				break;
			}
			let mut regs = [0; KTRACE_REG_COUNT];
			for (i, row) in thread.blocks[block]
				.read(&data.backing, &data.assembly)?
				.into_iter()
				.enumerate()
			{
				if let Some(reset) = &row.reset {
					regs.copy_from_slice(reset);
				}
				let pre = regs;
				for &(r, v) in &row.changes {
					regs[r as usize] = v;
				}
				let step = base + i as u64;
				if step < start
					|| step > end
					|| !query.include_children && query.call.is_some_and(|call| call != row.call)
				{
					continue;
				}
				if register.is_some_and(|(r, v, changed)| {
					if changed {
						pre[r] == regs[r] || regs[r] != v
					} else {
						pre[r] != v
					}
				}) {
					continue;
				}
				let register_confidence = if register.is_some_and(|(_, _, changed)| !changed)
					&& row.flags & KTRACE_REC_FULL_REGS != 0
				{
					Confidence::Observed
				} else {
					Confidence::Derived
				};
				let mut emit = |item: Option<&MemAccess>, address: Option<u64>, size, value: Option<u64>| {
					let op = &data.assembly[&row.insn];
					page.hits.push(Hit {
						step,
						function: data
							.calls
							.nodes(query.tid)
							.get(row.call as usize)
							.map(|n| names.name(n).to_owned())
							.unwrap_or_default(),
						kind: item.map(|m| m.kind),
						confidence: item.map_or(register_confidence, MemAccess::confidence),
						call: row.call,
						pc: format!("{:#x}", row.pc),
						instruction: format!("{} {}", op.mnemonic, op.operands).trim_end().into(),
						address: address.map(|addr| format!("{addr:#x}")),
						size,
						value: value.map(|v| format!("{v:#x}")),
					});
				};
				if let Some(filter) = &memory {
					for item in &row.mem {
						filter.matches(item, |addr, size, value| {
							emit(Some(item), Some(addr), size, value)
						});
					}
				} else {
					emit(None, None, 0, None);
				}
				if page.hits.len() >= limit.clamp(1, 64) {
					page.next = (step < end).then_some(step + 1);
					return Ok(page);
				}
			}
			read += 1;
			block += 1;
		}
		Ok(page)
	}
}
