use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::format::{
	DISCONTINUITY, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN,
	KTRACE_REC_FUNC_RETURN, KTRACE_REC_LOOP_BREAK,
};
use crate::model::CallNode;
use rustc_hash::FxHashMap;
use serde::{Serialize, Serializer};
use std::sync::atomic::Ordering;

mod dependencies;
mod graph;
pub use dependencies::{Arm, Control, FlowAnalysis};
pub use graph::{Block, Graph, Loop};

fn hex<S: Serializer>(pc: &u64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
	serializer.serialize_str(&format!("{pc:#x}"))
}

#[derive(Serialize)]
pub struct Site {
	#[serde(serialize_with = "hex")]
	pub pc: u64,
	pub insn: u32,
	pub mnemonic: String,
	#[serde(skip)]
	pub operands: String,
	pub first: u64,
	pub last: u64,
	pub hits: u64,
}

pub struct Edge {
	pub from: usize,
	pub to: usize,
	pub resumed: bool,
	pub hits: u64,
	pub ticks: u64,
	pub timed: u64,
	pub first_from: u64,
	pub first_to: u64,
	pub last_to: u64,
}

impl Serialize for Edge {
	fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
		(self.from, self.to, self.resumed, self.hits, self.ticks, self.timed, self.first_from)
			.serialize(serializer)
	}
}

#[derive(Default, Serialize)]
pub struct Observations {
	pub sites: Vec<Site>,
	pub edges: Vec<Edge>,
	#[serde(skip)]
	pub excluded_boundaries: u64,
	#[serde(skip)]
	pub scanned_steps: u64,
	#[serde(skip)]
	pub first_omitted: Option<u64>,
}

fn next_self_step(call: &CallNode, children: &mut &[CallNode], step: u64) -> Result<u64> {
	let Some((child, rest)) = children.split_first()
		.filter(|(n, _)| n.start_step == step && n.parent_id == Some(call.id)) else {
		return Ok(step + 1);
	};
	if !(step..=call.end_step).contains(&child.end_step) {
		return Err(CortexError::InvalidFormat("Invalid child call range".into()));
	}
	*children = if rest.first().is_some_and(|n| n.start_step <= child.end_step) {
		&rest[rest.partition_point(|n| n.start_step <= child.end_step)..]
	} else {
		rest
	};
	Ok(child.end_step + 1)
}

impl TraceIndex {
	pub fn control_flow(
		&self,
		tid: u32,
		call_id: u32,
		include_children: bool,
		cancelled: impl Fn() -> bool,
	) -> Result<Observations> {
		self.control_flow_prefix(tid, call_id, include_children, None, cancelled)
	}

	pub fn control_flow_prefix(
		&self,
		tid: u32,
		call_id: u32,
		include_children: bool,
		limit: Option<u64>,
		cancelled: impl Fn() -> bool,
	) -> Result<Observations> {
		let data = self.workspace()?;
		let nodes = data.calls.nodes(tid);
		let call = nodes.get(call_id as usize)
			.ok_or_else(|| CortexError::InvalidArg("Unknown function invocation".into()))?;
		let thread = data.threads.get(&tid)
			.filter(|t| call.start_step <= call.end_step && call.end_step < t.count)
			.ok_or_else(|| CortexError::InvalidFormat("invalid function invocation range".into()))?;
		let mut sites = Vec::<Site>::new();
		let mut addresses = FxHashMap::default();
		let mut counts = FxHashMap::default();
		let mut previous = None;
		let mut excluded_boundaries = 0;
		let total = if include_children { call.total_steps } else { call.self_steps };
		let budget = limit.unwrap_or(total).min(total);
		let mut scanned_steps = 0;
		let mut next = call.body_start();
		let mut children = &nodes[call_id as usize + 1..];
		let mut segments = &thread.segments[thread.segments.partition_point(|&s| s < next)..];
		let page_size = TRACE_PAGE_SIZE as u64;
		while scanned_steps < budget && next <= call.end_step {
			if self.cancelled.load(Ordering::Relaxed) || cancelled() {
				return Err(CortexError::InvalidArg(
					"Control flow analysis cancelled".into(),
				));
			}
			let page = next / page_size;
			let base = page * page_size;
			let rows = thread.blocks[page as usize].read(&data.backing, &data.assembly)?;
			let end = (base + rows.len() as u64).min(call.end_step + 1);
			while next < end && scanned_steps < budget {
				let step = next;
				let row = &rows[(step - base) as usize];
				scanned_steps += 1;
				next = if include_children {
					step + 1
				} else if row.call == call_id {
					next_self_step(call, &mut children, step)?
				} else {
					return Err(CortexError::InvalidFormat("Invalid call ownership".into()));
				};
				if segments.first().is_some_and(|&s| s <= step) {
					segments = &segments[segments.partition_point(|&s| s <= step)..];
					previous = None;
				}
				if row.flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) != 0 {
					excluded_boundaries += 1;
					previous = None;
					continue;
				}
				let id = *addresses.entry((row.pc, row.insn)).or_insert_with(|| {
					let op = &data.assembly[&row.insn];
					sites.push(Site {
						pc: row.pc,
						insn: row.insn,
						mnemonic: op.mnemonic.clone(),
						operands: op.operands.clone(),
						first: step,
						last: step,
						hits: 0,
					});
					sites.len() - 1
				});
				sites[id].hits += 1;
				sites[id].last = step;
				let gap = row.flags & DISCONTINUITY != 0;
				if let Some((from, last, time)) = previous
					&& !gap {
					let resumed = step != last + 1
						|| row.flags & (KTRACE_REC_CALL_RETURN | KTRACE_REC_EXT_RETURN) != 0;
					let edge = counts
						.entry((from, id, resumed))
						.or_insert(Edge {
							from, to: id, resumed, hits: 0, ticks: 0, timed: 0,
							first_from: last, first_to: step, last_to: step,
						});
					edge.hits += 1;
					edge.last_to = step;
					if !resumed && time != 0 && let Some(delta) = row.timestamp.checked_sub(time) {
						edge.ticks = edge.ticks.checked_add(delta)
							.ok_or_else(|| CortexError::InvalidFormat("Edge tick count overflow".into()))?;
						edge.timed += 1;
					}
				}
				previous = Some((id, step, row.timestamp));
			}
		}
		let first_omitted = (next <= call.end_step).then_some(next);
		if scanned_steps != budget || first_omitted.is_some() != (scanned_steps < total) {
			return Err(CortexError::InvalidFormat("Inconsistent call step count".into()));
		}
		let mut edges: Vec<_> = counts.into_values().collect();
		edges.sort_unstable_by_key(|e| e.first_from);
		Ok(Observations { sites, edges, excluded_boundaries, scanned_steps, first_omitted })
	}
}
