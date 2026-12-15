use std::collections::HashMap;
use std::sync::Arc;
use crate::format::vectors::{Tracker, VectorState};
use crate::error::Result;

use crate::arm64::flow::{FlowKind, classify_flow};
use crate::arm64::mem::decode_mem_accesses;
use crate::arm64::syscall::syscall_name;
use crate::arm64::{disassemble, reg_name};
use crate::format::{
	KTRACE_REC_FULL_REGS, KTRACE_REC_MEM_SNAP, KTRACE_REG_COUNT, RawRecord, decode_snap_accesses,
};
use crate::model::{MemAccess, RegDelta, SvcInfo};

#[derive(Debug, Clone)]
pub struct ReplayedStep {
	pub step: u64,
	pub timestamp: u64,
	pub tid: u32,
	pub invocation_id: u32,
	pub cpu: u16,
	pub pc: u64,
	pub insn: u32,
	pub flags: u16,
	pub flow: FlowKind,
	pub mnemonic: String,
	pub operands: String,
	pub vectors: Option<Arc<VectorState>>,
	pub pre_regs: [u64; KTRACE_REG_COUNT],
	pub post_regs: Option<[u64; KTRACE_REG_COUNT]>,
	pub next_pc: Option<u64>,
	pub next_flags: u16,
	pub deltas: Vec<RegDelta>,
	pub mem: Vec<MemAccess>,
	pub svc: Option<SvcInfo>,
}

struct PendingRecord {
	step: u64,
	raw: RawRecord,
	regs: [u64; KTRACE_REG_COUNT],
	snaps: Vec<MemAccess>,
	after_svc: bool,
}

struct ThreadReplay {
	next_step: u64,
	regs: [u64; KTRACE_REG_COUNT],
	has_regs: bool,
	last_inv: u32,
	pending: Option<PendingRecord>,
	vectors: Tracker,
}

impl Default for ThreadReplay {
	fn default() -> Self {
		Self {
			next_step: 0,
			regs: [0u64; KTRACE_REG_COUNT],
			has_regs: false,
			last_inv: 0,
			pending: None,
			vectors: Tracker::default(),
		}
	}
}

pub struct ReplayEngine {
	uncertain: bool,
	disassemble: bool,
	threads: HashMap<u32, ThreadReplay>,
}

fn can_attach_snap(prev: &PendingRecord, snap: &RawRecord) -> bool {
	prev.raw.invocation_id == snap.invocation_id
		&& super::session::accepts_snapshot(prev.raw.pc, prev.raw.insn, prev.raw.flags, prev.after_svc)
}

impl ReplayEngine {
	pub fn new(disassemble: bool, uncertain: bool) -> Self {
		Self {
			uncertain,
			disassemble,
			threads: HashMap::new(),
		}
	}

	pub fn push(&mut self, mut raw: RawRecord) -> Result<Option<ReplayedStep>> {
		let state = self.threads.entry(raw.tid).or_default();
		let key = (raw.timestamp, raw.pc, raw.invocation_id);
		if raw.flags & crate::format::KTRACE_REC_VEC_REGS != 0 {
			state.vectors.apply(key, raw.flags, raw.insn, raw.reg_mask, raw.reg_slice())?;
			return Ok(None);
		}
		if (raw.flags & KTRACE_REC_MEM_SNAP) != 0 {
			if let Some(prev) = state.pending.as_mut()
				&& can_attach_snap(prev, &raw)
			{
				prev.snaps.extend(decode_snap_accesses(
					raw.pc,
					(raw.insn & 0xffff) as usize,
					raw.reg_slice(),
				));
			}
			return Ok(None);
		}

		let mut cur_regs = if !state.has_regs
			|| (raw.flags & KTRACE_REC_FULL_REGS) != 0
			|| raw.invocation_id != state.last_inv
		{
			[0u64; KTRACE_REG_COUNT]
		} else {
			state.regs
		};

		apply_reg_mask(&mut cur_regs, raw.reg_mask, raw.reg_slice());
		let cur_step = state.next_step;
		state.next_step += 1;
		state.regs = cur_regs;
		state.has_regs = true;
		state.last_inv = raw.invocation_id;

		let mut after_svc = false;
		let finished = if let Some(prev) = state.pending.take() {
			let same_inv = prev.raw.invocation_id == raw.invocation_id;
			crate::format::mark_gap(&mut raw.flags, same_inv && self.uncertain);
			let same_inv = same_inv && raw.flags & crate::format::DISCONTINUITY == 0;
			let post = if same_inv { Some(&cur_regs) } else { None };
			let next_pc = if same_inv { Some(raw.pc) } else { None };
			let next_flags = if same_inv { raw.flags } else { 0 };
			after_svc = same_inv
				&& matches!(classify_flow(prev.raw.pc, prev.raw.insn), FlowKind::Svc(_))
				&& raw.pc == prev.raw.pc.wrapping_add(4);
			Some(finalize_step(
				prev,
				state.vectors.state.clone(),
				post,
				next_pc,
				next_flags,
				self.disassemble,
			))
		} else {
			None
		};

		state.vectors.begin(key, raw.flags);
		state.pending = Some(PendingRecord {
			step: cur_step,
			raw,
			regs: cur_regs,
			snaps: Vec::new(),
			after_svc,
		});

		Ok(finished)
	}

