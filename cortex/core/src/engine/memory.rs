use super::index::{TRACE_PAGE_SIZE, TraceIndex};
use crate::error::{CortexError, Result};
use crate::model::{AccessKind, CallNode, Confidence};
use serde::Serialize;
use std::collections::{BTreeMap, BinaryHeap};
use std::ops::Range;

pub mod address;
pub(crate) mod effects;

#[derive(Serialize)]
pub struct MemoryCell {
	pub offset: usize,
	pub address: u64,
	pub value: Option<u8>,
	pub step: u64,
	pub kind: AccessKind,
	pub confidence: Confidence,
	#[serde(skip)]
	pub access_index: usize,
	#[serde(skip)]
	pub conflicting: bool,
}

struct WriteBoundary {
	returned: u64,
	call: u32,
	range: Range<u64>,
}

pub struct WriteHints {
	tid: u32,
	steps: Range<u64>,
	range: Range<u64>,
	selection: Option<(Option<u64>, bool, address::Resolution)>,
	scanned_from: u64,
	writes: Vec<WriteBoundary>,
}

pub fn external_write(call: &CallNode) -> Option<Range<u64>> {
	if !call.is_external {
		return None;
	}
	let returned = call.ret_val?;
	let name = effects::normalize_symbol(call)?;
	let [a, b, c, d] = *call.args.first_chunk().unwrap();
	let read = |limit| if returned as i64 > 0 { returned.min(limit) } else { 0 };
	let (dest, len) = match name {
		"memcpy" | "memmove" | "mempcpy" | "memset" | "strncpy" | "stpncpy" => (a, c),
		"bzero" | "explicit_bzero" => (a, b),
		"bcopy" => (b, c),
		"read" | "pread" | "pread64" | "readlink" => (b, read(c)),
		"readlinkat" => (c, read(d)),
		"fread" | "fread_unlocked" => (a, b.checked_mul(read(c))?),
		_ => return None,
	};
	(dest != 0 && len != 0).then_some(dest..dest.checked_add(len)?)
}

impl WriteHints {
	pub fn for_query(cache: &mut Option<Self>, tid: u32, steps: Range<u64>, range: Range<u64>) -> &mut Self {
		if cache.as_ref().is_some_and(|v| v.tid != tid || v.steps != steps || v.range != range) {
			*cache = None;
		}
		cache.get_or_insert_with(|| Self {
			tid,
			scanned_from: steps.end,
			steps,
			range,
			selection: None,
			writes: Vec::new(),
		})
	}

	pub fn resolve<E: From<CortexError>>(
		&mut self,
		index: &TraceIndex,
		through: Option<u64>,
		fold: bool,
		check: impl Fn() -> std::result::Result<(), E>,
	) -> std::result::Result<address::Resolution, E> {
		if let Some((step, mode, resolution)) = &self.selection
			&& *step == through
			&& *mode == fold {
			return Ok(resolution.clone());
		}
		let selected = if !fold || address::tag(self.range.end.saturating_sub(1)) != 0 {
			address::Resolution::Exact
		} else if let Some(step) = through {
			address::resolve(index, self.tid, self.steps.start..step + 1, self.range.clone(), check)?
		} else {
			address::Resolution::None
		};
		self.selection = Some((through, fold, selected.clone()));
		self.scanned_from = self.steps.end;
		self.writes.clear();
		Ok(selected)
	}

	fn write_address(&self, va: u64) -> u64 {
		match self.selection {
			Some((_, _, address::Resolution::Tbi(tag))) if address::tag(va) == tag => address::untag(va),
			_ => va,
		}
	}

