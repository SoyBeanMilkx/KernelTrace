use super::index::{TRACE_PAGE_SIZE, Thread, TraceIndex};
use crate::error::{CortexError, Result};
use crate::model::{AccessKind, Confidence};
use serde::Serialize;
use std::collections::{BTreeMap, BinaryHeap};

pub use effects::external_write;

pub mod address;
pub(crate) mod effects;
mod lifetime;
mod descriptors;

#[derive(Serialize)]
pub struct MemoryCell {
	pub offset: usize,
	pub address: u64,
	pub value: Option<u8>,
	pub step: u64,
	pub kind: AccessKind,
	pub confidence: Confidence,
	#[serde(skip)]
	pub access_index: Option<usize>,
	#[serde(skip)]
	pub stale: Option<(u64, u32)>,
	#[serde(skip)]
	pub conflicting: bool,
	#[serde(skip)]
	boundary: Option<lifetime::Boundary>,
}

impl MemoryCell {
	fn inferred(base: u64, address: u64, value: u8, step: u64, kind: AccessKind) -> Self {
		Self {
			offset: (address - base) as usize,
			address,
			value: Some(value),
			step,
			kind,
			confidence: Confidence::Inferred,
			access_index: None,
			stale: None,
			conflicting: false,
			boundary: None,
		}
	}

	pub fn evidence(&self) -> &'static str {
		if self.boundary.is_some() {
			"lifetime"
		} else if self.conflicting {
			"conflicting"
		} else if self.access_index.is_some() {
			"access"
		} else {
			"modeled"
		}
	}

	pub fn validity(&self) -> &'static str {
		if self.stale.is_some() {
			"stale"
		} else if self.boundary.is_some() {
			"boundary"
		} else if self.value.is_none() {
			"unknown"
		} else {
			"known"
		}
	}

	pub fn reported_confidence(&self) -> Confidence {
		if self.value.is_none() {
			Confidence::Unknown
		} else if self.stale.is_some() {
			Confidence::Inferred
		} else {
			self.confidence
		}
	}

	pub fn current_value(&self) -> Option<u8> {
		self.value.filter(|_| self.stale.is_none())
	}

	pub fn reason(&self) -> Option<&'static str> {
		if let Some(boundary) = self.boundary {
			Some(boundary.reason())
		} else if self.conflicting {
			Some("conflicting")
		} else {
			self.value.is_none().then_some(if self.kind == AccessKind::Write { "unknown_write" } else { "not_recorded" })
		}
	}
}

const WINDOW: u64 = 1 << 16;

#[derive(Serialize)]
pub struct Match {
	address: String,
	last_step: Option<u64>,
}

#[derive(Default, Serialize)]
pub struct Matches {
	pub hits: Vec<Match>,
	pub next: Option<String>,
}

impl Thread {
	fn segment_start(&self, step: u64) -> u64 {
		self.segments[self.segments.partition_point(|&s| s <= step) - 1]
	}
}

impl TraceIndex {
	pub fn has_static_image(&self) -> Result<bool> {
		Ok(self.workspace()?.so.read().unwrap().image.segments().next().is_some())
	}

	fn next_memory_page(&self, tid: Option<u32>, step: u64, cursor: u64) -> Result<Option<u64>> {
		let data = self.workspace()?;
		if let Some(tid) = tid {
			let thread = data.threads.get(&tid).ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
			if step >= thread.count {
				return Ok(None);
			}
			let history = thread.history(data)?;
			let pages = thread.memory_pages.get_or_init(|| {
				let mut pages: Vec<_> = history.keys().map(|key| (key << 4) / WINDOW).collect();
				pages.sort_unstable();
				pages.dedup();
				pages
			});
			let recorded = pages.get(pages.partition_point(|&page| page < cursor / WINDOW))
				.map(|p| cursor.max(p * WINDOW));
			let start = thread.segment_start(step);
			let inferred = thread.effects(data, tid)?.next_page(start..step + 1, cursor);
			return Ok(recorded.into_iter().chain(inferred).min());
		}
		let image = data.so.read().unwrap();
		Ok(image
			.image
			.segments()
			.filter_map(|seg| {
				let base = self.session_info().module_base.checked_add(seg.offset)?;
				(cursor < base.saturating_add(seg.bytes.len() as u64)).then_some(cursor.max(base))
			})
			.min())
	}

	pub fn find_memory(&self, tid: Option<u32>, step: u64, cursor: u64, pattern: &[Option<u8>]) -> Result<Matches> {
		if !(1..=WINDOW as usize).contains(&pattern.len()) {
			return Err(CortexError::InvalidArg("Choose a pattern of 1 to 65,536 bytes".into()));
		}
		let mut result = Matches::default();
		let Some(base) = self.next_memory_page(tid, step, cursor)? else {
			return Ok(result);
		};
		let count = WINDOW - base % WINDOW;
		let size = (count as usize + pattern.len() - 1).min(u64::MAX.saturating_sub(base).saturating_add(1) as usize);
		let mut times = vec![0; size];
		let bytes = if let Some(tid) = tid {
			let mut bytes = vec![None; size];
			for cell in self.memory(tid, step, base, size)? {
				times[cell.offset] = cell.step;
				bytes[cell.offset] = cell.current_value();
			}
			bytes
		} else {
			self.so_bytes(base, size)?
		};
		for (i, window) in bytes.windows(pattern.len()).enumerate() {
			if !window.iter().zip(pattern).all(|(b, want)| b.is_some() && (want.is_none() || want == b)) {
				continue;
			}
			let address = base + i as u64;
			if result.hits.len() == 64 {
				result.next = Some(format!("{address:x}"));
				return Ok(result);
			}
			result.hits.push(Match {
				address: format!("{address:#x}"),
				last_step: tid.and_then(|_| times[i..i + pattern.len()].iter().max().copied()),
			});
		}
		if let Some(cursor) = base.checked_add(count) {
			result.next = self.next_memory_page(tid, step, cursor)?.map(|addr| format!("{addr:x}"));
		}
		Ok(result)
	}

