use super::{MemoryCell, address};
use super::descriptors::Descriptors;
use super::lifetime::Boundary;
use crate::engine::index::TraceIndex;
use crate::error::Result;
use crate::model::{AccessKind, CallNode};
use std::collections::BTreeMap;
use std::ops::{Range, RangeInclusive};

const MAX_COPY_DEPTH: u8 = 4;
pub(in crate::engine) const MAP_ANONYMOUS: u64 = 0x20;

#[derive(Clone, Copy)]
pub(super) enum EffectKind {
	Invalidate(Boundary),
	Zeroed,
	Fill(u8),
	Copy { src: u64 },
	Unknown,
}

#[derive(Clone, Copy)]
pub(super) struct MemEffect {
	pub(super) call: u32,
	pub(super) step: u64,
	pub(super) dst: u64,
	pub(super) len: u64,
	pub(super) kind: EffectKind,
}

#[derive(Default)]
pub(crate) struct EffectIndex {
	pub(super) effects: Vec<MemEffect>,
	pub(super) files: Descriptors,
}

impl EffectIndex {
	fn between(&self, steps: Range<u64>) -> &[MemEffect] {
		let lo = self.effects.partition_point(|e| e.step < steps.start);
		let hi = self.effects.partition_point(|e| e.step < steps.end);
		&self.effects[lo..hi]
	}

	pub(super) fn next_page(&self, steps: Range<u64>, cursor: u64) -> Option<u64> {
		self.between(steps).iter()
			.filter(|e| !matches!(e.kind, EffectKind::Invalidate(_) | EffectKind::Unknown) && cursor < e.dst + e.len)
			.map(|e| cursor.max(e.dst / super::WINDOW * super::WINDOW))
			.min()
	}

	pub(super) fn tag_ranges(
		&self,
		steps: Range<u64>,
		range: Range<u64>,
		tags: &mut [bool; 256],
	) -> Vec<(Range<u64>, u64)> {
		let mut pending = BTreeMap::from([(range.start, range.end)]);
		let mut ranges = Vec::new();
		for eff in self.between(steps.clone()).iter().rev() {
			let base = address::untag(eff.dst);
			let end = base.saturating_add(eff.len);
			if base >= range.end || end <= range.start {
				continue;
			}
			while let Some((&lo, &hi)) = pending.range(..end).next_back() {
				if hi <= base {
					break;
				}
				tags[address::tag(eff.dst) as usize] = true;
				if tags[0] {
					return Vec::new();
				}
				if !matches!(eff.kind, EffectKind::Invalidate(_) | EffectKind::Zeroed) {
					break;
				}
				pending.remove(&lo);
				ranges.push((lo.max(base)..hi.min(end), eff.step));
				if lo < base {
					pending.insert(lo, base);
				}
				if end < hi {
					pending.insert(end, hi);
				}
			}
			if pending.is_empty() {
				break;
			}
		}
		ranges.extend(pending.into_iter().map(|(lo, hi)| (lo..hi, steps.start)));
		ranges
	}
}

pub fn external_write(call: &CallNode) -> Option<Range<u64>> {
	let e = extract_effect(call)?;
	Some(e.dst..e.dst + e.len)
}

pub(super) fn normalize_symbol(call: &CallNode) -> Option<&str> {
	let label = call.name.rsplit('!').next()?;
	if label.contains("+0x") {
		return None;
	}
	let name = label.split('@').next()?.trim_start_matches('_');
	let name = name.strip_suffix("_chk").unwrap_or(name);
	let name = name
		.strip_suffix("_aarch64_simd")
		.or_else(|| name.strip_suffix("_aarch64_nt"))
		.or_else(|| name.strip_suffix("_aarch64_mops"))
		.or_else(|| name.strip_suffix("_aarch64"))
		.or_else(|| name.strip_suffix("_explicit"))
		.unwrap_or(name);
	Some(name)
}

