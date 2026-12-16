use super::*;
use cortex_core::engine::index::TRACE_PAGE_SIZE;
use cortex_core::model::{CallNode, TraceStep};
use std::cell::RefMut;

mod calls;
mod decode;
mod external;
pub(super) use external::Boundaries;
mod memory;
mod search;

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	match q.cmd.as_str() {
		"decode" => decode::run(ctx, q),
		"search" => search::run(ctx, q),
		"memory" => memory::run(ctx, q),
		"calls" => calls::run(ctx, q),
		_ => Err(invalid("Unknown logical command")),
	}
}

fn forbid(q: &Query, names: &[&str]) -> Result<()> {
	if let Some(key) = names.iter().find(|&&key| q.args.get(key).is_some()) {
		return Err(invalid(format!("--{} is incompatible with this selection", key.replace('_', "-"))));
	}
	Ok(())
}

fn thread_id(q: &Query) -> Result<u32> {
	q.n("tid").ok_or_else(|| invalid("--tid is required"))
}

pub(super) fn length(index: &TraceIndex, tid: u32) -> Result<u64> {
	index
		.status()
		.threads
		.into_iter()
		.find(|t| t.tid == tid)
		.map(|t| t.step_count)
		.ok_or_else(|| error("NOT_FOUND", "Unknown thread").details(json!({"tid":tid})))
}

pub(super) fn anchor(index: &TraceIndex, q: &Query) -> Result<(u32, u64)> {
	let tid = thread_id(q)?;
	let step = q.u("step").ok_or_else(|| invalid("--step is required"))?;
	check_step(tid, step, length(index, tid)?, None)?;
	Ok((tid, step))
}

pub(super) fn node(index: &TraceIndex, tid: u32, id: u32) -> Result<&CallNode> {
	index
		.nodes(tid)?
		.get(id as usize)
		.ok_or_else(|| error("NOT_FOUND", "Unknown call").details(json!({"tid":tid,"call_id":id})))
}

fn check_step(tid: u32, step: u64, count: u64, position: Option<usize>) -> Result<()> {
	if step < count {
		return Ok(());
	}
	let mut details = json!({"tid":tid,"step":step.to_string(),"step_count":count.to_string()});
	if let Some(i) = position {
		details["request_index"] = json!(i);
	}
	Err(error("OUT_OF_RANGE", format!("Step {step} is outside T{tid}. Expected 0 <= step < {count}")).details(details))
}

#[derive(Clone, Copy)]
struct Window {
	tid: u32,
	count: u64,
	start: u64,
	end: u64,
}

pub(super) fn step_range(q: &Query, tid: u32, count: u64) -> Result<[u64; 2]> {
	let start = q.u("start").unwrap_or(0);
	let end = q.u("end").unwrap_or(count);
	if start > end || end > count {
		return Err(error("OUT_OF_RANGE", format!("Invalid T{tid} range [{start}, {end}). Expected 0 <= start <= end <= {count}, end is exclusive"))
			.details(json!({"tid":tid,"step_count":count.to_string(),"start":start.to_string(),"end":end.to_string()})));
	}
	Ok([start, end])
}

fn windows(index: &TraceIndex, q: &Query) -> Result<Vec<Window>> {
	let tid = q.n("tid");
	let mut rows = Vec::new();
	for thread in index.status().threads {
		if tid.is_some_and(|id| id != thread.tid) {
			continue;
		}
		let count = thread.step_count;
		let [start, end] = step_range(q, thread.tid, count)?;
		rows.push(Window { tid: thread.tid, count, start, end });
	}
	if let Some(id) = tid
		&& rows.is_empty() {
		return Err(error("NOT_FOUND", "Unknown thread").details(json!({"tid":id})));
	}
	if q.desc() {
		rows.reverse();
	}
	Ok(rows)
}