	pub fn memory(&self, tid: u32, step: u64, base: u64, size: usize) -> Result<Vec<MemoryCell>> {
		self.memory_at_depth(tid, step, base, size, 0, false)
	}

	pub fn memory_before(&self, tid: u32, step: u64, base: u64, size: usize) -> Result<Vec<MemoryCell>> {
		self.memory_at_depth(tid, step, base, size, 0, true)
	}

	fn memory_at_depth(
		&self,
		tid: u32,
		step: u64,
		base: u64,
		size: usize,
		depth: u8,
		before: bool,
	) -> Result<Vec<MemoryCell>> {
		let data = self.workspace()?;
		let Some(thread) = data.threads.get(&tid) else {
			return Ok(Vec::new());
		};
		if size == 0 || step >= thread.count {
			return Ok(Vec::new());
		}
		let start = thread.segment_start(step);
		if before && start == step {
			return Ok(Vec::new());
		}
		let through = step - u64::from(before);
		let last = base.saturating_add((size - 1) as u64);
		let block = through as usize / TRACE_PAGE_SIZE;
		let mut cells = BTreeMap::new();
		let read_block = |id: usize, cells: &mut BTreeMap<u64, MemoryCell>| -> Result<()> {
			let records = thread.blocks[id].read(&data.backing, &data.assembly)?;
			for (i, row) in records.iter().enumerate().rev() {
				let here = (id * TRACE_PAGE_SIZE + i) as u64;
				if here < start {
					break;
				}
				if here > through {
					continue;
				}
				for (access_index, m) in row.mem.iter().enumerate().rev() {
					if m.kind == AccessKind::Read && m.value.is_none() {
						continue;
					}
					for i in 0..m.size {
						let address = m.addr.wrapping_add(i as u64);
						if (base..=last).contains(&address) {
							let value = m.value.map(|v| (v >> (i * 8)) as u8);
							let cell = cells.entry(address).or_insert_with(|| MemoryCell {
								offset: (address - base) as usize,
								address,
								value,
								step: here,
								kind: m.kind,
								access_index: Some(access_index),
								stale: None,
								conflicting: false,
								boundary: None,
								confidence: if here != step && m.value.is_some() {
									Confidence::Inferred
								} else {
									m.confidence()
								},
							});
							if cell.step == here && !(cell.kind == AccessKind::Write && m.kind == AccessKind::Read)
								&& cell.value.zip(value).is_some_and(|(a, b)| a != b) {
								cell.conflicting = true;
								cell.value = None;
								cell.confidence = Confidence::Unknown;
							}
						}
					}
				}
			}
			Ok(())
		};
		read_block(block, &mut cells)?;
		if cells.len() < size && block > start as usize / TRACE_PAGE_SIZE {
			let history = thread.history(data)?;
			let first = start as usize / TRACE_PAGE_SIZE;
			let needed = |region: u64, cells: &BTreeMap<u64, MemoryCell>| {
				let mut bits = 0u16;
				for i in 0..16 {
					let address = (region << 4) + i;
					if (base..=last).contains(&address) && !cells.contains_key(&address) {
						bits |= 1 << i;
					}
				}
				bits
			};
			let mut pending = BinaryHeap::new();
			let schedule = |pending: &mut BinaryHeap<_>, region: u64, list: &[(usize, u16)], missing: u16| {
				if missing != 0 && let Some((pos, &(id, _))) = list.iter().enumerate().rev()
					.take_while(|(_, (id, _))| *id >= first)
					.find(|(_, (_, mask))| *mask & missing != 0) {
					pending.push((id, region, pos));
				}
			};
			for region in (base >> 4)..=(last >> 4) {
				if let Some(list) = history.get(&region) {
					let end = list.partition_point(|&(id, _)| id < block);
					schedule(&mut pending, region, &list[..end], needed(region, &cells));
				}
			}
			let mut previous = block;
			while let Some((id, region, pos)) = pending.pop() {
				if id != previous {
					read_block(id, &mut cells)?;
					previous = id;
				}
				schedule(&mut pending, region, &history[&region][..pos], needed(region, &cells));
			}
		}
		if depth > 0 && cells.len() < size {
			let image = data.so.read().unwrap();
			let src = address::untag(base);
			for seg in &image.image.read_only {
				let Some(va) = self.session_info().module_base.checked_add(seg.offset) else { continue };
				let end = va.saturating_add(seg.bytes.len() as u64).min(src + size as u64);
				for addr in va.max(src)..end {
					let address = base + (addr - src);
					cells.entry(address).or_insert_with(||
						MemoryCell::inferred(base, address, seg.bytes[(addr - va) as usize], start, AccessKind::Read)
					);
				}
			}
		}
		thread.effects(data, tid)?.apply(self, tid, start..step + 1, base..=last, &mut cells, depth)?;
		Ok(cells.into_values().collect())
	}
}
