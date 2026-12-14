use super::MemoryCell;
use crate::engine::index::{Thread, TraceIndex};
use crate::error::Result;
use crate::model::{AccessKind, CallNode};
use std::collections::BTreeMap;
use std::ops::{Range, RangeInclusive};

const MAX_COPY_DEPTH: u8 = 4;
const MAP_ANONYMOUS: u64 = 0x20;

#[derive(Clone, Copy)]
enum EffectKind {
	Fill(u8),
	Copy { src: u64 },
	Unknown,
}

#[derive(Clone, Copy)]
struct MemEffect {
	call: u32,
	step: u64,
	dst: u64,
	len: u64,
	kind: EffectKind,
}

pub(crate) struct EffectIndex {
	effects: Vec<MemEffect>,
}

impl Thread {
	pub(super) fn effects(&self, calls: &[CallNode]) -> &EffectIndex {
		self.effects.get_or_init(|| {
			let mut effects: Vec<_> = calls.iter().filter_map(|call| {
				let effect = extract_effect(call)?;
				let next = self.segments.partition_point(|&start| start <= call.start_step);
				(effect.step < self.segments.get(next).copied().unwrap_or(self.count)).then_some(effect)
			}).collect();
			effects.sort_unstable_by_key(|e| (e.step, e.call));
			EffectIndex { effects }
		})
	}
}

impl EffectIndex {
	fn between(&self, steps: Range<u64>) -> &[MemEffect] {
		let lo = self.effects.partition_point(|e| e.step < steps.start);
		let hi = self.effects.partition_point(|e| e.step < steps.end);
		&self.effects[lo..hi]
	}

	pub(super) fn next_page(&self, steps: Range<u64>, cursor: u64) -> Option<u64> {
		self.between(steps).iter()
			.filter(|e| !matches!(e.kind, EffectKind::Unknown) && cursor < e.dst + e.len)
			.map(|e| cursor.max(e.dst / super::WINDOW * super::WINDOW))
			.min()
	}

	pub(super) fn collect_tags(&self, steps: Range<u64>, range: &Range<u64>, tags: &mut [bool; 256]) {
		for eff in self.between(steps) {
			let dst_start = super::address::untag(eff.dst);
			let dst_end = dst_start.saturating_add(eff.len);
			if dst_start < range.end && dst_end > range.start {
				tags[super::address::tag(eff.dst) as usize] = true;
			}
		}
	}
}

pub fn external_write(call: &CallNode) -> Option<Range<u64>> {
	let e = extract_effect(call)?;
	Some(e.dst..e.dst + e.len)
}

fn normalize_symbol(call: &CallNode) -> Option<&str> {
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

fn extract_effect(call: &CallNode) -> Option<MemEffect> {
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
			if (d & MAP_ANONYMOUS) == 0 || returned == u64::MAX {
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
			let start = base.max(eff.dst);
			let end = (*window.end()).min(eff.dst + eff.len - 1);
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
				EffectKind::Fill(byte) => {
					for addr in lo..=hi {
						fill(addr, byte);
					}
				}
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
