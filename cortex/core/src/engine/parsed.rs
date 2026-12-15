use super::backing::Backing;
use bincode::Options;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::sync::Mutex;

use super::build::Record;
use super::vector_page::VectorPage;
use super::callgraph::StepCallMeta;
use super::filter_columns::Builder;
use super::index::{TRACE_PAGE_SIZE, TraceIndex, Workspace};
use super::replay::decode_svc;
use crate::arm64::{Disasm, reg_name};
use crate::arm64::{flow::classify_flow, mem::decode_mem_accesses};
use crate::error::{CortexError, Result};
use crate::format::KTRACE_REG_COUNT;
use crate::model::{MemAccess, RegDelta, SvcInfo, TraceStep};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct ParsedRow {
	#[serde(skip)]
	pub pc: u64,
	#[serde(skip)]
	pub vectors: Option<std::sync::Arc<crate::format::vectors::VectorState>>,
	#[serde(skip)]
	pub insn: u32,
	#[serde(skip)]
	pub(super) timestamp: u64,
	pub(super) invocation: u32,
	cpu: u16,
	pub flags: u16,
	depth: u16,
	#[serde(skip)]
	pub(super) call: u32,
	pub target: Option<String>,
	pub(super) external: bool,
	pub(super) reset: Option<Vec<u64>>,
	pub changes: SmallVec<[(u8, u64); 2]>,
	pub mem: Vec<MemAccess>,
	pub svc: Option<SvcInfo>,
}

impl TraceIndex {
	pub fn step_block(&self, tid: u32, block: usize, registers: bool, assembly: bool) -> Result<Vec<TraceStep>> {
		self.workspace()?.step_block(tid, block, self.session_info().module_base, registers, assembly)
	}
}

impl Workspace {
	pub(super) fn step_block(&self, tid: u32, block: usize, base: u64, registers: bool, assembly: bool) -> Result<Vec<TraceStep>> {
		let Some(records) = self.threads.get(&tid).and_then(|t| t.blocks.get(block)) else {
			return Ok(Vec::new());
		};
		let mut regs = [0; KTRACE_REG_COUNT];
		Ok(records
			.read_block(&self.backing, &self.assembly, registers)?
			.into_iter()
			.enumerate()
			.map(|(i, mut row)| {
				let step = (block * TRACE_PAGE_SIZE + i) as u64;
				if let Some(target) = &row.target
					&& let Some(label) = self.calls.jni_display(tid, step)
						.or_else(|| self.calls.restored.get(target).map(String::as_str)) {
					row.target = Some(label.to_owned());
				}
				let op = assembly.then(|| &self.assembly[&row.insn]);
				row.expand(tid, step, base, op, registers.then_some(&mut regs))
			})
			.collect())
	}
}

impl ParsedRow {
	fn expand(
		self,
		tid: u32,
		step: u64,
		base: u64,
		op: Option<&Disasm>,
		regs: Option<&mut [u64; KTRACE_REG_COUNT]>,
	) -> TraceStep {
		let mut before = Vec::new();
		let mut deltas = Vec::new();
		if let Some(regs) = regs {
			if let Some(values) = self.reset {
				regs.copy_from_slice(&values);
			}
			before = regs.to_vec();
			deltas.reserve(self.changes.len());
			for (index, after) in self.changes {
				deltas.push(RegDelta {
					index,
					name: reg_name(index as usize).into(),
					before: std::mem::replace(&mut regs[index as usize], after),
					after,
				});
			}
		}
		TraceStep {
			tid,
			step,
			pc: self.pc,
			offset: self.pc.saturating_sub(base),
			insn: self.insn,
			timestamp: self.timestamp,
			invocation_id: self.invocation,
			cpu: self.cpu,
			flags: self.flags,
			depth: self.depth,
			call_id: self.call,
			call_target: self.target,
			call_is_external: self.external,
			regs: before,
			vectors: self.vectors,
			deltas,
			mem: self.mem,
			svc: self.svc,
			mnemonic: op.map(|op| op.mnemonic.clone()).unwrap_or_default(),
			operands: op.map(|op| op.operands.clone()).unwrap_or_default(),
		}
	}
}

