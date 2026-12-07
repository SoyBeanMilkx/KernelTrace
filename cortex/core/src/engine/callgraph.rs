use std::collections::{BTreeMap, HashMap};

use crate::arm64::flow::FlowKind;
use crate::engine::replay::ReplayedStep;
use crate::format::reader::KtrFile;
use crate::format::{KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN};
use crate::model::{CallEdge, CallGraph, CallNode};

#[derive(Debug, Clone)]
pub struct StepCallMeta {
	pub depth: u16,
	pub call_id: u32,
	pub call_target: Option<String>,
	pub call_is_external: bool,
}

#[derive(Debug, Clone)]
struct ActiveFrame {
	node_id: u32,
	return_pc: u64,
	entry_sp: u64,
	maybe_plt_trampoline: bool,
	last_step: u64,
}

struct ThreadCallTracker {
	tid: u32,
	last_inv: Option<u32>,
	nodes: Vec<CallNode>,
	edges: HashMap<(u32, u32, bool), u32>,
	stack: Vec<ActiveFrame>,
	ext_count: u32,
}

impl ThreadCallTracker {
	fn new(tid: u32) -> Self {
		Self {
			tid,
			last_inv: None,
			nodes: Vec::new(),
			edges: HashMap::new(),
			stack: Vec::new(),
			ext_count: 0,
		}
	}

	fn push_root(&mut self, ktr: &KtrFile, step: &ReplayedStep) {
		let resolved = ktr.resolve_va(step.pc);
		let name = resolved.symbol.clone().unwrap_or_else(|| {
			format!("sub_{:x}", ktr.header.offset_of(step.pc))
		});
		let id = self.nodes.len() as u32;
		self.nodes.push(CallNode {
			id,
			parent_id: None,
			tid: self.tid,
			invocation_id: step.invocation_id,
			name,
			module: resolved.module,
			target_va: step.pc,
			target_offset: Some(ktr.header.offset_of(step.pc)),
			is_external: false,
			depth: 0,
			start_step: step.step,
			end_step: step.step,
			self_steps: 0,
			total_steps: 0,
			args: [
				step.pre_regs[0],
				step.pre_regs[1],
				step.pre_regs[2],
				step.pre_regs[3],
			],
			ret_val: None,
		});
		self.stack.clear();
		self.stack.push(ActiveFrame {
			node_id: id,
			return_pc: step.pre_regs[30],
			entry_sp: step.pre_regs[31],
			maybe_plt_trampoline: false,
			last_step: step.step,
		});
	}

	fn add_edge(&mut self, from_id: u32, to_id: u32, is_external: bool) {
		*self.edges.entry((from_id, to_id, is_external)).or_insert(0) += 1;
	}

	fn unwind_to_current(&mut self, step: &ReplayedStep) {
		let cur_sp = step.pre_regs[31];
		while self.stack.len() > 1 {
			let top = self.stack.last().unwrap();
			let hit_return = top.return_pc != 0
				&& step.pc == top.return_pc
				&& cur_sp >= top.entry_sp;
			let unwound = cur_sp > top.entry_sp
				&& (step.flags & (KTRACE_REC_EXT_RETURN | KTRACE_REC_CALL_RETURN)) != 0;
			if !hit_return && !unwound {
				break;
			}
			let frame = self.stack.pop().unwrap();
			let node = &mut self.nodes[frame.node_id as usize];
			node.end_step = frame.last_step;
			if node.ret_val.is_none() {
				node.ret_val = Some(step.pre_regs[0]);
			}
		}
	}