pub(super) fn extract_effect(call: &CallNode) -> Option<MemEffect> {
	if !call.is_external {
		return None;
	}
	let returned = call.ret_val?;
	let name = normalize_symbol(call)?;
	let [a, b, c, d] = *call.args.first_chunk()?;
	let step = call.end_step.checked_add(1)?;
	let read = |limit| if returned as i64 > 0 { returned.min(limit) } else { 0 };

	let (dst, len, kind) = match name {
		"memset" => (a, c, EffectKind::Fill((b & 0xff) as u8)),
		"bzero" | "explicit_bzero" => (a, b, EffectKind::Fill(0)),
		"calloc" => (returned, a.checked_mul(b)?, EffectKind::Fill(0)),
		"mmap" | "mmap64" => {
			if (d & MAP_ANONYMOUS) == 0 || (-4095..0).contains(&(returned as i64)) {
				return None;
			}
			(returned, b, EffectKind::Fill(0))
		}
		"memcpy" | "memmove" | "mempcpy" => (a, c, EffectKind::Copy { src: b }),
		"bcopy" => (b, c, EffectKind::Copy { src: a }),
		"strncpy" | "stpncpy" => (a, c, EffectKind::Unknown),
		"read" | "pread" | "pread64" | "readlink" => (b, read(c), EffectKind::Unknown),
		"readlinkat" => (c, read(d), EffectKind::Unknown),
		"fread" | "fread_unlocked" => (a, b.checked_mul(read(c))?, EffectKind::Unknown),
		_ => return None,
	};

	if dst == 0 || len == 0 || dst.checked_add(len).is_none() {
		return None;
	}
	if let EffectKind::Copy { src } = kind
		&& (src == 0 || src.checked_add(len).is_none()) {
		return None;
	}

	Some(MemEffect { call: call.id, step, dst, len, kind })
}

impl EffectIndex {
	pub(super) fn apply(
		&self,
		index: &TraceIndex,
		tid: u32,
		steps: Range<u64>,
		window: RangeInclusive<u64>,
		cells: &mut BTreeMap<u64, MemoryCell>,
		depth: u8,
	) -> Result<()> {
		let base = *window.start();
		let mut pending = Vec::new();
		for eff in self.between(steps).iter().rev() {
			let dst = if matches!(eff.kind, EffectKind::Invalidate(_) | EffectKind::Zeroed) {
				address::with_tag(eff.dst, address::tag(base))
			} else {
				eff.dst
			};
			let start = base.max(dst);
			let end = (*window.end()).min(dst.saturating_add(eff.len - 1));
			if start > end {
				continue;
			}
			let needed = |addr: &u64| cells.get(addr).is_none_or(|cell| cell.step < eff.step);
			let Some(lo) = (start..=end).find(needed) else { continue };
			let hi = (lo..=end).rfind(needed).unwrap();
			let mut fill = |addr: u64, byte: u8| {
				if cells.get(&addr).is_none_or(|c| c.step < eff.step) {
					cells.insert(addr, MemoryCell::inferred(base, addr, byte, eff.step, AccessKind::Write));
				}
			};
			match eff.kind {
				EffectKind::Invalidate(boundary) => {
					for address in lo..=hi {
						if cells.get(&address).is_none_or(|c| c.step < eff.step) {
							cells.insert(address, MemoryCell {
								value: None,
								confidence: crate::model::Confidence::Unknown,
								boundary: Some(boundary),
								..MemoryCell::inferred(base, address, 0, eff.step, AccessKind::Write)
							});
						}
					}
				}
				EffectKind::Zeroed => (lo..=hi).for_each(|addr| fill(addr, 0)),
				EffectKind::Fill(byte) => (lo..=hi).for_each(|addr| fill(addr, byte)),
				EffectKind::Copy { src } if depth < MAX_COPY_DEPTH => {
					let size = (hi - lo + 1) as usize;
					let source = index.memory_at_depth(tid, eff.step - 1, src + (lo - eff.dst), size, depth + 1, false)?;
					let mut known = 0;
					for cell in source {
						if let Some(value) = cell.current_value() {
							fill(lo + cell.offset as u64, value);
							known += 1;
						}
					}
					if known < size {
						pending.push(eff);
					}
				}
				_ => pending.push(eff),
			}
		}
		for eff in pending {
			for (_, cell) in cells.range_mut(eff.dst..eff.dst + eff.len) {
				if cell.step < eff.step && cell.value.is_some() {
					cell.stale = Some((eff.step, eff.call));
				}
			}
		}
		Ok(())
	}
}
