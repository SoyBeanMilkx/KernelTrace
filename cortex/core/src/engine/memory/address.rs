use crate::engine::index::{TRACE_PAGE_SIZE, Thread, TraceIndex, Workspace};
use crate::engine::parsed::ParsedRow;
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
	fn from_tags(tags: &[bool; 256]) -> Self {
		if tags[0] {
			return Self::Exact;
		}
		let values: Vec<_> = (1..=u8::MAX).filter(|&v| tags[v as usize]).collect();
		match values.as_slice() {
			[] => Self::None,
			[tag] => Self::Tbi(*tag),
			_ => Self::Ambiguous(values),
		}
	}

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
	let end = step + u64::from(!before);
	if start == end {
		return Ok(Resolution::None);
	}
	let mut tags = [false; 256];
	let ranges = thread.effects(data, tid)?.tag_ranges(start..step + 1, range, &mut tags);
	let mut pages = std::array::from_fn(|_| (usize::MAX, Vec::new()));
	for (part, since) in ranges {
		if since < end {
			collect_observed(data, thread, since..end, part, &mut tags, &mut pages, &check)?;
		}
		if tags[0] {
			break;
		}
	}
	Ok(Resolution::from_tags(&tags))
}

fn collect_observed<E: From<CortexError>>(
	data: &Workspace,
	thread: &Thread,
	steps: Range<u64>,
	range: Range<u64>,
	tags: &mut [bool; 256],
	pages: &mut [(usize, Vec<ParsedRow>); 2],
	check: &impl Fn() -> Result<(), E>,
) -> Result<(), E> {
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
		let page = &mut pages[usize::from(id == last)];
		if page.0 != id {
			*page = (id, thread.blocks[id].read(&data.backing, &data.assembly)?);
		}
		for (i, row) in page.1.iter().enumerate() {
			if !steps.contains(&(base + i as u64)) {
				continue;
			}
			for access in &row.mem {
				for offset in 0..access.size {
					let va = access.addr.wrapping_add(u64::from(offset));
					if range.contains(&untag(va)) {
						tags[tag(va) as usize] = true;
					}
				}
			}
		}
		if tags[0] {
			return Ok(());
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
					*found = true;
					if value == 0 {
						return Ok(());
					}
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
				tags[value] = true;
				if value == 0 {
					return Ok(());
				}
			}
		}
	}
	Ok(())
}