	fn on_step(&mut self, ktr: &KtrFile, step: &ReplayedStep) -> StepCallMeta {
		if self.last_inv != Some(step.invocation_id) || self.stack.is_empty() {
			if let Some(prev_root) = self.stack.first() {
				let last = prev_root.last_step;
				for f in self.stack.drain(..) {
					self.nodes[f.node_id as usize].end_step = last;
				}
			}
			self.last_inv = Some(step.invocation_id);
			self.push_root(ktr, step);
		} else {
			self.unwind_to_current(step);
		}

		let active_id = self.stack.last().unwrap().node_id;
		let active_depth = (self.stack.len() - 1) as u16;
		for frame in &mut self.stack {
			frame.last_step = step.step;
			let n = &mut self.nodes[frame.node_id as usize];
			n.total_steps += 1;
			n.end_step = step.step;
		}
		self.nodes[active_id as usize].self_steps += 1;

		let mut call_target = None;
		let mut call_is_external = false;

		match step.flow {
			FlowKind::CallDirect(target_va) => {
				let (label, ext) = self.handle_call(ktr, step, target_va, active_id, active_depth);
				call_target = Some(label);
				call_is_external = ext;
			}
			FlowKind::CallIndirect(rn) => {
				let target_va = if rn == 31 { 0 } else { step.pre_regs[rn as usize] };
				if target_va != 0 {
					let (label, ext) =
						self.handle_call(ktr, step, target_va, active_id, active_depth);
					call_target = Some(label);
					call_is_external = ext;
				}
			}
			FlowKind::BranchIndirect(rn) => {
				let target_va = if rn == 31 { 0 } else { step.pre_regs[rn as usize] };
				if target_va != 0 && !ktr.header.contains_va(target_va) {
					let resolved = ktr.resolve_va(target_va);
					let label = resolved.display_name();
					call_target = Some(label.clone());
					call_is_external = true;

					let (top_nid, top_ret_pc, maybe_plt) = {
						let top = self.stack.last().unwrap();
						(top.node_id, top.return_pc, top.maybe_plt_trampoline)
					};
					if maybe_plt && self.nodes[top_nid as usize].self_steps <= 6 {
						let parent_id = {
							let node = &mut self.nodes[top_nid as usize];
							node.name = label;
							node.module = resolved.module;
							node.target_va = target_va;
							node.target_offset = Some(resolved.module_offset);
							node.is_external = true;
							if step.next_pc == Some(top_ret_pc)
								|| (step.next_flags & KTRACE_REC_EXT_RETURN) != 0
							{
								node.ret_val = step.post_regs.map(|r| r[0]);
							}
							node.parent_id
						};
						self.ext_count += 1;
						if let Some(pid) = parent_id {
							self.edges.remove(&(pid, top_nid, false));
							self.add_edge(pid, top_nid, true);
						}
						self.stack.last_mut().unwrap().maybe_plt_trampoline = false;
					} else {
						self.record_external_leaf(ktr, step, target_va, active_id, active_depth);
					}
				}
			}
			FlowKind::BranchDirect(target_va) => {
				if !ktr.header.contains_va(target_va) {
					let resolved = ktr.resolve_va(target_va);
					call_target = Some(resolved.display_name());
					call_is_external = true;
					self.record_external_leaf(ktr, step, target_va, active_id, active_depth);
				}
			}
			FlowKind::Return => {
				if (step.flags & KTRACE_REC_FUNC_RETURN) != 0 {
					let node = &mut self.nodes[active_id as usize];
					node.ret_val = Some(step.pre_regs[0]);
				}
			}
			FlowKind::Svc(_) | FlowKind::Normal => {}
		}

		if (step.flags & KTRACE_REC_FUNC_RETURN) != 0 && self.stack.len() == 1 {
			self.nodes[active_id as usize].ret_val = Some(step.pre_regs[0]);
		}

		StepCallMeta {
			depth: active_depth,
			call_id: active_id,
			call_target,
			call_is_external,
		}
	}

