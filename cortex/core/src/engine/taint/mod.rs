mod bits;
pub mod export;
mod flow;
mod instruction;
mod library;
mod memory;

use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use super::parsed::ParsedRow;
use crate::arm64::{
	Disasm,
	flow::{FlowKind, classify_flow},
	registers::RegisterAccess,
};
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN, KTRACE_REC_FULL_REGS,
	KTRACE_REC_LOOP_BREAK,
};
use flow::{Byte, Edge, Frontier, Span, Transfer};
use instruction::Registers;
use library::{LibraryCall, Routine};
use serde::{Deserialize, Serialize};
use smallvec::smallvec;

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Seed {
	Register { register: u8, width: u8 },
	Memory { address: String, length: u32 },
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Request {
	pub tid: u32,
	pub step: u64,
	pub forward: bool,
	pub after: bool,
	pub seed: Seed,
}

pub struct Scan {
	tid: u32,
	forward: bool,
	next: Option<u64>,
	first: Option<u64>,
	invocation: u32,
	lost: bool,
	library_return: Option<u64>,
	live: Frontier,
	stop: Option<Stop>,
}

#[derive(Serialize)]
pub struct Node {
	pub step: u64,
	pub pc: String,
	pub instruction: String,
	pub call_id: u32,
	pub function: String,
	pub edges: Vec<flow::Edge>,
}

#[derive(Clone, Serialize)]
pub struct Stop {
	pub step: Option<u64>,
	pub reason: &'static str,
}

#[derive(Serialize)]
pub struct Batch {
	pub nodes: Vec<Node>,
	pub scanned: u64,
	pub stop: Option<Stop>,
}

const STEP_BUDGET: u64 = 8192;
const NODE_BUDGET: usize = 96;
const END_MARKER: u16 = KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK;
const GAP: u16 = KTRACE_REC_ATOMIC_SKIP
	| KTRACE_REC_CALL_RETURN
	| KTRACE_REC_EXT_RETURN;

fn frames(rows: &[ParsedRow]) -> Vec<Registers> {
	let mut regs = [0; crate::format::KTRACE_REG_COUNT];
	let mut frames = Vec::with_capacity(rows.len());
	for row in rows {
		if let Some(reset) = &row.reset {
			regs.copy_from_slice(reset);
		}
		frames.push(regs);
		for &(r, value) in &row.changes {
			regs[usize::from(r)] = value;
		}
	}
	frames
}

impl Scan {
	pub fn new(index: &TraceIndex, request: Request) -> Result<Self> {
		let Request { tid, step, after, forward, seed } = request;
		let data = index.workspace()?;
		let thread = data
			.threads
			.get(&tid)
			.filter(|t| step < t.count)
			.ok_or_else(|| CortexError::InvalidArg("Invalid taint origin".into()))?;
		let mut live = Frontier::default();
		match seed {
			Seed::Register { register, width } if register < 33 && matches!(width, 4 | 8) => {
				for n in 0..if register == 32 { 1 } else { width } {
					live.seed(Byte::Reg(register, n));
				}
			}
			Seed::Memory { address, length } => {
				let base = u64::from_str_radix(address.trim_start_matches("0x"), 16)
					.map_err(|_| CortexError::InvalidArg("Invalid memory address".into()))?;
				if !(1..=65536).contains(&length) || base.checked_add(u64::from(length - 1)).is_none() {
					return Err(CortexError::InvalidArg("Invalid memory selection".into()));
				}
				for n in 0..length {
					live.seed(Byte::Mem(base + u64::from(n)));
				}
			}
			_ => return Err(CortexError::InvalidArg("Invalid register selection".into())),
		}
		let rows = thread.blocks[step as usize / TRACE_PAGE_SIZE].read(&data.backing, &data.assembly)?;
		let anchor = &rows[step as usize % TRACE_PAGE_SIZE];
		let next = match (forward, after) {
			(true, true) => step.checked_add(1),
			(false, false) => step.checked_sub(1),
			_ => Some(step),
		};
		let lost = index.session_info().meta.as_ref().is_some_and(|m| m.dropped_records > 0);
		let gap = anchor.flags & (GAP | if lost && step > 0 { KTRACE_REC_FULL_REGS } else { 0 });
		let library_return = (!forward && !after && gap == KTRACE_REC_EXT_RETURN).then_some(step);
		let stop = if anchor.flags & END_MARKER != 0 {
			Some(Stop { step: Some(step), reason: "Origin is a recording end marker" })
		} else {
			(!forward && !after && gap != 0 && library_return.is_none())
				.then_some(Stop { step: Some(step), reason: "Recording gap before origin" })
		};
		Ok(Self {
			tid,
			forward,
			next,
			first: if forward && !after { next } else { None },
			lost,
			invocation: anchor.invocation,
			library_return,
			live,
			stop,
		})
	}

	fn process(
		&mut self,
		step: u64,
		row: &ParsedRow,
		op: &Disasm,
		before: &Registers,
		decoder: &mut RegisterAccess,
		library: Option<&LibraryCall>,
	) -> std::result::Result<Vec<Edge>, &'static str> {
		let gap = row.flags & GAP;
		if row.flags & END_MARKER != 0 {
			return Err("End of recorded execution");
		}
		let snapshot = self.lost && step > 0 && row.flags & KTRACE_REC_FULL_REGS != 0;
		if snapshot && self.forward && Some(step) != self.first {
			return Err("Register snapshot at possible recording gap");
		}
		let expected_return = self.library_return.take();
		if row.invocation != self.invocation
			|| self.forward
				&& gap != 0 && Some(step) != self.first
				&& !(gap == KTRACE_REC_EXT_RETURN && expected_return == Some(step))
		{
			return Err("Recording gap or invocation boundary");
		}
		if !self.forward && expected_return.is_some() && library.is_none() {
			return Err("External return without a modeled call");
		}
		let edges = if let Some(call) = library {
			let (transfers, boundary) = call.transfers(before, &self.live, self.forward)?;
			if let Some(reason) = boundary {
				self.stop = Some(Stop { step: Some(step), reason });
				return Ok(self.live.apply(step, &transfers, self.forward));
			}
			if self.forward {
				self.library_return = step.checked_add(1);
			}
			self.live.apply(step, &transfers, self.forward)
		} else if row.external || row.svc.is_some() {
			let reason = "External call or system call";
			if self.forward {
				let (reg, label) = match classify_flow(row.pc, row.insn) {
					FlowKind::CallIndirect(r) | FlowKind::BranchIndirect(r) if r < 31 => (r, "Call target"),
					FlowKind::Svc(_) => (8, "System call number"),
					_ => return Err(reason),
				};
				self.stop = Some(Stop { step: Some(step), reason });
				return Ok(self.live.apply(
					step,
					&[Transfer::sink(smallvec![Span::reg(reg, 8)], label)],
					true,
				));
			}
			return Err(reason);
		} else {
			let e = decoder.effects(row.insn).ok_or("Instruction semantics unavailable")?;
			let mut after = *before;
			for &(r, val) in &row.changes {
				if e.writes & (1 << r) == 0 && self.live.tracks(Span::reg(r, 8)) {
					return Err("Unexplained change to a tracked register");
				}
				after[usize::from(r)] = val;
			}
			let transfers = instruction::transfers(row, op, before, &after, e, &self.live, self.forward)?;
			self.live.apply(step, &transfers, self.forward)
		};
		if !self.forward && gap == KTRACE_REC_EXT_RETURN {
			self.library_return = Some(step);
		}
		let end = if self.live.empty() {
			Some(if self.forward { "All tracked values overwritten" } else { "All sources resolved" })
		} else if !self.forward && (snapshot || gap != 0 && self.library_return.is_none()) {
			Some("Recording gap")
		} else {
			None
		};
		self.stop = end.map(|reason| Stop { step: Some(step), reason });
		Ok(edges)
	}

	pub fn advance(&mut self, index: &TraceIndex) -> Result<Batch> {
		let data = index.workspace()?;
		let thread = data
			.threads
			.get(&self.tid)
			.ok_or_else(|| CortexError::InvalidArg("Thread unavailable".into()))?;
		let mut decoder = RegisterAccess::new()?;
		let mut nodes = Vec::new();
		let mut scanned = 0;
		while self.stop.is_none() && scanned < STEP_BUDGET && nodes.len() < NODE_BUDGET {
			let Some(start) = self.next.filter(|&s| s < thread.count) else {
				self.stop = Some(Stop {
					step: None,
					reason: if self.forward {
						"End of thread"
					} else {
						"Remaining sources predate this thread’s recording"
					},
				});
				break;
			};
			let block = start as usize / TRACE_PAGE_SIZE;
			let rows = thread.blocks[block].read(&data.backing, &data.assembly)?;
			let frames = frames(&rows);
			while let Some(step) =
				self.next.filter(|&s| s < thread.count && s as usize / TRACE_PAGE_SIZE == block)
			{
				let i = step as usize % TRACE_PAGE_SIZE;
				let row = &rows[i];
				let before = &frames[i];
				let op = &data.assembly[&row.insn];
				let jni = row.external.then(|| data.calls.jni_label(self.tid, step)).flatten();
				let routine = Routine::resolve(row, jni);
				let next_block;
				let resume = if routine.is_some() && i + 1 == rows.len() && block + 1 < thread.blocks.len() {
					next_block = thread.blocks[block + 1].read(&data.backing, &data.assembly)?;
					next_block.first()
				} else {
					rows.get(i + 1)
				};
				let library =
					routine.map(|routine| LibraryCall::new(routine, row, resume, index, self.tid, step));
				let edges = match self.process(step, row, op, before, &mut decoder, library.as_ref()) {
					Ok(edges) => edges,
					Err(reason) => {
						self.stop = Some(Stop { step: Some(step), reason });
						break;
					}
				};
				if !edges.is_empty() {
					nodes.push(Node {
						step,
						call_id: row.call,
						pc: format!("{:#x}", row.pc),
						instruction: format!("{} {}", op.mnemonic, op.operands).trim_end().into(),
						function: if let Some(call) = &library {
							call.label()
						} else {
							data.calls.name(self.tid, row.call).unwrap_or("").into()
						},
						edges,
					});
				}
				scanned += 1;
				self.next = if self.forward { step.checked_add(1) } else { step.checked_sub(1) };
				if self.stop.is_some() || scanned >= STEP_BUDGET || nodes.len() >= NODE_BUDGET {
					break;
				}
			}
		}
		Ok(Batch { nodes, scanned, stop: self.stop.clone() })
	}
}
