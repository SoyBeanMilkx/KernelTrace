use super::index::{TRACE_PAGE_SIZE, Thread, TraceIndex, Workspace};
use super::parsed::ParsedRow;
use super::strings::{self, Collector, TraceString};
use crate::arm64::mem::{decode_mem_accesses, is_simd_memory};
use crate::error::{CortexError, Result};
use crate::format::KTRACE_REG_COUNT;
use crate::model::AccessKind;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

type History = FxHashMap<u64, Vec<(usize, u16)>>;

pub(super) struct Directory {
	history: History,
	bits: Vec<Vec<u64>>,
}

pub(super) fn replay(rows: &mut [ParsedRow]) -> Result<()> {
	let mut regs = [0; KTRACE_REG_COUNT];
	if rows.first().is_some_and(|row| row.reset.is_none()) {
		return Err(CortexError::InvalidFormat("missing register baseline".into()));
	}
	for row in rows {
		if let Some(reset) = &row.reset {
			regs.copy_from_slice(reset);
		}
		if is_simd_memory(row.insn) && row.mem.iter().all(|m| m.kind == AccessKind::Snapshot) {
			row.mem.extend(decode_mem_accesses(row.pc, row.insn, &regs, None));
		}
		for &(id, value) in &row.changes {
			regs[id as usize] = value;
		}
	}
	Ok(())
}

impl Thread {
	fn legacy(&self) -> bool {
		self.blocks.first().is_some_and(|b| b.legacy_memory)
	}

	fn repair(&self, data: &Workspace, stop: impl Fn() -> bool) -> Result<&Directory> {
		if let Some(dir) = self.repaired.get() {
			return Ok(dir);
		}
		let mut history = History::default();
		let mut bits = Vec::with_capacity(self.blocks.len());
		for batch in self.blocks.chunks(128) {
			if stop() {
				return Err(CortexError::InvalidArg("Index rebuild cancelled".into()));
			}
			let results = batch.par_iter().map(|block| {
				let mut touched = FxHashMap::default();
				let mut mask = Vec::new();
				for (i, row) in block.read(&data.backing, &data.assembly)?.into_iter().enumerate() {
					if row.mem.is_empty() {
						continue;
					}
					mask.resize(i / 64 + 1, 0u64);
					mask[i / 64] |= 1 << (i % 64);
					for access in row.mem {
						super::parsed::touch(&mut touched, &access);
					}
				}
				Ok((touched, mask))
			}).collect::<Result<Vec<_>>>()?;
			for (touched, mask) in results {
				for (region, bytes) in touched {
					history.entry(region).or_default().push((bits.len(), bytes));
				}
				bits.push(mask);
			}
		}
		Ok(self.repaired.get_or_init(|| Directory { history, bits }))
	}

	pub(super) fn history(&self, data: &Workspace) -> Result<&History> {
		Ok(if self.legacy() { &self.repair(data, || false)?.history } else { &self.memory })
	}

	pub(super) fn memory_bits(&self, data: &Workspace, block: usize) -> Result<&[u64]> {
		Ok(if self.legacy() { &self.repair(data, || false)?.bits[block] } else { &self.blocks[block].categories[1] })
	}
}

impl TraceIndex {
	pub fn prepare_memory_index(&self, tid: u32, stop: impl Fn() -> bool) -> Result<()> {
		let data = self.workspace()?;
		if let Some(thread) = data.threads.get(&tid) && thread.legacy() {
			thread.repair(data, stop)?;
		}
		Ok(())
	}

	pub fn trace_strings_checked(&self, stop: impl Fn() -> bool) -> Result<&[TraceString]> {
		self.workspace()?.observations(stop)
	}
}

impl Workspace {
	pub(super) fn observations(&self, stop: impl Fn() -> bool) -> Result<&[TraceString]> {
		if !self.threads.values().any(|t| t.legacy() || t.rebuild_strings) {
			return Ok(&self.strings);
		}
		if let Some(rows) = self.legacy_strings.get() {
			return Ok(rows);
		}
		let _guard = self.string_rebuild.lock().unwrap();
		if let Some(rows) = self.legacy_strings.get() {
			return Ok(rows);
		}
		let mut strings: Vec<_> = self.strings.iter().filter(|s| {
			let thread = &self.threads[&s.tid];
			!thread.legacy() && !thread.rebuild_strings
		}).cloned().collect();
		for (&tid, thread) in &self.threads {
			if !thread.legacy() && !thread.rebuild_strings {
				continue;
			}
			let mut collector = Collector::default();
			let mut boundaries = thread.segments.iter().copied().peekable();
			for (id, block) in thread.blocks.iter().enumerate() {
				if stop() {
					return Err(CortexError::InvalidArg("String rebuild cancelled".into()));
				}
				for (i, row) in block.read(&self.backing, &self.assembly)?.into_iter().enumerate() {
					let step = (id * TRACE_PAGE_SIZE + i) as u64;
					if boundaries.next_if_eq(&step).is_some() {
						collector.boundary(step, row.invocation);
					}
					for access in row.mem {
						collector.observe(step, &access);
					}
				}
			}
			collector.finish(tid, &mut strings);
		}
		strings::sort(&mut strings);
		Ok(self.legacy_strings.get_or_init(|| strings))
	}
}
