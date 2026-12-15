use super::address::untag;
use super::descriptors::Change;
use super::effects::{EffectIndex, EffectKind, MAP_ANONYMOUS, MemEffect, extract_effect, normalize_symbol};
use crate::engine::index::{TRACE_PAGE_SIZE, Thread, Workspace};
use crate::error::Result;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Boundary {
	Allocation,
	Released,
	Resized,
	Mapping,
	Unmapped,
}

impl Boundary {
	pub fn reason(self) -> &'static str {
		match self {
			Self::Allocation => "new_allocation",
			Self::Released => "freed",
			Self::Resized => "resized",
			Self::Mapping => "file_mapping",
			Self::Unmapped => "unmapped",
		}
	}
}

enum Action {
	PageSize(u64),
	Allocate(u64, u64, bool),
	Free(u64),
	Resize(u64, u64, u64),
	Map(u64, u64, bool),
	Unmap(u64, u64),
	Remap { src: u64, old: u64, dst: u64, len: u64, keep: bool },
	File(Change),
}

impl Action {
	fn parse(name: &str, args: [u64; 4], ret: u64) -> Option<Self> {
		let [a, b, c, d] = args;
		let mapped = !(-4095..0).contains(&(ret as i64));
		Some(match name {
			"getpagesize" if matches!(ret, 4096 | 16384 | 65536) => Self::PageSize(ret),
			"malloc" if ret != 0 => Self::Allocate(ret, a, false),
			"aligned_alloc" | "memalign" if ret != 0 => Self::Allocate(ret, b, false),
			"calloc" if ret != 0 => Self::Allocate(ret, a.checked_mul(b)?, true),
			"free" if a != 0 => Self::Free(a),
			"realloc" if ret != 0 || b == 0 => Self::Resize(a, ret, b),
			"mmap" | "mmap64" if mapped => Self::Map(ret, b, d & MAP_ANONYMOUS != 0),
			"munmap" if ret as i32 == 0 => Self::Unmap(a, b),
			"mremap" if mapped => Self::Remap { src: a, old: b, dst: ret, len: c, keep: d & 4 != 0 },
			_ => Self::File(Change::parse(name, args, ret)?),
		})
	}
}

#[derive(Default)]
struct Allocations {
	sizes: BTreeMap<u64, u64>,
	page_size: u64,
}

impl Allocations {
	fn forget(&mut self, base: u64, len: u64) {
		if len == 0 {
			return;
		}
		let lo = untag(base);
		let hi = lo.saturating_add(len);
		if let Some((&ptr, &size)) = self.sizes.range(..lo).next_back()
			&& ptr.saturating_add(size) > lo {
			self.sizes.remove(&ptr);
		}
		while let Some((&ptr, _)) = self.sizes.range(lo..hi).next() {
			self.sizes.remove(&ptr);
		}
	}

