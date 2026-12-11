use std::cmp::{Ordering, Reverse};
use std::collections::{BinaryHeap, VecDeque};

use crate::error::Result;
use crate::format::RawRecord;

struct OrderedRecord<T> {
	timestamp: u64,
	seq: u64,
	record: T,
}

impl<T> PartialEq for OrderedRecord<T> {
	fn eq(&self, other: &Self) -> bool {
		self.timestamp == other.timestamp && self.seq == other.seq
	}
}

impl<T> Eq for OrderedRecord<T> {}

impl<T> PartialOrd for OrderedRecord<T> {
	fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

impl<T> Ord for OrderedRecord<T> {
	fn cmp(&self, other: &Self) -> Ordering {
		self.timestamp
			.cmp(&other.timestamp)
			.then_with(|| self.seq.cmp(&other.seq))
	}
}

struct ThreadQueue<T> {
	ordered: VecDeque<OrderedRecord<T>>,
	early: BinaryHeap<Reverse<OrderedRecord<T>>>,
}

impl<T> ThreadQueue<T> {
	fn push(&mut self, item: OrderedRecord<T>, window: usize) -> Option<OrderedRecord<T>> {
		if self.ordered.back().is_none_or(|last| *last <= item) {
			self.ordered.push_back(item);
		} else {
			self.early.push(Reverse(item));
		}
		if self.ordered.len() + self.early.len() > window {
			self.pop()
		} else {
			None
		}
	}

	fn pop(&mut self) -> Option<OrderedRecord<T>> {
		if self
			.early
			.peek()
			.is_some_and(|early| self.ordered.front().is_none_or(|first| early.0 < *first))
		{
			self.early.pop().map(|item| item.0)
		} else {
			self.ordered.pop_front()
		}
	}
}

pub struct ReorderQueue<T = RawRecord> {
	window: usize,
	seq: u64,
	threads: rustc_hash::FxHashMap<u32, ThreadQueue<T>>,
}

impl ReorderQueue {
	pub fn push<F>(&mut self, record: RawRecord, emit: &mut F) -> Result<bool>
	where
		F: FnMut(RawRecord) -> Result<bool>,
	{
		self.push_keyed(record.tid, record.timestamp, record, emit)
	}
}

impl<T> ReorderQueue<T> {
	pub(super) fn push_keyed<F: FnMut(T) -> Result<bool>>(
		&mut self,
		tid: u32,
		timestamp: u64,
		record: T,
		emit: &mut F,
	) -> Result<bool> {
		let seq = self.seq;
		self.seq += 1;
		let queue = self.threads.entry(tid).or_insert_with(|| ThreadQueue {
			ordered: VecDeque::new(),
			early: BinaryHeap::new(),
		});
		match queue.push(
			OrderedRecord {
				timestamp,
				seq,
				record,
			},
			self.window,
		) {
			Some(item) => emit(item.record),
			None => Ok(true),
		}
	}

	pub fn new(window: usize) -> Self {
		Self {
			window: window.max(1),
			seq: 0,
			threads: Default::default(),
		}
	}

	pub fn finish<F>(&mut self, emit: &mut F) -> Result<bool>
	where
		F: FnMut(T) -> Result<bool>,
	{
		let mut tids: Vec<u32> = self.threads.keys().copied().collect();
		tids.sort_unstable();
		for tid in tids {
			if let Some(mut queue) = self.threads.remove(&tid) {
				while let Some(item) = queue.pop() {
					if !emit(item.record)? {
						return Ok(false);
					}
				}
			}
		}
		Ok(true)
	}
}