#[derive(Serialize, Deserialize)]
pub(super) struct Block {
	#[serde(skip)]
	pub search: super::filter_cache::Slot,
	#[serde(skip)]
	pub(super) legacy_memory: bool,
	pub(super) offset: u64,
	size: usize,
	raw_size: usize,
	pub count: usize,
	pub categories: [Vec<u64>; 4],
}

#[derive(Default, Serialize, Deserialize)]
struct Columns {
	pc_deltas: Vec<i64>,
	time_deltas: Vec<u64>,
	instructions: Vec<u32>,
	call_deltas: Vec<i32>,
}

pub(super) enum Observation {
	Boundary(u32),
	Access(MemAccess),
}

#[derive(Default)]
pub(super) struct Encoder {
	columns: Columns,
	previous_pc: u64,
	previous_time: u64,
	previous_call: u32,
	previous_address: u64,
	raw: Vec<u8>,
	pub count: usize,
	pub touched: FxHashMap<u64, u16>,
	pub observations: Vec<(u16, Observation)>,
	categories: [Vec<u64>; 4],
}

pub struct EncodeInput<'a> {
	pub step: &'a Record,
	pub pre: &'a [u64; KTRACE_REG_COUNT],
	pub post: Option<&'a [u64; KTRACE_REG_COUNT]>,
	pub mask: u64,
	pub reset: bool,
	pub call: StepCallMeta,
	pub return_insn: bool,
	pub snaps: Vec<MemAccess>,
}

pub(super) fn touch(touched: &mut FxHashMap<u64, u16>, access: &MemAccess) {
	let mut address = access.addr;
	let mut remaining = u32::from(access.size);
	while remaining > 0 {
		let shift = (address & 15) as u32;
		let size = remaining.min(16 - shift);
		*touched.entry(address >> 4).or_default() |=
			(((1u32 << size) - 1) << shift) as u16;
		address = address.wrapping_add(u64::from(size));
		remaining -= size;
	}
}

impl Encoder {
	pub fn push(&mut self, input: EncodeInput<'_>, search: Option<&mut Builder>) -> Result<()> {
		let EncodeInput {
			step,
			pre,
			post,
			mut mask,
			reset,
			call,
			return_insn,
			snaps,
		} = input;
		let mut changes = SmallVec::new();
		if let Some(regs) = post {
			while mask != 0 {
				let i = mask.trailing_zeros() as usize;
				if pre[i] != regs[i] {
					changes.push((i as u8, regs[i]));
				}
				mask &= mask - 1;
			}
		}
		let mut mem = snaps;
		mem.extend(decode_mem_accesses(step.pc, step.insn, pre, post));
		let mut row = ParsedRow {
			vectors: None,
			pc: step.pc,
			insn: step.insn,
			timestamp: step.timestamp,
			invocation: step.invocation,
			cpu: step.cpu,
			flags: step.flags,
			depth: call.depth,
			call: call.call_id,
			target: call.call_target,
			external: call.call_is_external,
			reset: reset.then(|| pre.to_vec()),
			changes,
			mem,
			svc: decode_svc(classify_flow(step.pc, step.insn), pre, post),
		};
		if let Some(search) = search {
			search.push(&row);
		}
		if step.segment_start {
			self.observations.push((self.count as u16, Observation::Boundary(step.invocation)));
		}
		for access in &row.mem {
			self.observations.push((self.count as u16, Observation::Access(access.clone())));
			touch(&mut self.touched, access);
		}
		for (bits, matched) in self.categories.iter_mut().zip([
			row.target.is_some() || return_insn,
			!row.mem.is_empty(),
			row.svc.is_some(),
			row.flags & (0x3e | crate::format::REC_GAP) != 0,
		]) {
			if matched {
				bits.resize(self.count / 64 + 1, 0);
				bits[self.count / 64] |= 1 << (self.count % 64);
			}
		}
		self.columns
			.pc_deltas
			.push(row.pc.wrapping_sub(self.previous_pc) as i64);
		self.columns
			.time_deltas
			.push(row.timestamp.wrapping_sub(self.previous_time));
		self.columns.instructions.push(row.insn);
		self.columns
			.call_deltas
			.push(row.call.wrapping_sub(self.previous_call) as i32);
		self.previous_pc = row.pc;
		self.previous_time = row.timestamp;
		self.previous_call = row.call;
		for access in &mut row.mem {
			let address = access.addr;
			access.addr ^= self.previous_address;
			self.previous_address = address;
		}
		bincode::DefaultOptions::new()
			.serialize_into(&mut self.raw, &row)
			.map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		self.count += 1;
		Ok(())
	}

