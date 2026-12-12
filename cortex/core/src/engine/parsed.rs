use super::backing::Backing;
use bincode::Options;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::sync::Mutex;

use super::build::Record;
use super::callgraph::StepCallMeta;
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

impl ParsedRow {
	pub fn expand(
		self,
		tid: u32,
		step: u64,
		base: u64,
		assembly: &FxHashMap<u32, Disasm>,
		regs: &mut [u64; KTRACE_REG_COUNT],
	) -> TraceStep {
		if let Some(values) = self.reset {
			regs.copy_from_slice(&values);
		}
		let before = regs.to_vec();
		let deltas = self
			.changes
			.into_iter()
			.map(|(index, after)| {
				let reg = &mut regs[index as usize];
				RegDelta {
					index,
					name: reg_name(index as usize).into(),
					before: std::mem::replace(reg, after),
					after,
				}
			})
			.collect();
		let op = &assembly[&self.insn];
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
			deltas,
			mem: self.mem,
			svc: self.svc,
			mnemonic: op.mnemonic.clone(),
			operands: op.operands.clone(),
		}
	}
}

#[derive(Serialize, Deserialize)]
pub(super) struct Block {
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
	pub observations: Vec<(u16, MemAccess)>,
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

impl Encoder {
	pub fn push(&mut self, input: EncodeInput<'_>) -> Result<()> {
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
		for access in &row.mem {
			self.observations.push((self.count as u16, access.clone()));
			let mut address = access.addr;
			let mut remaining = u32::from(access.size);
			while remaining > 0 {
				let shift = (address & 15) as u32;
				let size = remaining.min(16 - shift);
				*self.touched.entry(address >> 4).or_default() |=
					(((1u32 << size) - 1) << shift) as u16;
				address = address.wrapping_add(u64::from(size));
				remaining -= size;
			}
		}
		for (bits, matched) in self.categories.iter_mut().zip([
			row.target.is_some() || return_insn,
			!row.mem.is_empty(),
			row.svc.is_some(),
			row.flags & 0x3e != 0,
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

	pub fn finish(mut self) -> Result<(Block, Vec<u8>, FxHashMap<u64, u16>)> {
		bincode::DefaultOptions::new()
			.serialize_into(&mut self.raw, &self.columns)
			.map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		let compressed = lz4_flex::block::compress(&self.raw);
		let block = Block {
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
		let columns: Columns = options.deserialize(input).map_err(invalid)?;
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
		Ok(rows)
	}
}
