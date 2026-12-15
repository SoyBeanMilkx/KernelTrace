use super::archive_symbols::ArchiveSymbols;
use rustc_hash::{FxHashMap, FxHashSet};
use super::folded_calls::{CallLocation, FoldedCallPosition, FoldedCalls};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::arm64::flow::FlowKind;
use crate::engine::replay::ReplayedStep;
use crate::format::KTRACE_REG_COUNT;
use crate::format::reader::KtrFile;
use crate::format::{KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN};
use crate::model::{CallArgs, CallEdge, CallGraph, CallNode};

pub(super) struct CallStep<'a> {
	pub step: u64,
	pub pc: u64,
	pub flags: u16,
	pub invocation_id: u32,
	pub flow: FlowKind,
	pub pre_regs: &'a [u64; KTRACE_REG_COUNT],
	pub return_value: Option<u64>,
	pub next_pc: Option<u64>,
	pub next_flags: u16,
}

#[derive(Debug, Clone)]
pub struct StepCallMeta {
	pub depth: u16,
	pub call_id: u32,
	pub call_target: Option<String>,
	pub call_is_external: bool,
}

pub(super) fn external_resume(pc: u64, flow: FlowKind, lr: u64, next: u64, flags: u16) -> bool {
	let tail = matches!(flow, FlowKind::BranchIndirect(_) | FlowKind::BranchDirect(_));
	flags & crate::format::DISCONTINUITY == 0
		&& (flags & KTRACE_REC_EXT_RETURN != 0 || next == pc.wrapping_add(4) || (tail && lr != 0 && next == lr))
}

