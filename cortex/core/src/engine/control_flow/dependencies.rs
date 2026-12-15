use super::{Block, Edge, Graph, Observations, Site, graph::immediate_dominators};
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::error::{CortexError, Result};
use serde::Serialize;

#[derive(Serialize)]
pub struct Arm {
	pub edge: usize,
	pub count: usize,
	#[serde(skip)]
	pub kind: &'static str,
	#[serde(skip)]
	target: usize,
}

#[derive(Serialize)]
pub struct Control {
	pub postdom: Vec<isize>,
	pub arms: Vec<Arm>,
}

#[derive(Serialize)]
pub struct FlowAnalysis {
	#[serde(flatten)]
	pub observations: Observations,
	pub control: Control,
}

impl Edge {
	fn transition(&self, sites: &[Site]) -> Option<&'static str> {
		let from = &sites[self.from];
		let to = sites[self.to].pc;
		let sequential = from.pc.checked_add(4) == Some(to);
		let flow = classify_flow(from.pc, from.insn);
		if matches!(flow, FlowKind::CallDirect(_) | FlowKind::CallIndirect(_) | FlowKind::Svc(_))
			|| from.insn >> 26 == 0x25 {
			return sequential.then_some("resume");
		}
		if self.resumed {
			return None;
		}
		if let Some(target) = from.conditional_target() {
			return if target == to {
				Some(if sequential { "branch" } else { "taken" })
			} else {
				sequential.then_some("fall-through")
			};
		}
		match flow {
			FlowKind::BranchIndirect(_) => Some("indirect"),
			FlowKind::BranchDirect(target) if target == to => Some("jump"),
			_ if self.kind(sites) == "fallthrough" => Some("next"),
			_ => None,
		}
	}
}

impl Observations {
	pub fn analyze(self, cancelled: impl Fn() -> bool) -> Result<FlowAnalysis> {
		let (owner, blocks) = self.partition();
		let control = self.control(&owner, &blocks, cancelled)?;
		Ok(FlowAnalysis { observations: self, control })
	}

	pub fn dependencies(&self, graph: &Graph, cancelled: impl Fn() -> bool) -> Result<Control> {
		self.control(&graph.owner, &graph.blocks, cancelled)
	}

	fn control(&self, owner: &[usize], blocks: &[Block], cancelled: impl Fn() -> bool) -> Result<Control> {
		let exit = blocks.len();
		let mut next = vec![Vec::new(); exit + 1];
		let mut prev = vec![Vec::new(); exit + 1];
		let mut observed = vec![0u64; exit];
		let mut outcomes = vec![0u8; exit];
		let mut targets = vec![None; exit];
		let mut arms = Vec::new();
		for (id, edge) in self.edges.iter().enumerate() {
			if id.is_multiple_of(4096) && cancelled() {
				return Err(CortexError::InvalidArg("Control dependency analysis cancelled".into()));
			}
			let (from, to) = (owner[edge.from], owner[edge.to]);
			if blocks[from].exit != edge.from {
				continue;
			}
			let Some(kind) = edge.transition(&self.sites) else { continue };
			next[from].push(to);
			prev[to].push(from);
			observed[from] += edge.hits;
			match kind {
				"taken" => outcomes[from] |= 1,
				"fall-through" => outcomes[from] |= 2,
				"indirect" => {
					let pc = self.sites[blocks[to].entry].pc;
					if *targets[from].get_or_insert(pc) != pc {
						outcomes[from] = 3;
					}
				}
				_ => continue,
			}
			arms.push(Arm { edge: id, target: to, kind, count: 0 });
		}
		for (id, block) in blocks.iter().enumerate() {
			if next[id].is_empty() || observed[id] < self.sites[block.entry].hits {
				next[id].push(exit);
				prev[exit].push(id);
			}
		}
		let (order, dom) = immediate_dominators(exit, &prev, &next, &cancelled)?;
		let mut open: Vec<_> = dom.iter().map(|&p| p == usize::MAX).collect();
		let mut pending: Vec<_> = (0..exit).filter(|&i| open[i]).collect();
		while let Some(id) = pending.pop() {
			for &p in &prev[id] {
				if !open[p] {
					open[p] = true;
					pending.push(p);
				}
			}
		}
		let mut depth = vec![0; exit + 1];
		for &id in &order[1..] {
			depth[id] = depth[dom[id]] + 1;
		}
		arms.retain_mut(|arm| {
			let from = owner[self.edges[arm.edge].from];
			if outcomes[from] != 3 || open[from] {
				return false;
			}
			arm.count = depth[arm.target] - depth[dom[from]];
			arm.count > 0
		});
		Ok(Control { postdom: dom.into_iter().map(|id| id as isize).collect(), arms })
	}
}

impl Control {
	pub fn members(&self, arm: &Arm) -> Vec<usize> {
		std::iter::successors(Some(arm.target), |&id| (*self.postdom.get(id)?).try_into().ok())
			.take(arm.count)
			.collect()
	}
}
