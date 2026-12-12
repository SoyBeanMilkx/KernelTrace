mod profile;

use super::index::{TRACE_PAGE_SIZE, Thread, TraceIndex, Workspace};
use super::parsed::ParsedRow;
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FULL_REGS,
	KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK,
};
use crate::model::CallNode;
pub use profile::{FunctionDelta, functions};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Deserialize)]
pub struct Range {
	pub tid: u32,
	pub start: u64,
	pub end: Option<u64>,
}

#[derive(Serialize)]
pub struct Site {
	pub step: u64,
	pub location: String,
	pub instruction: String,
	pub function: String,
	pub target: Option<String>,
}

#[derive(Serialize)]
pub struct Pair {
	pub left: Option<Site>,
	pub right: Option<Site>,
}

#[derive(Serialize)]
pub struct Difference {
	pub reason: &'static str,
	pub matched: u64,
	pub previous: Option<Pair>,
	pub at: Pair,
}

const END: u16 = KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK;
const EDGES: u16 = END | KTRACE_REC_ATOMIC_SKIP | KTRACE_REC_CALL_RETURN | KTRACE_REC_EXT_RETURN;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Address<'a> {
	image: Option<&'a str>,
	offset: u64,
}

impl Address<'_> {
	fn label(self) -> String {
		match self.image {
			Some(name) => format!("{name}+{:#x}", self.offset),
			None => format!("{:#x}", self.offset),
		}
	}
}

impl TraceIndex {
	fn diff_address(&self, pc: u64) -> Address<'_> {
		let session = self.session_info();
		let main = || Address {
			image: Some(session.module_name.as_str()),
			offset: pc - session.module_base,
		};
		if pc >= session.module_base && session.ranges.iter().any(|r| r.start <= pc && pc < r.end) {
			return main();
		}
		let maps = self.map_regions();
		let i = maps.partition_point(|m| m.start <= pc);
		if let Some(map) = i.checked_sub(1).and_then(|i| maps.get(i)).filter(|m| pc < m.end) {
			if map.path.starts_with('/')
				&& let Some(offset) = (pc - map.start).checked_add(map.file_offset)
			{
				let path = map.path.trim_end_matches(" (deleted)");
				let name = path.rsplit('/').next().unwrap_or(path);
				if name == session.module_name && pc >= session.module_base {
					return main();
				}
				return Address {
					image: Some(name),
					offset,
				};
			}
		} else if session.ranges.is_empty() && pc >= session.module_base && maps.is_empty() {
			return main();
		}
		Address {
			image: None,
			offset: pc,
		}
	}
}

struct Reader<'a> {
	index: &'a TraceIndex,
	data: &'a Workspace,
	thread: &'a Thread,
	calls: &'a [CallNode],
	end: u64,
	page: Option<usize>,
	rows: Vec<ParsedRow>,
}

impl<'a> Reader<'a> {
	fn new(index: &'a TraceIndex, range: Range) -> Result<Self> {
		let data = index.workspace()?;
		let thread = data
			.threads
			.get(&range.tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown comparison thread".into()))?;
		let end = range.end.map_or(thread.count, |n| n.saturating_add(1));
		if range.start >= end || end > thread.count {
			return Err(CortexError::InvalidArg(
				"Choose a recorded step range for both threads".into(),
			));
		}
		Ok(Self {
			index,
			data,
			thread,
			calls: data.calls.nodes(range.tid),
			end,
			page: None,
			rows: Vec::new(),
		})
	}

	fn load(&mut self, step: u64) -> Result<Option<&ParsedRow>> {
		if step >= self.end {
			return Ok(None);
		}
		let page = step as usize / TRACE_PAGE_SIZE;
		if self.page != Some(page) {
			self.rows = self.thread.blocks[page].read(&self.data.backing, &self.data.assembly)?;
			self.page = Some(page);
		}
		Ok(Some(&self.rows[step as usize % TRACE_PAGE_SIZE]))
	}

	fn site(&mut self, step: u64) -> Result<Option<Site>> {
		let Self {
			index, data, calls, ..
		} = *self;
		let Some(row) = self.load(step)? else {
			return Ok(None);
		};
		let op = &data.assembly[&row.insn];
		let target = call_target(calls, row, step).map(|c| index.diff_address(c.target_va).label());
		let instruction = if row.flags & KTRACE_REC_FUNC_RETURN != 0 {
			"Function return marker".into()
		} else if row.flags & KTRACE_REC_LOOP_BREAK != 0 {
			"Loop limit marker".into()
		} else {
			format!("{} {}", op.mnemonic, op.operands).trim_end().to_owned()
		};
		Ok(Some(Site {
			step,
			location: index.diff_address(row.pc).label(),
			instruction,
			function: calls
				.get(row.call as usize)
				.map_or("", |c| c.name.as_str())
				.into(),
			target,
		}))
	}
}

fn call_target<'a>(calls: &'a [CallNode], row: &ParsedRow, step: u64) -> Option<&'a CallNode> {
	row.target.as_ref()?;
	let first = calls.partition_point(|c| c.start_step < step);
	calls[first..]
		.iter()
		.take_while(|c| c.start_step == step)
		.find(|c| c.parent_id == Some(row.call))
}

