use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, HashMap};

use crate::error::Result;
use crate::format::RawRecord;

struct OrderedRecord {
	timestamp: u64,
	seq: u64,
	record: RawRecord,
}

impl PartialEq for OrderedRecord {
	fn eq(&self, other: &Self) -> bool {
		self.timestamp == other.timestamp && self.seq == other.seq
	}
}

impl Eq for OrderedRecord {}

impl PartialOrd for OrderedRecord {
	fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

impl Ord for OrderedRecord {
	fn cmp(&self, other: &Self) -> Ordering {
		self.timestamp
			.cmp(&other.timestamp)
			.then_with(|| self.seq.cmp(&other.seq))
	}
}

pub struct ReorderQueue {
	window: usize,
	seq: u64,
	heaps: HashMap<u32, BinaryHeap<Reverse<OrderedRecord>>>,
}

impl ReorderQueue {
	pub fn new(window: usize) -> Self {
		Self {
			window: window.max(1),
			seq: 0,
			heaps: HashMap::new(),
		}
	}

	pub fn push<F>(&mut self, record: RawRecord, emit: &mut F) -> Result<bool>
	where
		F: FnMut(RawRecord) -> Result<bool>,
	{
		let tid = record.tid;
		let seq = self.seq;
		self.seq += 1;

		let heap = self.heaps.entry(tid).or_default();
		heap.push(Reverse(OrderedRecord {
			timestamp: record.timestamp,
			seq,
			record,
		}));

		if heap.len() > self.window {
			if let Some(Reverse(oldest)) = heap.pop() {
				return emit(oldest.record);
			}
		}
		Ok(true)
	}

	pub fn finish<F>(&mut self, emit: &mut F) -> Result<bool>
	where
		F: FnMut(RawRecord) -> Result<bool>,
	{
		let mut tids: Vec<u32> = self.heaps.keys().copied().collect();
		tids.sort_unstable();
		for tid in tids {
			if let Some(mut heap) = self.heaps.remove(&tid) {
				while let Some(Reverse(item)) = heap.pop() {
					if !emit(item.record)? {
						return Ok(false);
					}
				}
			}
		}
		Ok(true)
	}
}