	pub fn finish(mut self, vectors: VectorPage) -> Result<(Block, Vec<u8>, FxHashMap<u64, u16>)> {
		bincode::DefaultOptions::new()
			.serialize_into(&mut self.raw, &self.columns)
			.map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		vectors.write(&mut self.raw)?;
		let compressed = lz4_flex::block::compress(&self.raw);
		let block = Block {
			search: Default::default(),
			legacy_memory: false,
			offset: 0,
			size: compressed.len(),
			raw_size: self.raw.len(),
			count: self.count,
			categories: self.categories,
		};
		Ok((block, compressed, self.touched))
	}
}

impl Block {
	pub(super) fn valid(&self, count: usize, end: u64) -> bool {
		self.count == count
			&& self.size != 0
			&& self.raw_size <= (self.size as u64).saturating_mul(256) as usize
			&& self
				.offset
				.checked_add(self.size as u64)
				.is_some_and(|n| n <= end)
			&& self
				.categories
				.iter()
				.all(|bits| bits.len() <= count.div_ceil(64))
	}

	pub fn read(
		&self,
		backing: &Mutex<Backing>,
		assembly: &FxHashMap<u32, Disasm>,
	) -> Result<Vec<ParsedRow>> {
		self.read_block(backing, assembly, false)
	}

	fn read_block(
		&self,
		backing: &Mutex<Backing>,
		assembly: &FxHashMap<u32, Disasm>,
		registers: bool,
	) -> Result<Vec<ParsedRow>> {
		let mut compressed = vec![0; self.size];
		backing
			.lock()
			.unwrap()
			.read_at(self.offset, &mut compressed)?;
		let raw = lz4_flex::block::decompress(&compressed, self.raw_size)
			.map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		let mut input = &raw[..];
		let options = bincode::DefaultOptions::new().with_limit(raw.len() as u64);
		let invalid = |e: bincode::Error| CortexError::InvalidFormat(e.to_string());
		let mut rows = (0..self.count)
			.map(|_| options.deserialize_from(&mut input).map_err(invalid))
			.collect::<Result<Vec<ParsedRow>>>()?;
		let columns: Columns = options.deserialize_from(&mut input).map_err(invalid)?;
		VectorPage::read(input, &mut rows, registers)?;
		if [
			columns.pc_deltas.len(),
			columns.time_deltas.len(),
			columns.instructions.len(),
			columns.call_deltas.len(),
		] != [self.count; 4]
		{
			return Err(CortexError::InvalidFormat(
				"incomplete trace index block".into(),
			));
		}
		let (mut pc, mut timestamp, mut call, mut address) = (0u64, 0u64, 0u32, 0u64);
		for (i, row) in rows.iter_mut().enumerate() {
			pc = pc.wrapping_add_signed(columns.pc_deltas[i]);
			timestamp = timestamp.wrapping_add(columns.time_deltas[i]);
			call = call.wrapping_add_signed(columns.call_deltas[i]);
			row.pc = pc;
			row.timestamp = timestamp;
			if !assembly.contains_key(&columns.instructions[i])
				|| row
					.reset
					.as_ref()
					.is_some_and(|values| values.len() != KTRACE_REG_COUNT)
				|| row
					.changes
					.iter()
					.any(|&(index, _)| index as usize >= KTRACE_REG_COUNT)
				|| row
					.mem
					.iter()
					.any(|access| access.size == 0 || access.size > 8)
			{
				return Err(CortexError::InvalidFormat(
					"invalid data in trace block".into(),
				));
			}
			row.insn = columns.instructions[i];
			row.call = call;
			for access in &mut row.mem {
				address ^= access.addr;
				access.addr = address;
			}
		}
		if self.legacy_memory {
			super::legacy_memory::replay(&mut rows)?;
		}
		Ok(rows)
	}
}