	pub fn flush(&mut self) -> Vec<ReplayedStep> {
		let mut tids: Vec<u32> = self.threads.keys().copied().collect();
		tids.sort_unstable();
		let mut out = Vec::new();
		for tid in tids {
			if let Some(mut st) = self.threads.remove(&tid)
				&& let Some(prev) = st.pending.take()
			{
				out.push(finalize_step(prev, st.vectors.state, None, None, 0, self.disassemble));
			}
		}
		out
	}
}

fn apply_reg_mask(regs: &mut [u64; KTRACE_REG_COUNT], mut mask: u64, vals: &[u64]) {
	let mut idx = 0usize;
	while mask != 0 && idx < vals.len() {
		let bit = mask.trailing_zeros() as usize;
		if bit < KTRACE_REG_COUNT {
			regs[bit] = vals[idx];
		}
		mask &= mask - 1;
		idx += 1;
	}
}

fn compute_deltas(pre: &[u64; KTRACE_REG_COUNT], post: &[u64; KTRACE_REG_COUNT]) -> Vec<RegDelta> {
	let mut deltas = Vec::new();
	for i in 0..KTRACE_REG_COUNT {
		if pre[i] != post[i] {
			deltas.push(RegDelta {
				index: i as u8,
				name: reg_name(i).to_string(),
				before: pre[i],
				after: post[i],
			});
		}
	}
	deltas
}

fn finalize_step(
	prev: PendingRecord,
	vectors: Option<Arc<VectorState>>,
	post: Option<&[u64; KTRACE_REG_COUNT]>,
	next_pc: Option<u64>,
	next_flags: u16,
	do_disasm: bool,
) -> ReplayedStep {
	let flow = classify_flow(prev.raw.pc, prev.raw.insn);
	let (mnemonic, operands) = if do_disasm {
		let d = disassemble(prev.raw.insn);
		(d.mnemonic, d.operands)
	} else {
		(String::new(), String::new())
	};

	let deltas = post
		.map(|p| compute_deltas(&prev.regs, p))
		.unwrap_or_default();
	let mut mem = prev.snaps;
	mem.extend(decode_mem_accesses(prev.raw.pc, prev.raw.insn, &prev.regs, post));
	let svc = decode_svc(flow, &prev.regs, post);

	ReplayedStep {
		step: prev.step,
		timestamp: prev.raw.timestamp,
		tid: prev.raw.tid,
		invocation_id: prev.raw.invocation_id,
		cpu: prev.raw.cpu,
		pc: prev.raw.pc,
		insn: prev.raw.insn,
		flags: prev.raw.flags,
		flow,
		mnemonic,
		operands,
		vectors,
		pre_regs: prev.regs,
		post_regs: post.copied(),
		next_pc,
		next_flags,
		deltas,
		mem,
		svc,
	}
}

pub(super) fn decode_svc(
	flow: FlowKind,
	regs: &[u64; KTRACE_REG_COUNT],
	post: Option<&[u64; KTRACE_REG_COUNT]>,
) -> Option<SvcInfo> {
	match flow {
		FlowKind::Svc(_) => {
			let nr = regs[8] as u32;
			Some(SvcInfo {
				number: nr,
				name: syscall_name(nr).to_string(),
				args: [regs[0], regs[1], regs[2], regs[3], regs[4], regs[5]],
				ret: post.map(|p| p[0]),
			})
		}
		_ => None,
	}
}
