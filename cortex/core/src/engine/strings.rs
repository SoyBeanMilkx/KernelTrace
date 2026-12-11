use std::sync::atomic::{AtomicBool, Ordering};

use rayon::prelude::*;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use super::index::{TRACE_PAGE_SIZE, Workspace};
use crate::error::{CortexError, Result};
use crate::model::MemAccess;

#[derive(Clone, Serialize, Deserialize)]
pub struct TraceString {
	pub tid: u32,
	pub step: u64,
	pub address: u64,
	pub text: Box<str>,
}

#[derive(Default)]
pub(super) struct StringFilter(std::sync::Mutex<(String, Vec<usize>)>);

impl StringFilter {
	pub fn page<'a, T>(&self, rows: &'a [T], query: &str, start: usize, count: usize, text: impl Fn(&T) -> &str) -> (usize, Vec<&'a T>) {
		if query.is_empty() {
			return (rows.len(), rows.iter().skip(start).take(count).collect());
		}
		let mut filter = self.0.lock().unwrap();
		if filter.0 != query {
			filter.1 = rows.iter().enumerate().filter_map(|(i, row)| text(row).contains(query).then_some(i)).collect();
			filter.0 = query.to_owned();
		}
		(filter.1.len(), filter.1.iter().skip(start).take(count).map(|&i| &rows[i]).collect())
	}
}

pub(super) fn printable_strings(bytes: &[u8]) -> impl Iterator<Item = (usize, &str)> {
	bytes.utf8_chunks().flat_map(|chunk| chunk.valid().split(char::is_control))
		.filter(|text| text.len() >= 4 && text.chars().nth(3).is_some())
		.map(|text| (text.as_ptr() as usize - bytes.as_ptr() as usize, text))
}

#[derive(Default)]
pub(super) struct Collector {
	pages: FxHashMap<u64, Box<Page>>,
	found: FxHashMap<(u64, Box<str>), u64>,
	scratch: Vec<u8>,
}

struct Page {
	bytes: [u8; 64],
	changed: [u64; 64],
}

impl Collector {
	fn byte(&self, addr: u64) -> u8 {
		self.pages
			.get(&(addr >> 6))
			.map_or(0, |p| p.bytes[(addr & 63) as usize])
	}

	fn capture(&mut self, addr: u64) -> u64 {
		let mut start = addr;
		while start > 0 && self.byte(start - 1) != 0 {
			start -= 1;
		}
		self.scratch.clear();
		let mut pos = start;
		while let Some(page) = self.pages.get(&(pos >> 6)) {
			let i = (pos & 63) as usize;
			let bytes = &page.bytes[i..];
			let n = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
			self.scratch.extend_from_slice(&bytes[..n]);

			if n < bytes.len() || pos.checked_add(n as u64).is_none() {
				break;
			}
			pos += n as u64;
		}
		for (offset, text) in printable_strings(&self.scratch) {
			let at = start + offset as u64;
			self.found.entry((at, text.into())).or_insert_with(|| {
				let mut step = 0;
				let mut read = 0;
				while read < text.len() {
					let addr = at + read as u64;
					let i = (addr & 63) as usize;
					let n = (text.len() - read).min(64 - i);
					let changes = &self.pages[&(addr >> 6)].changed[i..i + n];
					step = step.max(*changes.iter().max().unwrap());
					read += n;
				}
				step
			});
		}
		start.saturating_add(self.scratch.len() as u64 - 1)
	}

	pub fn observe(&mut self, step: u64, access: &MemAccess) {
		let mut bytes = access.value.to_le_bytes();
		let bytes = &mut bytes[..access.size as usize];
		for b in &mut *bytes {
			if *b < 32 || *b == 127 || *b > 244 {
				*b = 0;
			}
		}
		let mut skip_through = None;
		for (j, &b) in bytes.iter().enumerate() {
			let at = access.addr.wrapping_add(j as u64);
			if skip_through.is_some_and(|end| at <= end && at >= access.addr) {
				continue;
			}
			let old = self.byte(at);
			if old != 0 && old != b {
				skip_through = Some(self.capture(at));
			}
		}
		let mut addr = access.addr;
		let mut input = &bytes[..];
		while !input.is_empty() {
			let i = (addr & 63) as usize;
			let n = input.len().min(64 - i);
			let key = addr >> 6;
			let page = if input[..n].iter().any(|&b| b != 0) {
				Some(self.pages.entry(key).or_insert_with(|| {
					Box::new(Page {
						bytes: [0; 64],
						changed: [0; 64],
					})
				}))
			} else {
				self.pages.get_mut(&key)
			};
			if let Some(p) = page {
				for (j, &b) in input[..n].iter().enumerate() {
					if p.bytes[i + j] != b {
						p.bytes[i + j] = b;
						p.changed[i + j] = step;
					}
				}
			}
			input = &input[n..];
			addr = addr.wrapping_add(n as u64);
		}
	}

	pub fn finish(mut self, tid: u32, out: &mut Vec<TraceString>) {
		let mut keys: Vec<_> = self.pages.keys().copied().collect();
		keys.sort_unstable();
		let mut skip_through = None;
		for page in keys {
			let base = page << 6;
			for i in 0..64 {
				let at = base + i;
				if skip_through.is_some_and(|end| at <= end) {
					continue;
				}
				if self.pages[&page].bytes[i as usize] != 0 {
					skip_through = Some(self.capture(at));
				}
			}
		}
		out.extend(
			self.found
				.into_iter()
				.map(|((address, text), step)| TraceString {
					tid,
					step,
					address,
					text,
				}),
		);
	}
}

pub(super) fn sort(rows: &mut [TraceString]) {
	rows.sort_unstable_by(|a, b| {
		(a.tid, a.address, a.step, &a.text).cmp(&(b.tid, b.address, b.step, &b.text))
	});
}

pub(super) fn recover(data: &Workspace, cancelled: &AtomicBool) -> Result<Vec<TraceString>> {
	let mut result = Vec::new();
	for (&tid, thread) in &data.threads {
		let mut collector = Collector::default();
		for (batch, blocks) in thread.blocks.chunks(32).enumerate() {
			if cancelled.load(Ordering::Relaxed) {
				return Err(CortexError::InvalidArg("trace closed".into()));
			}
			let observations = blocks
				.par_iter()
				.map(|block| -> Result<Vec<_>> {
					let mut accesses = Vec::new();
					if !block.categories[1].is_empty() {
						for (i, row) in block
							.read(&data.backing, &data.assembly)?
							.into_iter()
							.enumerate()
						{
							accesses.extend(row.mem.into_iter().map(|m| (i, m)));
						}
					}
					Ok(accesses)
				})
				.collect::<Result<Vec<_>>>()?;
			for (b, accesses) in observations.into_iter().enumerate() {
				let first = ((batch * 32 + b) * TRACE_PAGE_SIZE) as u64;
				for (i, m) in accesses {
					collector.observe(first + i as u64, &m);
				}
			}
		}
		collector.finish(tid, &mut result);
	}
	sort(&mut result);
	Ok(result)
}
