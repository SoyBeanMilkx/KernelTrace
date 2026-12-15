use super::filter_cache::Scratch;
use super::filter_columns::Query;
use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::model::TraceStep;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};

pub(super) fn mask(first: u64, start: u64, end: u64) -> u64 {
	let left = start.saturating_sub(first).min(64) as u32;
	let right = end.saturating_sub(first).min(64) as u32;
	u64::MAX.checked_shl(left).unwrap_or(0) & u64::MAX.checked_shr(64 - right).unwrap_or(0)
}

#[derive(Clone)]
struct Matches {
	block: usize,
	first: u64,
	bits: Vec<u64>,
}

#[derive(Clone)]
pub struct TraceFilter {
	tid: u32,
	pub count: u64,
	matches: Arc<RwLock<Vec<Matches>>>,
}

impl TraceFilter {
	pub fn position(&self, step: u64) -> Option<u64> {
		let block = usize::try_from(step / TRACE_PAGE_SIZE as u64).ok()?;
		let matches = self.matches.read().unwrap();
		let index = matches
			.binary_search_by_key(&block, |entry| entry.block)
			.ok()?;
		let entry = &matches[index];
		if entry.first >= self.count {
			return None;
		}
		let offset = step as usize % TRACE_PAGE_SIZE;
		let word = *entry.bits.get(offset / 64)?;
		let bit = 1u64 << (offset % 64);
		if word & bit == 0 {
			return None;
		}
		Some(
			entry.first
				+ entry.bits[..offset / 64]
					.iter()
					.map(|w| u64::from(w.count_ones()))
					.sum::<u64>()
				+ u64::from((word & (bit - 1)).count_ones()),
		)
	}
}

impl TraceIndex {
	pub fn filter(
		&self,
		tid: u32,
		kind: &str,
		text: &str,
		range: std::ops::Range<u64>,
		call: Option<u32>,
		cancelled: impl Fn() -> bool,
	) -> Result<TraceFilter> {
		self.filter_with_progress(tid, kind, text, range, call, |_, _, _| cancelled())
	}

