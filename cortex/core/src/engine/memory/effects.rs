use super::MemoryCell;
use crate::engine::index::TraceIndex;
use crate::error::Result;
use crate::model::{AccessKind, CallNode, Confidence};
use std::collections::BTreeMap;
use std::ops::Range;

const MAX_COPY_DEPTH: u8 = 4;
const MAP_ANONYMOUS: u64 = 0x20;

#[derive(Clone, Copy)]
enum EffectKind {
	Fill(u8),
	Copy { src: u64 },
}

#[derive(Clone, Copy)]
struct MemEffect {
	step: u64,
	dst: u64,
	len: u64,
	kind: EffectKind,
}

pub(crate) struct EffectIndex {
	effects: Vec<MemEffect>,
}

impl EffectIndex {
	pub(crate) fn build(calls: &[CallNode]) -> Self {
		let mut effects = Vec::new();
		for call in calls {
			if let Some(eff) = extract_effect(call) {
				effects.push(eff);
			}
		}
		effects.sort_unstable_by_key(|e| e.step);
		Self { effects }
	}

	pub(super) fn collect_tags(&self, steps: Range<u64>, range: &Range<u64>, tags: &mut [bool; 256]) {
		if self.effects.is_empty() || steps.is_empty() || range.is_empty() {
			return;
		}
		let lo = self.effects.partition_point(|e| e.step < steps.start);
		let hi = self.effects.partition_point(|e| e.step < steps.end);
		for eff in &self.effects[lo..hi] {
			let dst_start = super::address::untag(eff.dst);
			let dst_end = dst_start.saturating_add(eff.len);
			if dst_start < range.end && dst_end > range.start {
				tags[super::address::tag(eff.dst) as usize] = true;
			}
		}
	}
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

fn extract_effect(call: &CallNode) -> Option<MemEffect> {
	if !call.is_external {
		return None;
	}
	let returned = call.ret_val?;
	let name = normalize_symbol(call)?;
	let [a, b, c, d] = *call.args.first_chunk()?;
	let step = call.end_step.checked_add(1)?;

	let (dst, len, kind) = match name {
		"memset" => (a, c, EffectKind::Fill((b & 0xff) as u8)),
		"bzero" | "explicit_bzero" => (a, b, EffectKind::Fill(0)),
		"calloc" => (returned, a.checked_mul(b)?, EffectKind::Fill(0)),
		"mmap" | "mmap64" => {
			if (d & MAP_ANONYMOUS) == 0 || (returned as i64) <= 0 {
				return None;
			}
			(returned, b, EffectKind::Fill(0))
		}
		"memcpy" | "memmove" | "mempcpy" => (a, c, EffectKind::Copy { src: b }),
		"bcopy" => (b, c, EffectKind::Copy { src: a }),
		_ => return None,
	};

	if dst == 0 || len == 0 || dst.checked_add(len).is_none() {
		return None;
	}
	if let EffectKind::Copy { src } = kind
		&& (src == 0 || src.checked_add(len).is_none())
	{
		return None;
	}

	Some(MemEffect {
		step,
		dst,
		len,
		kind,
	})
}

fn needs_update(cells: &BTreeMap<u64, MemoryCell>, addr: u64, eff_step: u64) -> bool {
	cells
		.get(&addr)
		.is_none_or(|c| c.step < eff_step || (c.value.is_none() && !c.conflicting))
}

fn make_inferred_cell(base: u64, addr: u64, value: u8, step: u64) -> MemoryCell {
	MemoryCell {
		offset: (addr - base) as usize,
		address: addr,
		value: Some(value),
		step,
		kind: AccessKind::Write,
		confidence: Confidence::Inferred,
		access_index: 0,
		conflicting: false,
	}
}

pub(super) fn apply(
	index: &TraceIndex,
	effects: &EffectIndex,
	tid: u32,
	start: u64,
	step: u64,
	base: u64,
	size: usize,
	cells: &mut BTreeMap<u64, MemoryCell>,
	depth: u8,
) -> Result<()> {
	if depth >= MAX_COPY_DEPTH || size == 0 || effects.effects.is_empty() {
		return Ok(());
	}

	let last = base.saturating_add((size - 1) as u64);
	let lo = effects.effects.partition_point(|e| e.step < start);
	let hi = effects.effects.partition_point(|e| e.step <= step);

	for eff in effects.effects[lo..hi].iter().rev() {
		let eff_end = eff.dst + eff.len - 1;
		if eff.dst > last || eff_end < base {
			continue;
		}
		let ov_start = base.max(eff.dst);
		let ov_end = last.min(eff_end);

		match eff.kind {
			EffectKind::Fill(byte) => {
				for addr in ov_start..=ov_end {
					if needs_update(cells, addr, eff.step) {
						cells.insert(addr, make_inferred_cell(base, addr, byte, eff.step));
					}
				}
			}
			EffectKind::Copy { src } => {
				let mut cursor = ov_start;
				while cursor <= ov_end {
					if !needs_update(cells, cursor, eff.step) {
						cursor += 1;
						continue;
					}
					let run_start = cursor;
					while cursor < ov_end && needs_update(cells, cursor + 1, eff.step) {
						cursor += 1;
					}
					let run_end = cursor;
					cursor += 1;

					let run_len = (run_end - run_start + 1) as usize;
					let src_base = src.wrapping_add(run_start - eff.dst);

					if eff.step > start {
						for sc in index.memory_at_depth(tid, eff.step - 1, src_base, run_len, depth + 1)? {
							if let Some(val) = sc.value {
								let dst_addr = run_start + sc.offset as u64;
								if needs_update(cells, dst_addr, eff.step) {
									cells.insert(
										dst_addr,
										make_inferred_cell(base, dst_addr, val, eff.step),
									);
								}
							}
						}
					}

					for off in 0..run_len {
						let dst_addr = run_start + off as u64;
						if needs_update(cells, dst_addr, eff.step)
							&& let Some(val) = index.static_byte(src_base.wrapping_add(off as u64))
						{
							cells.insert(
								dst_addr,
								make_inferred_cell(base, dst_addr, val, eff.step),
							);
						}
					}
				}
			}
		}
	}

	Ok(())
}
