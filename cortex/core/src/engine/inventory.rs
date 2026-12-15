use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use super::timeline::Clock;
use crate::error::{CortexError, Result};
use crate::format::{KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::collections::BTreeMap;

#[derive(Default, serde::Serialize)]
pub struct Invocation {
	pub id: u32,
	pub first: u64,
	pub last: u64,
	pub steps: u64,
	pub segments: u64,
	pub roots: u64,
}

#[derive(Default)]
pub struct Summary {
	pub first_tick: Option<u64>,
	pub last_tick: Option<u64>,
	pub instructions: u64,
	pub invocations: Vec<Invocation>,
	pub unfinished: Vec<(u64, u32)>,
}

pub type Inventory = BTreeMap<u32, Summary>;

impl TraceIndex {
	pub fn clock(&self, tid: u32) -> Result<&Clock> {
		self.workspace()?
			.threads
			.get(&tid)
			.and_then(|t| t.clock.get())
			.ok_or_else(|| CortexError::InvalidArg("Clock not scanned".into()))
	}

	pub fn invocations(&self, tid: u32, cancelled: impl Fn() -> bool) -> Result<Vec<Invocation>> {
		self.invocation_list(tid, true, cancelled)
	}

	pub fn invocation_spans(&self, tid: u32) -> Result<Vec<Invocation>> {
		self.invocation_list(tid, false, || false)
	}

	fn invocation_list(&self, tid: u32, merge: bool, cancelled: impl Fn() -> bool) -> Result<Vec<Invocation>> {
		let data = self.workspace()?;
		let thread = data.threads.get(&tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		let mut nodes = data.calls.nodes(tid);
		let mut segments = thread.segments.as_slice();
		let mut by_id = FxHashMap::default();
		let mut rows: Vec<Invocation> = Vec::new();
		let mut start = 0;
		while let Some(root) = nodes.first() {
			if cancelled() {
				return Err(CortexError::InvalidArg("Invocation query cancelled".into()));
			}
			if root.parent_id.is_some() || root.start_step != start || root.end_step < start
				|| root.end_step >= thread.count || segments.first() != Some(&start) {
				return Err(CortexError::InvalidFormat(format!("Invalid invocation at thread {tid} step {start}")));
			}
			let end = root.end_step + 1;
			let count = if segments.get(1).is_some_and(|&s| s < end) {
				segments.partition_point(|&s| s < end)
			} else {
				1
			};
			let id = root.invocation_id;
			let i = if merge {
				*by_id.entry(id).or_insert(rows.len())
			} else if rows.last().is_some_and(|row| row.id == id) {
				rows.len() - 1
			} else {
				rows.len()
			};
			if i == rows.len() {
				rows.push(Invocation { id, first: start, ..Invocation::default() });
			}
			let entry = &mut rows[i];
			entry.last = root.end_step;
			entry.steps += end - start;
			entry.segments += count as u64;
			entry.roots += 1;
			segments = &segments[count..];
			nodes = if nodes.get(1).is_some_and(|n| n.start_step < end) {
				&nodes[nodes.partition_point(|n| n.start_step < end)..]
			} else {
				&nodes[1..]
			};
			start = end;
		}
		if start != thread.count || !segments.is_empty() {
			return Err(CortexError::InvalidFormat(format!("Incomplete invocation coverage for thread {tid}")));
		}
		Ok(rows)
	}

	pub fn inventory(&self, cancelled: impl Fn() -> bool) -> Result<Inventory> {
		let data = self.workspace()?;
		let mut output = BTreeMap::new();
		for (&tid, thread) in &data.threads {
			let mut summary = Summary { invocations: self.invocations(tid, &cancelled)?, ..Summary::default() };
			let mut clock = thread.clock.get().is_none().then(Clock::default);
			let mut step = 0;
			let calls = data.calls.nodes(tid);
			for blocks in thread.blocks.chunks(128) {
				if cancelled() {
					return Err(CortexError::InvalidArg("Inventory cancelled".into()));
				}
				let pages = blocks
					.par_iter()
					.map(|block| {
						let rows = block.read(&data.backing, &data.assembly)?;
						Ok(rows
							.into_iter()
							.map(|row| (row.invocation, row.timestamp, row.insn, row.flags, row.call))
							.collect::<Vec<_>>())
					})
					.collect::<Result<Vec<_>>>()?;
				for rows in pages {
					for (invocation, timestamp, insn, flags, call) in rows {
						if calls.get(call as usize).is_none_or(|node| node.invocation_id != invocation) {
							return Err(CortexError::InvalidFormat(format!(
								"Missing or mismatched call for thread {tid} step {step}"
							)));
						}
						if insn != 0 && flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) == 0 {
							summary.instructions += 1;
						}
						if let Some(c) = clock.as_mut() {
							c.observe(step, timestamp, flags);
						}
						if step == 0 && timestamp != 0 {
							summary.first_tick = Some(timestamp);
						}
						summary.last_tick = (timestamp != 0).then_some(timestamp);
						step += 1;
					}
					if let Some(c) = clock.as_mut() {
						c.finish_block();
					}
				}
			}
			if step != thread.count || step.div_ceil(TRACE_PAGE_SIZE as u64) != thread.blocks.len() as u64 {
				return Err(CortexError::InvalidFormat(format!("Invalid step count in thread {tid}")));
			}
			if let Some(clock) = clock {
				let _ = thread.clock.set(clock);
			}
			for (i, node) in calls.iter().enumerate() {
				if node.tid != tid
					|| node.id as usize != i
					|| node.start_step > node.end_step
					|| node.end_step >= step
					|| node.parent_id.is_some_and(|p| p >= node.id) {
					return Err(CortexError::InvalidFormat(format!("Invalid call {tid}/{i}")));
				}
				if node.total_steps > 0 && node.return_step.is_none() && node.ret_val.is_none() && !node.is_external {
					summary.unfinished.push((node.end_step, node.id));
				}
			}
			summary.unfinished.sort_unstable();
			output.insert(tid, summary);
		}
		Ok(output)
	}
}