	pub fn filter_with_progress(
		&self,
		tid: u32,
		kind: &str,
		text: &str,
		range: std::ops::Range<u64>,
		call: Option<u32>,
		mut cancelled: impl FnMut(u64, u64, &TraceFilter) -> bool,
	) -> Result<TraceFilter> {
		let data = self.workspace()?;
		let mut view = TraceFilter {
			tid,
			count: 0,
			matches: Default::default(),
		};
		let Some(thread) = data.threads.get(&tid) else {
			return Ok(view);
		};
		let (mut start, mut end) = (range.start, range.end.min(thread.count));
		if let Some(id) = call {
			let node = data
				.calls
				.nodes(tid)
				.get(id as usize)
				.ok_or_else(|| CortexError::InvalidArg("Unknown call".into()))?;
			start = start.max(node.body_start());
			end = end.min(node.end_step + 1);
		}
		let mut children = data
			.calls
			.nodes(tid)
			.iter()
			.skip(call.map_or(0, |id| id as usize + 1))
			.take_while(|n| n.start_step < end)
			.filter(|n| n.parent_id == call && n.start_step < n.end_step)
			.peekable();
		let category = match kind {
			"all" => None,
			"calls" => Some(0),
			"mem" => Some(1),
			"svc" => Some(2),
			"events" => Some(3),
			_ => return Err(CortexError::InvalidArg("unknown trace filter".into())),
		};
		let query = text.trim().to_lowercase();
		let module = self.session_info().module_base;
		let total = end.saturating_sub(start);
		let cache = self.search.get().filter(|_| total > TRACE_PAGE_SIZE as u64);
		let query = (!query.is_empty()).then(|| {
			let mut q = Query::new(&query, module);
			if cache.is_some() {
				q.prepare(data, tid, start, end);
			}
			q
		});
		let mut scratch = Scratch::default();
		for (block_id, block) in thread
			.blocks
			.iter()
			.enumerate()
			.skip(start as usize / TRACE_PAGE_SIZE)
		{
			let base = (block_id * TRACE_PAGE_SIZE) as u64;
			if base >= end {
				break;
			}
			if self.cancelled.load(Ordering::Relaxed) || cancelled(base.saturating_sub(start), total, &view) {
				return Err(CortexError::InvalidArg("search cancelled".into()));
			}
			if call.is_some() {
				while children.next_if(|c| c.end_step < base).is_some() {}
				if children
					.peek()
					.is_some_and(|c| c.start_step < base && c.end_step >= base + block.count as u64 - 1)
				{
					continue;
				}
			}
			let mut bits = match category {
				Some(1) => thread.memory_bits(data, block_id)?.to_vec(),
				Some(i) => block.categories[i].clone(),
				None => vec![u64::MAX; block.count.div_ceil(64)],
			};
			if bits.is_empty() {
				continue;
			}
			for (word, value) in bits.iter_mut().enumerate() {
				let first = base + (word * 64) as u64;
				*value &= mask(first, start, end.min(base + block.count as u64));
				if call.is_none() || *value == 0 {
					continue;
				}
				while let Some(child) = children.peek().filter(|c| c.body_start() < first + 64) {
					*value &= !mask(first, child.body_start(), child.end_step + 1);
					if child.end_step >= first + 64 {
						break;
					}
					children.next();
				}
			}
			if let Some(query) = &query
				&& bits.iter().any(|&word| word != 0)
				&& cache.and_then(|c| c.scan(block, base, query, &mut bits, &mut scratch)).is_none()
			{
				let rows = block.read(&data.backing, &data.assembly)?;
				if let Some(cache) = cache {
					cache.populate(block, &rows, module);
				}
				for (i, row) in rows.iter().enumerate() {
					let Some(word) = bits.get_mut(i / 64) else { break };
					let bit = 1u64 << (i % 64);
					if *word & bit != 0 && !query.matches(data, tid, row, base + i as u64) {
						*word &= !bit;
					}
				}
			}
			let count = bits.iter().map(|w| w.count_ones() as u64).sum::<u64>();
			if count != 0 {
				view.matches.write().unwrap().push(Matches {
					block: block_id,
					first: view.count,
					bits,
				});
				view.count += count;
			}
		}
		Ok(view)
	}

	pub fn rows(
		&self,
		tid: u32,
		start: u64,
		count: usize,
		filter: Option<&TraceFilter>,
	) -> Result<Vec<TraceStep>> {
		let mut rows = Vec::new();
		if count == 0 {
			return Ok(rows);
		}
		if let Some(view) = filter {
			if tid != view.tid || start >= view.count {
				return Ok(rows);
			}
			let entries = {
				let matches = view.matches.read().unwrap();
				let end = start.saturating_add(count as u64).min(view.count);
				let first = matches.partition_point(|m| m.first <= start) - 1;
				let last = matches.partition_point(|m| m.first < end);
				matches[first..last].to_vec()
			};
			for entry in entries {
				let mut ordinal = entry.first;
				let block = self.steps(tid, entry.block)?;
				for (i, row) in block.into_iter().enumerate() {
					if entry.bits.get(i / 64).is_some_and(|w| *w & (1 << (i % 64)) != 0) {
						if ordinal >= start {
							rows.push(row);
						}
						if rows.len() == count {
							return Ok(rows);
						}
						ordinal += 1;
					}
				}
			}
		} else {
			let mut step = start as usize;
			while rows.len() < count {
				let block = self.steps(tid, step / TRACE_PAGE_SIZE)?;
				let offset = step % TRACE_PAGE_SIZE;
				if offset >= block.len() {
					break;
				}
				let take = (count - rows.len()).min(block.len() - offset);
				rows.extend(block.into_iter().skip(offset).take(take));
				step += take;
			}
		}
		Ok(rows)
	}
}
