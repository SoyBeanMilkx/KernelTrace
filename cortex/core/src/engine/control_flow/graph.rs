use super::{Edge, Observations, Site};
use crate::arm64::branch::conditional_target;
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::error::{CortexError, Result};

pub struct Block {
	pub entry: usize,
	pub exit: usize,
	pub site_count: usize,
	pub in_degree: usize,
	pub out_degree: usize,
}

pub struct Loop {
	pub header: usize,
	pub latch: usize,
	pub edge: usize,
	pub block_count: usize,
}

pub struct Graph {
	pub owner: Vec<usize>,
	pub blocks: Vec<Block>,
	pub loops: Vec<Loop>,
	predecessors: Vec<Vec<usize>>,
}

impl Site {
	pub(super) fn conditional_target(&self) -> Option<u64> {
		conditional_target(self.pc, self.insn)
	}
}

impl Edge {
	pub fn kind(&self, sites: &[Site]) -> &'static str {
		if self.resumed {
			return "resume";
		}
		let from = &sites[self.from];
		let to = sites[self.to].pc;
		let next = from.pc.checked_add(4) == Some(to);
		let name = from.mnemonic.as_str();
		match classify_flow(from.pc, from.insn) {
			FlowKind::CallDirect(_) | FlowKind::CallIndirect(_) | FlowKind::Svc(_) => "call",
			FlowKind::BranchDirect(target) if target == to => "branch",
			FlowKind::BranchIndirect(_) => "branch",
			FlowKind::Return => "return",
			FlowKind::Normal if from.insn >> 26 == 0x25 => "call",
			FlowKind::Normal if from.conditional_target() == Some(to) => "branch",
			FlowKind::Normal if name.starts_with("eret") || name == "drps" => "return",
			FlowKind::Normal if matches!(name, "brk" | "hlt" | "hvc" | "smc" | "udf") => "unknown",
			FlowKind::Normal if next => "fallthrough",
			_ => "unknown",
		}
	}
}

impl Observations {
	pub(super) fn partition(&self) -> (Vec<usize>, Vec<Block>) {
		let mut next = vec![None; self.sites.len()];
		let mut entry = vec![true; self.sites.len()];
		for e in &self.edges {
			let from = &self.sites[e.from];
			if e.hits == from.hits
				&& e.hits == self.sites[e.to].hits
				&& from.conditional_target().is_none()
				&& e.kind(&self.sites) == "fallthrough" {
				next[e.from] = Some(e.to);
				entry[e.to] = false;
			}
		}
		let mut owner = vec![0; self.sites.len()];
		let mut blocks = Vec::new();
		for (start, _) in entry.into_iter().enumerate().filter(|&(_, yes)| yes) {
			let mut exit = start;
			let mut site_count = 0;
			loop {
				owner[exit] = blocks.len();
				site_count += 1;
				let Some(id) = next[exit] else { break };
				exit = id;
			}
			blocks.push(Block { entry: start, exit, site_count, in_degree: 0, out_degree: 0 });
		}
		(owner, blocks)
	}

	pub fn graph(&self, cancelled: impl Fn() -> bool) -> Result<Graph> {
		let (owner, mut blocks) = self.partition();
		let root = blocks.len();
		let mut pred = vec![Vec::new(); root + 1];
		let mut succ = vec![Vec::new(); root + 1];
		let mut incoming = vec![0; root];
		for e in &self.edges {
			if blocks[owner[e.from]].exit != e.from {
				continue;
			}
			let (from, to) = (owner[e.from], owner[e.to]);
			succ[from].push(to);
			pred[to].push(from);
			incoming[to] += e.hits;
			blocks[from].out_degree += 1;
			blocks[to].in_degree += 1;
		}
		for (id, b) in blocks.iter().enumerate() {
			if self.sites[b.entry].hits > incoming[id] {
				succ[root].push(id);
				pred[id].push(root);
			}
		}
		let dom = dominators(root, &succ, &pred, &cancelled)?;
		let mut graph = Graph { owner, blocks, loops: Vec::new(), predecessors: pred };
		let mut seen = vec![0; root];
		for (edge, e) in self.edges.iter().enumerate() {
			if graph.blocks[graph.owner[e.from]].exit != e.from {
				continue;
			}
			let (latch, header) = (graph.owner[e.from], graph.owner[e.to]);
			if dom[header].0 <= dom[latch].0 && dom[latch].0 < dom[header].1 {
				if cancelled() {
					return Err(CortexError::InvalidArg("Loop analysis cancelled".into()));
				}
				let mut item = Loop { header, latch, edge, block_count: 0 };
				item.block_count = graph.walk(&item, &mut seen, edge + 1);
				graph.loops.push(item);
			}
		}
		Ok(graph)
	}
}