fn address_difference(a: Address, b: Address) -> Option<&'static str> {
	if a == b {
		None
	} else if a.image.is_none() || b.image.is_none() {
		Some("unmapped")
	} else {
		Some("path")
	}
}

fn context_difference(
	left: &TraceIndex,
	lc: &[CallNode],
	mut a: u32,
	right: &TraceIndex,
	rc: &[CallNode],
	mut b: u32,
) -> Option<&'static str> {
	loop {
		let (Some(x), Some(y)) = (lc.get(a as usize), rc.get(b as usize)) else {
			return Some("boundary");
		};
		if let Some(reason) =
			address_difference(left.diff_address(x.target_va), right.diff_address(y.target_va))
		{
			return Some(if reason == "path" { "context" } else { reason });
		}
		match (x.parent_id, y.parent_id) {
			(Some(p), Some(q)) => {
				a = p;
				b = q;
			}
			(None, None) => return None,
			_ => return Some("context"),
		}
	}
}

pub fn compare(
	left: &TraceIndex,
	right: &TraceIndex,
	a: Range,
	b: Range,
	include_code: bool,
	mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<Difference> {
	let mut l = Reader::new(left, a)?;
	let mut r = Reader::new(right, b)?;
	let total = (l.end - a.start).min(r.end - b.start);
	let (lc, rc) = (l.calls, r.calls);
	let lost = |index: &TraceIndex| {
		index
			.session_info()
			.meta
			.as_ref()
			.is_some_and(|m| m.dropped_records > 0)
	};
	let (lost_l, lost_r) = (lost(left), lost(right));
	let mut previous_inv = None;
	let mut previous_calls = None;
	let mut matched = 0;
	let reason = loop {
		if matched % TRACE_PAGE_SIZE as u64 == 0
			&& (left.cancelled.load(Ordering::Relaxed)
				|| right.cancelled.load(Ordering::Relaxed)
				|| !progress(matched, total))
		{
			return Err(CortexError::InvalidArg("Trace comparison cancelled".into()));
		}
		if matched == 0 && std::ptr::eq(left, right) && a.tid == b.tid && a.start == b.start {
			matched = total;
			break match l.end.cmp(&r.end) {
				std::cmp::Ordering::Less => "left_end",
				std::cmp::Ordering::Greater => "right_end",
				std::cmp::Ordering::Equal => "equal",
			};
		}
		let (ls, rs) = (a.start + matched, b.start + matched);
		let (x, y) = match (l.load(ls)?, r.load(rs)?) {
			(Some(x), Some(y)) => (x, y),
			(None, None) => break "equal",
			(None, _) => break "left_end",
			(_, None) => break "right_end",
		};
		if x.flags & EDGES != y.flags & EDGES
			|| previous_inv.is_some_and(|(p, q)| (p != x.invocation) != (q != y.invocation))
			|| matched > 0
				&& ((lost_l && x.flags & KTRACE_REC_FULL_REGS != 0)
					|| (lost_r && y.flags & KTRACE_REC_FULL_REGS != 0))
		{
			break "boundary";
		}
		previous_inv = Some((x.invocation, y.invocation));
		if x.flags & END == 0 {
			if let Some(reason) = address_difference(left.diff_address(x.pc), right.diff_address(y.pc)) {
				break reason;
			}
			if previous_calls != Some((x.call, y.call)) {
				if let Some(reason) = context_difference(left, lc, x.call, right, rc, y.call) {
					break reason;
				}
				previous_calls = Some((x.call, y.call));
			}
			if include_code && x.insn != y.insn {
				break "instruction";
			}
			match (call_target(lc, x, ls), call_target(rc, y, rs)) {
				(Some(a), Some(b)) => {
					if let Some(reason) =
						address_difference(left.diff_address(a.target_va), right.diff_address(b.target_va))
					{
						break if reason == "path" { "call_target" } else { reason };
					}
				}
				(None, None) => {}
				_ => break "boundary",
			}
		}
		matched += 1;
	};
	let mut pair = |offset| -> Result<Pair> {
		Ok(Pair {
			left: l.site(a.start + offset)?,
			right: r.site(b.start + offset)?,
		})
	};
	let previous = matched.checked_sub(1).map(&mut pair).transpose()?;
	Ok(Difference {
		reason,
		matched,
		previous,
		at: pair(matched)?,
	})
}
