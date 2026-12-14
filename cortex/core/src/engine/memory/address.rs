use crate::engine::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::CortexError;
use std::ops::Range;

pub const MASK: u64 = 0x00ff_ffff_ffff_ffff;

pub const fn tag(address: u64) -> u8 {
	(address >> 56) as u8
}

pub const fn untag(address: u64) -> u64 {
	address & MASK
}

pub const fn with_tag(address: u64, tag: u8) -> u64 {
	untag(address) | ((tag as u64) << 56)
}

#[derive(Clone)]
pub enum Resolution {
	Exact,
	Tbi(u8),
	Ambiguous(Vec<u8>),
	None,
}

impl Resolution {
	pub fn observed(&self, address: u64) -> Option<u64> {
		match self {
			Self::Exact => Some(address),
			Self::Tbi(value) => Some(with_tag(address, *value)),
			_ => None,
		}
	}
}

pub fn resolve<E: From<CortexError>>(
	index: &TraceIndex,
	tid: u32,
	step: u64,
	before: bool,
	range: Range<u64>,
	check: impl Fn() -> Result<(), E>,
) -> Result<Resolution, E> {
	if tag(range.end.saturating_sub(1)) != 0 {
		return Ok(Resolution::Exact);
	}
	let data = index.workspace()?;
	let thread = data.threads.get(&tid).ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
	if step >= thread.count || range.is_empty() {
		return Ok(Resolution::None);
	}
	let start = thread.segment_start(step);
	let steps = start..step + u64::from(!before);
	if steps.is_empty() {
		return Ok(Resolution::None);
	}
	let mut tags = [false; 256];
	let width = TRACE_PAGE_SIZE as u64;
	let full = steps.start.div_ceil(width) as usize..(steps.end / width) as usize;
	let first = (steps.start / width) as usize;
	let last = ((steps.end - 1) / width) as usize;
	for id in [Some(first), (last != first).then_some(last)].into_iter().flatten() {
		if full.contains(&id) {
			continue;
		}
		check()?;
		let base = id as u64 * width;
		let block = &thread.blocks[id];
		for (i, row) in block.read(&data.backing, &data.assembly)?.into_iter().enumerate() {
			if !steps.contains(&(base + i as u64)) {
				continue;
			}
			for access in row.mem {
				for offset in 0..access.size {
					let va = access.addr.wrapping_add(u64::from(offset));
					if range.contains(&untag(va)) {
						tags[tag(va) as usize] = true;
					}
				}
			}
		}
		if tags[0] {
			return Ok(Resolution::Exact);
		}
	}
	let memory = if full.is_empty() { &thread.memory } else { thread.history(data)? };
	let lo = range.start >> 4;
	let hi = (range.end - 1) >> 4;
	let touched = |region: u64, history: &[(usize, u16)]| -> Result<bool, E> {
		let low = if region == lo { range.start & 15 } else { 0 };
		let high = if region == hi { (range.end - 1) & 15 } else { 15 };
		let mask = (u16::MAX << low) & (u16::MAX >> (15 - high));
		let start = history.partition_point(|&(id, _)| id < full.start);
		let end = history.partition_point(|&(id, _)| id < full.end);
		for chunk in history[start..end].chunks(4096) {
			check()?;
			if chunk.iter().any(|&(_, bits)| bits & mask != 0) {
				return Ok(true);
			}
		}
		Ok(false)
	};
	if !full.is_empty() && (hi - lo + 1) * 256 <= memory.len() as u64 {
		for (value, found) in tags.iter_mut().enumerate() {
			if *found {
				continue;
			}
			for region in lo..=hi {
				if region.is_multiple_of(1024) {
					check()?;
				}
				let key = with_tag(region << 4, value as u8) >> 4;
				if let Some(history) = memory.get(&key)
					&& touched(region, history)? {
					if value == 0 {
						return Ok(Resolution::Exact);
					}
					*found = true;
					break;
				}
			}
		}
	} else if !full.is_empty() {
		for (i, (&key, history)) in memory.iter().enumerate() {
			if i.is_multiple_of(4096) {
				check()?;
			}
			let value = tag(key << 4) as usize;
			let region = untag(key << 4) >> 4;
			if !tags[value] && (lo..=hi).contains(&region) && touched(region, history)? {
				if value == 0 {
					return Ok(Resolution::Exact);
				}
				tags[value] = true;
			}
		}
	}
	thread.effects(data.calls.nodes(tid)).collect_tags(start..step + 1, &range, &mut tags);
	if tags[0] {
		return Ok(Resolution::Exact);
	}
	let values: Vec<_> = (1..=u8::MAX).filter(|&v| tags[v as usize]).collect();
	Ok(match values.as_slice() {
		[] => Resolution::None,
		[tag] => Resolution::Tbi(*tag),
		_ => Resolution::Ambiguous(values),
	})
}
