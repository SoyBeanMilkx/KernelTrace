mod flame;
mod instructions;
mod instances;

use super::index::TraceIndex;
use crate::error::{CortexError, Result};
use crate::model::CallNode;
pub use flame::Frame;
pub use instructions::{InstructionKey, InstructionStats};
pub use instances::{Edge, Instance};
pub use instances::Comparison;
pub(super) use instances::InstanceCache;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
pub struct Scope {
	pub tid: Option<u32>,
	pub range: Option<[u64; 2]>,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Group {
	Function,
	Module,
	Thread,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Location {
	pub tid: u32,
	pub id: u32,
}

impl From<&CallNode> for Location {
	fn from(n: &CallNode) -> Self {
		Self {
			tid: n.tid,
			id: n.id,
		}
	}
}

#[derive(Serialize)]
pub struct Summary {
	pub rows: Vec<Metric>,
	pub steps: u64,
}

#[derive(Serialize)]
pub struct Metric {
	pub first: Location,
	pub name: String,
	pub module: String,
	pub address: String,
	#[serde(skip)]
	pub target_va: u64,
	pub calls: usize,
	pub total: u64,
	pub own: u64,
	pub min: u64,
	pub median: f64,
	pub p95: u64,
	pub max: u64,
}

#[derive(Default)]
struct Coverage {
	count: usize,
	total: u64,
	last: Option<(u32, u64)>,
}

impl Coverage {
	fn add(&mut self, n: &CallNode, total: u64) {
		self.count += 1;
		if self
			.last
			.is_none_or(|(tid, end)| tid != n.tid || n.start_step > end)
		{
			self.total += total;
			self.last = Some((n.tid, n.end_step));
		}
	}
}

#[derive(Default)]
struct Counter {
	values: Vec<u64>,
	coverage: Coverage,
}

impl Counter {
	fn add(&mut self, n: &CallNode, own: u64, total: u64) {
		self.values.push(own);
		self.coverage.add(n, total);
	}

	fn finish(mut self, n: &CallNode, group: Group, name: &str) -> Metric {
		let vals = &mut self.values;
		vals.sort_unstable();
		let calls = vals.len();
		let name = match group {
			Group::Function => name.to_owned(),
			Group::Thread => format!("T{}", n.tid),
			Group::Module if n.module.is_empty() => "Unmapped".into(),
			Group::Module => n.module.clone(),
		};
		Metric {
			first: n.into(),
			name,
			module: n.module.clone(),
			address: format!("{:#x}", n.target_va),
			target_va: n.target_va,
			calls,
			total: self.coverage.total,
			own: vals.iter().sum(),
			min: vals[0],
			max: vals[calls - 1],
			p95: vals[(calls * 95).div_ceil(100) - 1],
			median: (vals[(calls - 1) / 2] as f64 + vals[calls / 2] as f64) / 2.0,
		}
	}
}

impl TraceIndex {
	fn visit_calls<'a>(
		&'a self,
		scope: Scope,
		mut visit: impl FnMut(&'a [CallNode], &'a CallNode, u64, u64),
	) -> Result<()> {
		let data = self.workspace()?;
		if scope
			.tid
			.is_some_and(|tid| !data.threads.contains_key(&tid))
			|| (scope.range.is_some() && scope.tid.is_none())
		{
			return Err(CortexError::InvalidArg(
				"Choose one thread for a step range".into(),
			));
		}
		for (&tid, thread) in &data.threads {
			if scope.tid.is_some_and(|id| id != tid) {
				continue;
			}
			let [start, end] = scope.range.unwrap_or([0, thread.count]);
			if start > end || end > thread.count {
				return Err(CortexError::InvalidArg("Invalid profile range".into()));
			}
			if start == end {
				continue;
			}
			let nodes = data.calls.nodes(tid);
			let limit = nodes.partition_point(|n| n.start_step < end);
			let clipped = |n: &CallNode| {
				(n.end_step + 1)
					.min(end)
					.saturating_sub(n.body_start().max(start))
			};
			let mut partial = FxHashMap::<u32, u64>::default();
			if scope.range.is_some() {
				for n in &nodes[..limit] {
					if n.end_step < start {
						continue;
					}
					if n.body_start() < start || n.end_step >= end {
						partial.insert(n.id, clipped(n));
					}
					if let Some(parent) = n.parent_id.and_then(|p| partial.get_mut(&p)) {
						*parent = parent.saturating_sub(clipped(n));
					}
				}
			}
			for n in &nodes[..limit] {
				if n.id % 4096 == 0 && self.cancelled.load(Ordering::Relaxed) {
					return Err(CortexError::InvalidArg("Profile cancelled".into()));
				}
				if n.end_step < start {
					continue;
				}
				let own = partial.get(&n.id).copied().unwrap_or(n.self_steps);
				visit(nodes, n, own, clipped(n));
			}
		}
		Ok(())
	}

	pub fn profile(&self, scope: Scope, group: Group) -> Result<Summary> {
		let mut counters = FxHashMap::default();
		let mut steps = 0;
		self.visit_calls(scope, |_, n, own, total| {
			let key = match group {
				Group::Function => (n.target_va, ""),
				Group::Module => (0, n.module.as_str()),
				Group::Thread => (u64::from(n.tid), ""),
			};
			steps += own;
			counters
				.entry(key)
				.or_insert_with(|| (n, Counter::default()))
				.1
				.add(n, own, total);
		})?;
		let names = self.names.read().unwrap();
		let mut rows: Vec<_> = counters
			.into_values()
			.map(|(n, c)| c.finish(n, group, names.name(n)))
			.collect();
		rows.sort_unstable_by_key(|r| (std::cmp::Reverse(r.own), r.first.tid, r.first.id));
		Ok(Summary { rows, steps })
	}
}
