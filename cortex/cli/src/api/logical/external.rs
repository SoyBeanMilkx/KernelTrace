use super::*;
use cortex_core::engine::memory::{address, external_write};
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::api) struct Boundaries {
	key: String,
	hits: BTreeMap<(u32, u64), Vec<u32>>,
}

impl Boundaries {
	pub(super) fn prepare(&mut self, index: &TraceIndex, q: &Query, ranges: &[Window]) -> Result<()> {
		if self.key == q.key {
			return Ok(());
		}
		self.key.clear();
		self.hits.clear();
		let Some(start) = q.u("address").filter(|_| q.s("access") == Some("write") && !q.flag("observed_only")) else {
			return Ok(());
		};
		let end = start + q.u("length").unwrap_or(1);
		let fold = q.fold_address();
		for range in ranges {
			let calls = index.nodes(range.tid)?;
			let segments = index.segments(range.tid)?;
			let lo = calls.partition_point(|n| n.start_step < range.start.saturating_sub(1));
			let hi = calls.partition_point(|n| n.start_step < range.end.saturating_sub(1));
			let parents = std::iter::successors(calls[..lo].last(), |n| calls.get(n.parent_id? as usize));
			for (i, call) in calls[lo..hi].iter().chain(parents).enumerate() {
				if i.is_multiple_of(4096) {
					q.check()?;
				}
				let Some(bytes) = external_write(call) else { continue };
				let va = if fold { address::untag(bytes.start) } else { bytes.start };
				if va >= end || va + (bytes.end - bytes.start) <= start {
					continue;
				}
				let Some(step) = call.end_step.checked_add(1) else { continue };
				if (range.start..range.end).contains(&step)
					&& !segments.get(segments.partition_point(|&s| s <= call.start_step)).is_some_and(|&s| s <= step) {
					self.hits.entry((range.tid, step)).or_default().push(call.id);
				}
			}
		}
		for calls in self.hits.values_mut() {
			calls.sort_unstable();
		}
		self.key.clone_from(&q.key);
		Ok(())
	}

	pub(super) fn intersects(&self, tid: u32, block: usize) -> bool {
		let start = (block * TRACE_PAGE_SIZE) as u64;
		self.hits.range((tid, start)..(tid, start + TRACE_PAGE_SIZE as u64)).next().is_some()
	}

	pub(super) fn at(&self, row: &TraceStep) -> &[u32] {
		self.hits.get(&(row.tid, row.step)).map_or(&[], Vec::as_slice)
	}
}

pub(super) fn describe(index: &TraceIndex, tid: u32, id: u32) -> Result<Value> {
	let call = node(index, tid, id)?;
	let range = external_write(call).ok_or_else(|| error("CORRUPT_INPUT", "Missing write boundary"))?;
	Ok(json!({"call_id":id,"function":call.name,"address":hex(range.start),"byte_len":(range.end-range.start).to_string()}))
}