pub fn target_at(nodes: &[CallNode], step: u64, active: u32) -> Option<&CallNode> {
	let end = nodes.partition_point(|n| n.start_step <= step);
	nodes[..end].last()
		.filter(|n| n.start_step == step && n.parent_id == Some(active))
		.or_else(|| nodes.get(active as usize)
			.filter(|n| n.is_external && (n.start_step..=n.end_step).contains(&step)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ActiveFrame {
	node_id: u32,
	return_pc: u64,
	entry_sp: u64,
	maybe_plt_trampoline: bool,
}

#[derive(Serialize, Deserialize)]
struct ThreadCallTracker {
	tid: u32,
	last_inv: Option<u32>,
	nodes: Vec<CallNode>,
	last_child: Vec<u32>,
	#[serde(skip)]
	folded: OnceLock<FoldedCalls>,
	stack: Vec<ActiveFrame>,
	ext_count: u32,
	last_step: u64,
}

impl ThreadCallTracker {
	fn new(tid: u32) -> Self {
		Self {
			tid,
			last_inv: None,
			nodes: Vec::new(),
			last_child: Vec::new(),
			folded: OnceLock::new(),
			stack: Vec::new(),
			ext_count: 0,
			last_step: 0,
		}
	}

	fn push_root(&mut self, ktr: &KtrFile, step: &CallStep<'_>) {
		let resolved = ktr.resolve_va(step.pc);
		let name = resolved
			.symbol
			.clone()
			.unwrap_or_else(|| format!("sub_{:x}", ktr.header.offset_of(step.pc)));
		let id = self.nodes.len() as u32;
		self.last_child.push(id);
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
			return_step: None,
			self_steps: 0,
			total_steps: 0,
			args: CallArgs::Registers(*step.pre_regs.first_chunk().unwrap()),
			ret_val: None,
		});
		self.stack.clear();
		self.stack.push(ActiveFrame {
			node_id: id,
			return_pc: step.pre_regs[30],
			entry_sp: step.pre_regs[31],
			maybe_plt_trampoline: false,
		});
	}

	fn frame_steps(node: &CallNode, last_step: u64) -> u64 {
		last_step - node.start_step + u64::from(node.parent_id.is_none())
	}

	fn set_frame_end(node: &mut CallNode, last_step: u64) {
		node.end_step = last_step;
		node.total_steps = Self::frame_steps(node, last_step);
	}

	fn close_frames(&mut self) {
		for frame in self.stack.drain(..) {
			Self::set_frame_end(&mut self.nodes[frame.node_id as usize], self.last_step);
		}
	}

	fn unwind_to_current(&mut self, step: &CallStep<'_>) {
		let cur_sp = step.pre_regs[31];
		while self.stack.len() > 1 {
			let top = self.stack.last().unwrap();
			let hit_return =
				top.return_pc != 0 && step.pc == top.return_pc && cur_sp >= top.entry_sp;
			let unwound = cur_sp > top.entry_sp
				&& (step.flags & (KTRACE_REC_EXT_RETURN | KTRACE_REC_CALL_RETURN)) != 0;
			if !hit_return && !unwound {
				break;
			}
			let frame = self.stack.pop().unwrap();
			let node = &mut self.nodes[frame.node_id as usize];
			Self::set_frame_end(node, self.last_step);
			if node.ret_val.is_none() {
				node.ret_val = Some(step.pre_regs[0]);
			}
		}
	}

	fn on_step(&mut self, ktr: &KtrFile, step: &CallStep<'_>) -> StepCallMeta {
		if self.last_inv != Some(step.invocation_id) || self.stack.is_empty() || step.flags & crate::format::REC_GAP != 0 {
			self.close_frames();
			self.last_inv = Some(step.invocation_id);
			self.push_root(ktr, step);
		} else {
			self.unwind_to_current(step);
		}

		let active_id = self.stack.last().unwrap().node_id;
		let active_depth = (self.stack.len() - 1) as u16;
		self.last_step = step.step;
		let node = &mut self.nodes[active_id as usize];
		node.self_steps += 1;
		if matches!(step.flow, FlowKind::Return) || step.flags & KTRACE_REC_FUNC_RETURN != 0 {
			node.return_step = Some(step.step);
		}

		let mut call_target = None;
		let mut call_is_external = false;

		match step.flow {
			FlowKind::CallDirect(target_va) => {
				let (label, ext) = self.handle_call(ktr, step, target_va, active_id, active_depth);
				call_target = Some(label);
				call_is_external = ext;
			}
			FlowKind::CallIndirect(rn) => {
				let target_va = if rn == 31 {
					0
				} else {
					step.pre_regs[rn as usize]
				};
				if target_va != 0 {
					let (label, ext) =
						self.handle_call(ktr, step, target_va, active_id, active_depth);
					call_target = Some(label);
					call_is_external = ext;
				}
			}
			FlowKind::BranchIndirect(rn) => {
				let target_va = if rn == 31 {
					0
				} else {
					step.pre_regs[rn as usize]
				};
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
						{
							let node = &mut self.nodes[top_nid as usize];
							node.name = label;
							node.module = resolved.module;
							node.target_va = target_va;
							node.target_offset = Some(resolved.module_offset);
							node.is_external = true;
							if step.next_pc == Some(top_ret_pc)
								|| (step.next_flags & KTRACE_REC_EXT_RETURN) != 0
							{
								node.ret_val = step.return_value;
							}
						}
						self.ext_count += 1;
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
		step: &CallStep<'_>,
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
		self.last_child[parent_id as usize] = id;
		self.last_child.push(id);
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
			return_step: None,
			self_steps: 0,
			total_steps: 0,
			args: CallArgs::Registers(*step.pre_regs.first_chunk().unwrap()),
			ret_val: if skipped_call {
				step.return_value
			} else {
				None
			},
		});

		if !skipped_call {
			self.stack.push(ActiveFrame {
				node_id: id,
				return_pc: step.pc.wrapping_add(4),
				entry_sp: step.pre_regs[31],
				maybe_plt_trampoline: true,
			});
		}

		(name, false)
	}

	fn record_external_leaf(
		&mut self,
		ktr: &KtrFile,
		step: &CallStep<'_>,
		target_va: u64,
		parent_id: u32,
		parent_depth: u16,
	) -> String {
		let resolved = ktr.resolve_va(target_va);
		let label = resolved.display_name();
		let id = self.nodes.len() as u32;
		self.last_child[parent_id as usize] = id;
		self.last_child.push(id);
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
			return_step: None,
			self_steps: 0,
			total_steps: 0,
			args: CallArgs::Registers(*step.pre_regs.first_chunk().unwrap()),
			ret_val: step.return_value.filter(|_| step.next_pc.is_some_and(|next| {
				external_resume(step.pc, step.flow, step.pre_regs[30], next, step.next_flags)
			})),
		});
		self.ext_count += 1;
		label
	}

	fn into_graph(mut self) -> (CallGraph, u32) {
		self.close_frames();
		let mut edges: Vec<CallEdge> = self
			.nodes
			.iter()
			.filter_map(|node| {
				Some(CallEdge {
					from_id: node.parent_id?,
					to_id: node.id,
					count: 1,
					is_external: node.is_external,
				})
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

#[derive(Default, Serialize, Deserialize)]
pub struct CallGraphBuilder {
	#[serde(skip)]
	jni_sites: FxHashMap<(u32, u64), (u32, Box<str>)>,
	#[serde(skip)]
	pub(super) restored: FxHashMap<String, String>,
	threads: BTreeMap<u32, ThreadCallTracker>,
}

impl CallGraphBuilder {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn on_step(&mut self, ktr: &KtrFile, step: &ReplayedStep) -> StepCallMeta {
		self.track(
			ktr,
			step.tid,
			&CallStep {
				step: step.step,
				pc: step.pc,
				flags: step.flags,
				invocation_id: step.invocation_id,
				flow: step.flow,
				pre_regs: &step.pre_regs,
				return_value: step.post_regs.as_ref().map(|r| r[0]),
				next_pc: step.next_pc,
				next_flags: step.next_flags,
			},
		)
	}

	pub(super) fn track(&mut self, ktr: &KtrFile, tid: u32, step: &CallStep<'_>) -> StepCallMeta {
		self.threads
			.entry(tid)
			.or_insert_with(|| ThreadCallTracker::new(tid))
			.on_step(ktr, step)
	}

	pub fn finish(self) -> BTreeMap<u32, (CallGraph, u32)> {
		self.threads
			.into_iter()
			.map(|(tid, tracker)| (tid, tracker.into_graph()))
			.collect()
	}

	pub(crate) fn node(&self, tid: u32, id: u32) -> Option<CallNode> {
		self.nodes(tid).get(id as usize).cloned()
	}

	pub(super) fn restore_symbols(&mut self, symbols: &ArchiveSymbols) {
		let mut visited = FxHashSet::default();
		for node in self.threads.values_mut().flat_map(|t| &mut t.nodes) {
			let name = node.module.rsplit('/').next().unwrap_or(&node.module);
			let mut table = symbols.supplements.get(name);
			if table.is_none() && node.name.contains("!_Z") {
				table = symbols.embedded.as_ref().and_then(|s| s.get(name));
			}
			let (Some(table), Some(offset)) = (table, node.target_offset) else { continue };
			if visited.insert(node.target_va) {
				let Some(hit) = table.lookup(offset) else { continue };
				let suffix = if node.is_external && hit.in_sym_offset != 0 { format!("+0x{:x}", hit.in_sym_offset) } else { String::new() };
				let prefix = if node.is_external { format!("{}!", node.module) } else { String::new() };
				let label = format!("{prefix}{}{suffix}", hit.name);
				if hit.name != hit.raw_name {
					self.restored.insert(format!("{prefix}{}{suffix}", hit.raw_name), label.clone());
				}
				let fallback = if node.is_external { format!("{prefix}+0x{offset:x}") } else { format!("sub_{offset:x}") };
				self.restored.insert(fallback, label);
			}
			if let Some(label) = self.restored.get(&node.name) {
				node.name.clone_from(label);
			}
		}
	}

	pub(super) fn label_jni(&mut self, tid: u32, id: u32, step: u64, label: String) {
		let node = &mut self.threads.get_mut(&tid).unwrap().nodes[id as usize];
		if !node.name.contains("!art::") {
			node.name.clone_from(&label);
		}
		self.jni_sites.insert((tid, step), (id, label.into_boxed_str()));
	}

	pub(super) fn jni_label(&self, tid: u32, step: u64) -> Option<&str> {
		Some(&self.jni_sites.get(&(tid, step))?.1)
	}

	pub(super) fn jni_display(&self, tid: u32, step: u64) -> Option<&str> {
		self.name(tid, self.jni_sites.get(&(tid, step))?.0)
	}

	pub(super) fn jni_calls_before(&self, tid: u32, step: u64) -> impl Iterator<Item = (u64, &CallNode, &str)> {
		let nodes = self.nodes(tid);
		self.jni_sites.iter()
			.filter(move |&(&(thread, site), _)| thread == tid && site < step)
			.map(move |(&(_, site), (id, label))| (site, &nodes[*id as usize], label.as_ref()))
	}

	pub(super) fn nodes(&self, tid: u32) -> &[CallNode] {
		self.threads.get(&tid).map_or(&[], |thread| thread.nodes.as_slice())
	}

	pub(super) fn close_frames(&mut self) {
		for tracker in self.threads.values_mut() {
			tracker.close_frames();
		}
	}

	pub(super) fn valid(&self) -> bool {
		self.threads.iter().all(|(&tid, t)| {
			t.tid == tid
				&& t.nodes.len() == t.last_child.len()
				&& t.nodes.iter().enumerate().all(|(i, n)| {
					n.id as usize == i
						&& n.start_step <= t.last_step
						&& t.last_step != u64::MAX
						&& n.tid == tid && n.parent_id.is_none_or(|p| (p as usize) < i)
						&& (t.last_child[i] as usize) < t.nodes.len()
				})
		})
	}

	pub(super) fn folded(&self, tid: u32) -> Option<&FoldedCalls> {
		let thread = self.threads.get(&tid)?;
		Some(
			thread
				.folded
				.get_or_init(|| FoldedCalls::new(&thread.nodes)),
		)
	}

	pub(super) fn folded_position(&self, tid: u32, id: Option<u32>) -> FoldedCallPosition {
		let Some(folded) = self.folded(tid) else {
			return FoldedCallPosition {
				count: 0,
				location: None,
			};
		};
		let nodes = &self.threads[&tid].nodes;
		let location = id.and_then(|id| folded.locate(nodes, id)).map(|ordinal| {
			let node = &nodes[folded.ids[ordinal] as usize];
			CallLocation {
				ordinal,
				id: node.id,
				depth: folded.depths[node.id as usize],
			}
		});
		FoldedCallPosition {
			count: folded.ids.len(),
			location,
		}
	}

	pub(super) fn branches(
		&self,
		node: &CallNode,
		folded: Option<&FoldedCalls>,
	) -> (bool, Vec<u16>) {
		let tracker = &self.threads[&node.tid];
		let last_child = folded.map_or(&tracker.last_child, |f| &f.last_child);
		let mut lanes = Vec::new();
		let mut caller = folded.map_or(node.parent_id, |f| f.parent(node.id));
		while let Some(id) = caller {
			let parent = &tracker.nodes[id as usize];
			if last_child[id as usize] > node.id {
				lanes.push(folded.map_or(parent.depth, |f| f.depths[id as usize]));
			}
			caller = folded.map_or(parent.parent_id, |f| f.parent(id));
		}
		(last_child[node.id as usize] > node.id, lanes)
	}

	pub(crate) fn name(&self, tid: u32, id: u32) -> Option<&str> {
		Some(&self.threads.get(&tid)?.nodes.get(id as usize)?.name)
	}

	pub(crate) fn counts(&self, tid: u32) -> (u32, u32) {
		self.threads.get(&tid).map_or((0, 0), |thread| {
			(thread.nodes.len() as u32, thread.ext_count)
		})
	}
}
