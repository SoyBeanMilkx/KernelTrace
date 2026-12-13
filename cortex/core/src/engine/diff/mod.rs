mod profile;

use super::index::{TRACE_PAGE_SIZE, Thread, TraceIndex, Workspace};
use super::parsed::ParsedRow;
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, DISCONTINUITY,
	KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK,
};
use crate::model::{CallNode, Confidence};
pub use profile::{Counts, FunctionDelta, function_changes, functions};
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
	#[serde(skip)]
	pub pc: u64,
	#[serde(skip)]
	pub call: u32,
	#[serde(skip)]
	pub insn: Option<u32>,
	#[serde(skip)]
	pub mnemonic: Option<String>,
	#[serde(skip)]
	pub operands: Option<String>,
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
	pub confidence: Confidence,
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

fn location(index: &TraceIndex, pc: u64, same: bool) -> Address<'_> {
	if same {
		Address { image: None, offset: pc }
	} else {
		index.diff_address(pc)
	}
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
		let maps = self.map_regions();
		let i = maps.partition_point(|m| m.start <= pc);
		if let Some(map) = i.checked_sub(1).and_then(|i| maps.get(i)).filter(|m| pc < m.end)
			&& map.path.starts_with('/')
			&& let Some(offset) = (pc - map.start).checked_add(map.file_offset)
		{
			return Address { image: Some(map.path.trim_end_matches(" (deleted)")), offset };
		}
		if !session.module_name.is_empty() && pc >= session.module_base
			&& session.ranges.iter().any(|r| r.start <= pc && pc < r.end)
		{
			return Address { image: Some(&session.module_name), offset: pc - session.module_base };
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
			pc: row.pc,
			call: row.call,
			insn: (row.flags & END == 0).then_some(row.insn),
			mnemonic: (row.flags & END == 0).then(|| op.mnemonic.clone()),
			operands: (row.flags & END == 0).then(|| op.operands.clone()),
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
	super::callgraph::target_at(calls, step, row.call)
}

pub fn compare(
	left: &TraceIndex,
	right: &TraceIndex,
	a: Range,
	b: Range,
	include_code: bool,
	progress: impl FnMut(u64, u64) -> bool,
) -> Result<Difference> {
	compare_scoped(left, right, [a, b], [None, None], include_code, progress)
}

mod path;
pub use path::compare_scoped;
