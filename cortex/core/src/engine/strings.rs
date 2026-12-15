use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::model::{AccessKind, Confidence, MemAccess};

#[derive(Clone, Serialize, Deserialize)]
pub struct TraceString {
	pub tid: u32,
	#[serde(skip)]
	pub invocation_id: u32,
	pub step: u64,
	pub address: u64,
	pub text: Box<str>,
	pub history: History,
}

#[derive(Default)]
pub(super) struct StringFilter(std::sync::Mutex<Matches>);

#[derive(Clone, Copy, PartialEq)]
pub(super) struct StringScope {
	pub tid: u32,
	pub range: [u64; 2],
	pub call: Option<u32>,
}

#[derive(Default)]
struct Matches {
	query: String,
	scope: Option<StringScope>,
	indices: Vec<usize>,
}

impl StringFilter {
	pub fn page<'a, T>(
		&self,
		rows: &'a [T],
		scope: Option<StringScope>,
		query: &str,
		start: usize,
		count: usize,
		mut matches: impl FnMut(&T) -> bool,
	) -> (usize, Vec<&'a T>) {
		if query.is_empty() && scope.is_none_or(|s| s.call.is_none()) {
			return (rows.len(), rows.iter().skip(start).take(count).collect());
		}
		let mut filter = self.0.lock().unwrap();
		if filter.query != query || filter.scope != scope {
			filter.indices = rows
				.iter()
				.enumerate()
				.filter_map(|(i, row)| matches(row).then_some(i))
				.collect();
			filter.query = query.to_owned();
			filter.scope = scope;
		}
		(
			filter.indices.len(),
			filter
				.indices
				.iter()
				.skip(start)
				.take(count)
				.map(|&i| &rows[i])
				.collect(),
		)
	}
}

pub fn printable_strings(bytes: &[u8]) -> impl Iterator<Item = (usize, &str)> {
	bytes
		.utf8_chunks()
		.flat_map(|chunk| chunk.valid().split(char::is_control))
		.filter(|text| text.len() >= 4 && text.chars().nth(3).is_some())
		.map(|text| (text.as_ptr() as usize - bytes.as_ptr() as usize, text))
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct History {
	pub occurrences: u64,
	pub last_step: u64,
	pub until: Option<u64>,
	pub confidence: Confidence,
}

type StringKey = ((u32, u64), u64, Box<str>);

#[derive(Default)]
pub(super) struct Collector {
	pages: FxHashMap<u64, Box<Page>>,
	invocation: (u32, u64),
	found: FxHashMap<StringKey, (u64, History)>,
	scratch: Vec<u8>,
}

struct Page {
	bytes: [u8; 64],
	changed: [u64; 64],
	snapshots: u64,
}

impl Collector {
	fn byte(&self, addr: u64) -> u8 {
		self.pages
			.get(&(addr >> 6))
			.map_or(0, |p| p.bytes[(addr & 63) as usize])
	}

	fn capture(&mut self, addr: u64, until: Option<u64>) -> u64 {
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
			let mut oldest = u64::MAX;
			let mut latest = 0;
			let mut snapshots = true;
			for addr in at..at.saturating_add(text.len() as u64) {
				let page = &self.pages[&(addr >> 6)];
				let i = (addr & 63) as usize;
				oldest = oldest.min(page.changed[i]);
				latest = latest.max(page.changed[i]);
				snapshots &= page.snapshots & (1 << i) != 0;
			}
			if until == Some(latest) {
				continue;
			}
			let confidence = if oldest != latest {
				Confidence::Inferred
			} else if snapshots {
				Confidence::Observed
			} else {
				Confidence::Derived
			};
			let (_, history) = self.found.entry((self.invocation, at, text.into())).or_insert((
				latest,
				History {
					occurrences: 1,
					last_step: latest,
					until,
					confidence,
				},
			));
			if latest > history.last_step {
				history.occurrences += 1;
				history.last_step = latest;
				if history.confidence != confidence {
					history.confidence = Confidence::Inferred;
				}
			}
			history.until = until;
		}
		start.saturating_add(self.scratch.len() as u64 - 1)
	}

	pub fn observe(&mut self, step: u64, access: &MemAccess) {
		if access.kind == AccessKind::Read && access.value.is_none() {
			return;
		}
		let mut bytes = access.value.map_or([0; 8], u64::to_le_bytes);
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
				skip_through = Some(self.capture(at, Some(step)));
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
						snapshots: 0,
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
						let mask = 1 << (i + j);
						if access.kind == AccessKind::Snapshot {
							p.snapshots |= mask;
						} else {
							p.snapshots &= !mask;
						}
					}
				}
			}
			input = &input[n..];
			addr = addr.wrapping_add(n as u64);
		}
	}

	pub fn boundary(&mut self, step: u64, invocation: u32) {
		self.flush(Some(step));
		if self.invocation.0 != invocation {
			self.invocation = (invocation, step);
		}
		self.pages.clear();
	}

	fn flush(&mut self, until: Option<u64>) {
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
					skip_through = Some(self.capture(at, until));
				}
			}
		}
	}

	pub fn finish(mut self, tid: u32, out: &mut Vec<TraceString>) {
		self.flush(None);
		out.extend(
			self.found
				.into_iter()
				.map(|(((invocation_id, _), address, text), (step, history))| TraceString {
					invocation_id,
					history,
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
		(a.tid, a.step, a.address, &a.text)
			.cmp(&(b.tid, b.step, b.address, &b.text))
	});
}