	fn handle_call(
		&mut self,
		ktr: &KtrFile,
		step: &ReplayedStep,
		target_va: u64,
		parent_id: u32,
		parent_depth: u16,
	) -> (String, bool) {
		let resolved = ktr.resolve_va(target_va);
		let next_is_return_site = step.next_pc == Some(step.pc.wrapping_add(4));
		let skipped_ext = (step.next_flags & KTRACE_REC_EXT_RETURN) != 0;
		let skipped_call = (step.next_flags & KTRACE_REC_CALL_RETURN) != 0;

		if resolved.is_external || (next_is_return_site && skipped_ext) {
			let label = self.record_external_leaf(ktr, step, target_va, parent_id, parent_depth);
			return (label, true);
		}

		let rel_off = ktr.header.offset_of(target_va);
		let name = resolved
			.symbol
			.clone()
			.unwrap_or_else(|| format!("sub_{rel_off:x}"));

		let id = self.nodes.len() as u32;
		self.nodes.push(CallNode {
			id,
			parent_id: Some(parent_id),
			tid: self.tid,
			invocation_id: step.invocation_id,
			name: name.clone(),
			module: resolved.module,
			target_va,
			target_offset: Some(rel_off),
			is_external: false,
			depth: parent_depth + 1,
			start_step: step.step,
			end_step: step.step,
			self_steps: if skipped_call { 1 } else { 0 },
			total_steps: if skipped_call { 1 } else { 0 },
			args: [
				step.pre_regs[0],
				step.pre_regs[1],
				step.pre_regs[2],
				step.pre_regs[3],
			],
			ret_val: if skipped_call {
				step.post_regs.map(|r| r[0])
			} else {
				None
			},
		});
		self.add_edge(parent_id, id, false);

		if !skipped_call {
			self.stack.push(ActiveFrame {
				node_id: id,
				return_pc: step.pc.wrapping_add(4),
				entry_sp: step.pre_regs[31],
				maybe_plt_trampoline: true,
				last_step: step.step,
			});
		}

		(name, false)
	}

	fn record_external_leaf(
		&mut self,
		ktr: &KtrFile,
		step: &ReplayedStep,
		target_va: u64,
		parent_id: u32,
		parent_depth: u16,
	) -> String {
		let resolved = ktr.resolve_va(target_va);
		let label = resolved.display_name();
		let id = self.nodes.len() as u32;
		self.nodes.push(CallNode {
			id,
			parent_id: Some(parent_id),
			tid: self.tid,
			invocation_id: step.invocation_id,
			name: label.clone(),
			module: resolved.module,
			target_va,
			target_offset: Some(resolved.module_offset),
			is_external: true,
			depth: parent_depth + 1,
			start_step: step.step,
			end_step: step.step,
			self_steps: 1,
			total_steps: 1,
			args: [
				step.pre_regs[0],
				step.pre_regs[1],
				step.pre_regs[2],
				step.pre_regs[3],
			],
			ret_val: step.post_regs.map(|r| r[0]),
		});
		self.add_edge(parent_id, id, true);
		self.ext_count += 1;
		label
	}

	fn into_graph(self) -> (CallGraph, u32) {
		let mut edges: Vec<CallEdge> = self
			.edges
			.into_iter()
			.map(|((from_id, to_id, is_external), count)| CallEdge {
				from_id,
				to_id,
				count,
				is_external,
			})
			.collect();
		edges.sort_by_key(|e| (e.from_id, e.to_id));
		(
			CallGraph {
				nodes: self.nodes,
				edges,
			},
			self.ext_count,
		)
	}
}

#[derive(Default)]
pub struct CallGraphBuilder {
	threads: BTreeMap<u32, ThreadCallTracker>,
}

impl CallGraphBuilder {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn on_step(&mut self, ktr: &KtrFile, step: &ReplayedStep) -> StepCallMeta {
		let tracker = self
			.threads
			.entry(step.tid)
			.or_insert_with(|| ThreadCallTracker::new(step.tid));
		tracker.on_step(ktr, step)
	}

	pub fn finish(self) -> BTreeMap<u32, (CallGraph, u32)> {
		self.threads
			.into_iter()
			.map(|(tid, tracker)| (tid, tracker.into_graph()))
			.collect()
	}
}