	fn apply(&mut self, index: &mut EffectIndex, start: u64, step: u64, action: Action) {
		let page = self.page_size.max(4096);
		let span = |len: u64| len.checked_next_multiple_of(page);
		let mut emit = |dst: u64, len: u64, kind| {
			if len > 0 && dst.checked_add(len).is_some() {
				index.effects.push(MemEffect { step, dst, len, kind, call: 0 });
			}
		};
		use EffectKind::{Copy, Invalidate, Zeroed};
		let (src, old, dst, len, from, to) = match action {
			Action::PageSize(size) => {
				self.page_size = size;
				return;
			}
			Action::Allocate(ptr, len, zero) => {
				self.sizes.insert(untag(ptr), len);
				emit(ptr, len, if zero { Zeroed } else { Invalidate(Boundary::Allocation) });
				return;
			}
			Action::Free(ptr) => {
				if let Some(len) = self.sizes.remove(&untag(ptr)) {
					emit(ptr, len, Invalidate(Boundary::Released));
				}
				return;
			}
			Action::Resize(src, dst, len) => {
				let old = self.sizes.remove(&untag(src)).unwrap_or(0);
				if dst != 0 {
					self.sizes.insert(untag(dst), len);
				}
				(src, old, dst, len, Boundary::Released, Boundary::Allocation)
			}
			Action::Map(ptr, len, zero) => {
				let Some(len) = span(len) else { return };
				self.forget(ptr, len);
				emit(ptr, len, if zero { Zeroed } else { Invalidate(Boundary::Mapping) });
				return;
			}
			Action::Unmap(ptr, len) => {
				let Some(len) = span(len) else { return };
				self.forget(ptr, len);
				emit(ptr, len, Invalidate(Boundary::Unmapped));
				return;
			}
			Action::Remap { src, old, dst, len, keep } => {
				let (Some(old), Some(len)) = (span(old), span(len)) else { return };
				self.forget(src, old);
				self.forget(dst, len);
				let from = if keep { Boundary::Resized } else { Boundary::Unmapped };
				(src, old, dst, len, from, Boundary::Resized)
			}
			Action::File(change) => return index.files.apply(change, start, step),
		};
		let keep = len.min(old);
		if src == dst {
			emit(dst.saturating_add(keep), len.abs_diff(old), Invalidate(Boundary::Resized));
		} else {
			emit(src, old, Invalidate(from));
			emit(dst, len, Invalidate(to));
			if src.checked_add(keep).is_some() {
				emit(dst, keep, Copy { src });
			}
		}
	}
}

impl Thread {
	fn syscalls(&self, data: &Workspace, events: &mut Vec<(u64, Action)>) -> Result<()> {
		for (id, block) in self.blocks.iter().enumerate() {
			if block.categories[2].is_empty() {
				continue;
			}
			let rows = block.read(&data.backing, &data.assembly)?;
			for (i, row) in rows.iter().enumerate() {
				let Some(svc) = &row.svc else { continue };
				let Some(ret) = svc.ret else { continue };
				let Some(action) = Action::parse(&svc.name, *svc.args.first_chunk().unwrap(), ret) else { continue };
				let next;
				let resume = if let Some(resume) = rows.get(i + 1) {
					resume
				} else if let Some(block) = self.blocks.get(id + 1) {
					next = block.read(&data.backing, &data.assembly)?;
					let Some(resume) = next.first() else { continue };
					resume
				} else {
					continue;
				};
				if resume.invocation == row.invocation && resume.flags & crate::format::DISCONTINUITY == 0
					&& resume.pc == row.pc.wrapping_add(4) {
					events.push(((id * TRACE_PAGE_SIZE + i + 1) as u64, action));
				}
			}
		}
		Ok(())
	}

	pub(super) fn effects(&self, data: &Workspace, tid: u32) -> Result<&EffectIndex> {
		if let Some(index) = self.effects.get() {
			return Ok(index);
		}
		let mut index = EffectIndex::default();
		let mut events = Vec::new();
		for call in data.calls.nodes(tid) {
			if !call.is_external || call.end_step >= self.count.saturating_sub(1) {
				continue;
			}
			let Some(ret) = call.ret_val else { continue };
			let step = call.end_step + 1;
			if call.start_step < self.segment_start(step) {
				continue;
			}
			if call.module.rsplit('/').next() == Some("libc.so")
				&& let Some(name) = normalize_symbol(call)
				&& let Some(action) = Action::parse(name, *call.args.first_chunk().unwrap(), ret) {
				events.push((step, action));
			} else if let Some(effect) = extract_effect(call) {
				index.effects.push(effect);
			}
		}
		self.syscalls(data, &mut events)?;
		events.sort_by_key(|v| v.0);
		let mut allocations = Allocations::default();
		let mut start = 0;
		for (step, action) in events {
			let segment = self.segment_start(step);
			if start != segment {
				allocations.sizes.clear();
				start = segment;
			}
			allocations.apply(&mut index, start, step, action);
		}
		index.effects.sort_by_key(|e| e.step);
		Ok(self.effects.get_or_init(|| index))
	}
}