	pub fn extend<E>(
		&mut self,
		calls: &[CallNode],
		cells: &[MemoryCell],
		check: impl Fn() -> std::result::Result<(), E>,
	) -> std::result::Result<(), E> {
		let Some(first) = cells.iter().filter(|v| v.value.is_some() && !v.conflicting).map(|v| v.step).min() else {
			return Ok(());
		};
		if first >= self.scanned_from {
			return Ok(());
		}
		let lo = calls.partition_point(|n| n.start_step < first);
		let hi = calls.partition_point(|n| n.start_step < self.scanned_from);
		let parents = std::iter::successors(calls[..lo].last(), |n| calls.get(n.parent_id? as usize));
		let mut pending = Vec::new();
		for (i, n) in calls[lo..hi].iter().chain(parents).enumerate() {
			if i.is_multiple_of(4096) {
				check()?;
			}
			if n.start_step < self.steps.start || n.end_step < first || n.end_step >= self.scanned_from {
				continue;
			}
			if let Some(bytes) = external_write(n) {
				let start = self.write_address(bytes.start);
				let range = start..start + (bytes.end - bytes.start);
				if range.start < self.range.end && range.end > self.range.start {
					pending.push(WriteBoundary { returned: n.end_step + 1, call: n.id, range });
				}
			}
		}
		if !pending.is_empty() {
			self.writes.extend(pending);
			self.writes.sort_unstable_by_key(|w| (w.returned, w.call));
		}
		self.scanned_from = first;
		Ok(())
	}

	pub fn stale_since(&self, cell: &MemoryCell) -> Option<(u64, u32)> {
		let first = self.writes.partition_point(|w| w.returned <= cell.step);
		let address = self.write_address(cell.address);
		self.writes[first..].iter().find(|w| w.range.contains(&address)).map(|w| (w.returned, w.call))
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

impl TraceIndex {
	pub fn has_static_image(&self) -> Result<bool> {
		Ok(self.workspace()?.so.read().unwrap().image.segments().next().is_some())
	}

	fn next_memory_page(&self, tid: Option<u32>, cursor: u64) -> Result<Option<u64>> {
		let data = self.workspace()?;
		if let Some(tid) = tid {
			let thread = data.threads.get(&tid).ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
			let history = thread.history(data)?;
			let pages = thread.memory_pages.get_or_init(|| {
				let mut pages: Vec<_> = history.keys().map(|key| (key << 4) / WINDOW).collect();
				pages.sort_unstable();
				pages.dedup();
				pages
			});
			return Ok(pages
				.get(pages.partition_point(|&page| page < cursor / WINDOW))
				.map(|p| cursor.max(p * WINDOW)));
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
		let Some(base) = self.next_memory_page(tid, cursor)? else {
			return Ok(result);
		};
		let count = WINDOW - base % WINDOW;
		let size = (count as usize + pattern.len() - 1).min(u64::MAX.saturating_sub(base).saturating_add(1) as usize);
		let mut times = vec![0; size];
		let bytes = if let Some(tid) = tid {
			let mut bytes = vec![None; size];
			for cell in self.memory(tid, step, base, size)? {
				times[cell.offset] = cell.step;
				bytes[cell.offset] = cell.value;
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
			result.next = self.next_memory_page(tid, cursor)?.map(|addr| format!("{addr:x}"));
		}
		Ok(result)
	}

	pub fn memory(&self, tid: u32, step: u64, base: u64, size: usize) -> Result<Vec<MemoryCell>> {
		self.memory_at_depth(tid, step, base, size, 0)
	}

	pub(crate) fn memory_at_depth(
		&self,
		tid: u32,
		step: u64,
		base: u64,
		size: usize,
		depth: u8,
	) -> Result<Vec<MemoryCell>> {
		let data = self.workspace()?;
		let Some(thread) = data.threads.get(&tid) else {
			return Ok(Vec::new());
		};
		if size == 0 || step >= thread.count {
			return Ok(Vec::new());
		}
		let start = thread.segments[..thread.segments.partition_point(|&s| s <= step)].last().copied().unwrap_or(0);
		let last = base.saturating_add((size - 1) as u64);
		let block = step as usize / TRACE_PAGE_SIZE;
		let mut cells = BTreeMap::new();
		let read_block = |id: usize, cells: &mut BTreeMap<u64, MemoryCell>| -> Result<()> {
			let records = thread.blocks[id].read(&data.backing, &data.assembly)?;
			for (i, row) in records.iter().enumerate().rev() {
				let here = (id * TRACE_PAGE_SIZE + i) as u64;
				if here < start {
					break;
				}
				if here > step {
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
								access_index,
								conflicting: false,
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
		let eff_idx = thread
			.effects
			.get_or_init(|| effects::EffectIndex::build(data.calls.nodes(tid)));
		effects::apply(self, eff_idx, tid, start, step, base, size, &mut cells, depth)?;
		Ok(cells.into_values().collect())
	}
}