impl Graph {
	fn walk(&self, item: &Loop, seen: &mut [usize], generation: usize) -> usize {
		seen[item.header] = generation;
		let mut count = 1;
		let mut stack = vec![item.latch];
		while let Some(id) = stack.pop() {
			if id < seen.len() && seen[id] != generation {
				seen[id] = generation;
				count += 1;
				stack.extend_from_slice(&self.predecessors[id]);
			}
		}
		count
	}

	pub fn members(&self, item: &Loop) -> Vec<usize> {
		let mut seen = vec![0; self.blocks.len()];
		self.walk(item, &mut seen, 1);
		seen.iter().enumerate().filter_map(|(i, &v)| (v != 0).then_some(i)).collect()
	}
}

fn postorder(root: usize, succ: &[Vec<usize>]) -> Vec<usize> {
	let mut seen = vec![false; succ.len()];
	let mut order = Vec::with_capacity(succ.len());
	let mut stack = vec![(root, 0)];
	seen[root] = true;
	while let Some((id, pos)) = stack.last_mut() {
		if let Some(&child) = succ[*id].get(*pos) {
			*pos += 1;
			if !seen[child] {
				seen[child] = true;
				stack.push((child, 0));
			}
		} else {
			order.push(*id);
			stack.pop();
		}
	}
	order.reverse();
	order
}

pub(super) fn immediate_dominators(
	root: usize,
	succ: &[Vec<usize>],
	pred: &[Vec<usize>],
	cancelled: &impl Fn() -> bool,
) -> Result<(Vec<usize>, Vec<usize>)> {
	let order = postorder(root, succ);
	let mut rank = vec![0; succ.len()];
	let mut dom = vec![usize::MAX; succ.len()];
	for (i, &id) in order.iter().enumerate() {
		rank[id] = i;
	}
	dom[root] = root;
	let mut changed = true;
	while changed {
		if cancelled() {
			return Err(CortexError::InvalidArg("Dominator analysis cancelled".into()));
		}
		changed = false;
		for &id in &order[1..] {
			let mut common = usize::MAX;
			for &p in &pred[id] {
				if dom[p] == usize::MAX {
					continue;
				}
				if common == usize::MAX {
					common = p;
				}
				let mut parent = p;
				while common != parent {
					if rank[common] > rank[parent] {
						common = dom[common];
					} else {
						parent = dom[parent];
					}
				}
			}
			if common != dom[id] {
				dom[id] = common;
				changed = true;
			}
		}
	}
	Ok((order, dom))
}

fn dominators(
	root: usize,
	succ: &[Vec<usize>],
	pred: &[Vec<usize>],
	cancelled: &impl Fn() -> bool,
) -> Result<Vec<(usize, usize)>> {
	let (order, dom) = immediate_dominators(root, succ, pred, cancelled)?;
	let mut tree = vec![Vec::new(); succ.len()];
	for &id in &order[1..] {
		tree[dom[id]].push(id);
	}
	let preorder = postorder(root, &tree);
	let mut spans = vec![(0, 0); tree.len()];
	for (i, &id) in preorder.iter().enumerate().rev() {
		spans[id] = (i, spans[id].1.max(i + 1));
		spans[dom[id]].1 = spans[dom[id]].1.max(spans[id].1);
	}
	Ok(spans)
}