fn scope(page: &mut Page, q: &Query, ranges: &[Window]) {
	if q.args.get("steps").is_some() || q.u("step").is_some() {
		return;
	}
	page.scope["direction"] = json!(q.s("direction").unwrap_or("asc"));
	if q.n("tid").is_some()
		&& let [r] = ranges {
		page.scope["start"] = json!(r.start.to_string());
		page.scope["end"] = json!(r.end.to_string());
	}
	if q.n("call").is_some() && q.cmd != "calls" {
		page.scope["scope"] = json!(q.s("scope").unwrap_or("inclusive"));
	}
}

pub(super) struct Block {
	tid: u32,
	id: usize,
	registers: bool,
	assembly: bool,
	rows: Vec<TraceStep>,
}

struct Selection<'a> {
	index: &'a TraceIndex,
	ranges: Vec<Window>,
	current: usize,
	base: u64,
	total: u64,
	desc: bool,
	inv: Option<u32>,
	owner: Option<u32>,
	cache: RefMut<'a, Option<Block>>,
	registers: bool,
	assembly: bool,
}

struct Step<'a> {
	row: &'a TraceStep,
	segment: usize,
	after: bool,
	included: bool,
}

impl<'a> Selection<'a> {
	fn new(ctx: &'a Context, q: &Query, mut ranges: Vec<Window>, registers: bool, assembly: bool) -> Result<Self> {
		let index = ctx.index()?;
		let mut owner = None;
		if let Some(id) = q.n("call") {
			let call = node(index, thread_id(q)?, id)?;
			let r = &mut ranges[0];
			r.start = r.start.max(call.body_start());
			r.end = r.end.min(call.end_step + 1).max(r.start);
			if q.s("scope") == Some("self") {
				owner = Some(id);
			}
		}
		Ok(Self {
			index,
			total: ranges.iter().map(|r| r.end - r.start).sum(),
			ranges,
			current: 0,
			base: 0,
			desc: q.desc(),
			inv: q.n("inv"),
			owner,
			cache: ctx.steps.borrow_mut(),
			registers,
			assembly,
		})
	}

	fn locate(&mut self, pos: u64) -> (Window, u64) {
		let mut r = self.ranges[self.current];
		while pos - self.base >= r.end - r.start {
			self.base += r.end - r.start;
			self.current += 1;
			r = self.ranges[self.current];
		}
		let offset = pos - self.base;
		let step = if self.desc { r.end - 1 - offset } else { r.start + offset };
		(r, step)
	}

	fn read(&mut self, q: &Query, pos: u64) -> Result<Step<'_>> {
		let (r, step) = self.locate(pos);
		let block = step as usize / TRACE_PAGE_SIZE;
		if self.cache.as_ref().is_none_or(|b| {
			b.tid != r.tid || b.id != block || self.registers && !b.registers || self.assembly && !b.assembly
		}) {
			q.check()?;
			*self.cache = Some(Block {
				tid: r.tid,
				id: block,
				registers: self.registers,
				assembly: self.assembly,
				rows: self.index.step_block(r.tid, block, self.registers, self.assembly)?,
			});
		}
		let row = self
			.cache
			.as_ref()
			.and_then(|b| b.rows.get(step as usize % TRACE_PAGE_SIZE))
			.ok_or_else(|| error("CORRUPT_INPUT", "Missing indexed step"))?;
		let segments = self.index.segments(r.tid)?;
		let next = segments.partition_point(|&v| v <= step);
		Ok(Step {
			row,
			segment: next.saturating_sub(1),
			after: step + 1 < segments.get(next).copied().unwrap_or(r.count),
			included: self.inv.is_none_or(|v| v == row.invocation_id) && self.owner.is_none_or(|v| v == row.call_id),
		})
	}
}

fn target<'a>(index: &'a TraceIndex, row: &TraceStep) -> Result<Option<&'a CallNode>> {
	if row.call_target.is_none() {
		return Ok(None);
	}
	Ok(cortex_core::engine::callgraph::target_at(index.nodes(row.tid)?, row.step, row.call_id))
}
