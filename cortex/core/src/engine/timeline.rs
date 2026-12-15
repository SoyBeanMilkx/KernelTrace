use super::index::{TRACE_PAGE_SIZE, Thread, TraceIndex, Workspace};
use crate::error::{CortexError, Result};
use serde::Serialize;
use std::sync::atomic::Ordering;

const PAGE: u64 = TRACE_PAGE_SIZE as u64;

#[derive(Default, Serialize)]
pub struct Bin {
	pub start: u64,
	pub end: u64,
	pub calls: u64,
	pub memory: u64,
	pub depth: u16,
	pub boundaries: u64,
	pub gap: bool,
	#[serde(skip)]
	pub first_tick: Option<u64>,
	#[serde(skip)]
	pub last_tick: Option<u64>,
}

#[derive(Serialize)]
pub struct Timeline {
	pub bins: Vec<Bin>,
	pub ticks: Option<String>,
}

fn timestamps(
	data: &Workspace,
	thread: &Thread,
	start: u64,
	end: u64,
	bins: u64,
) -> Result<(Vec<u64>, u64)> {
	let clock = thread
		.clock
		.get()
		.ok_or_else(|| CortexError::InvalidArg("Check timestamps in Diagnostics first".into()))?;
	if !clock.reversed.is_empty() || clock.missing > 0 {
		return Err(CortexError::InvalidArg(
			"Timestamps are missing or out of order".into(),
		));
	}
	let read = |page: usize| thread.blocks[page].read(&data.backing, &data.assembly);
	let first = read((start / PAGE) as usize)?[(start % PAGE) as usize].timestamp;
	let last = read(((end - 1) / PAGE) as usize)?[((end - 1) % PAGE) as usize].timestamp;
	if last <= first {
		return Err(CortexError::InvalidArg(
			"No measurable time interval".into(),
		));
	}
	let mut edges = vec![start];
	let mut current = usize::MAX;
	let mut rows = vec![];
	for i in 1..bins {
		let tick =
			first + ((u128::from(last - first) * u128::from(i)).div_ceil(u128::from(bins)) as u64);
		let page = clock.ends.partition_point(|&v| v < tick);
		if page != current {
			rows = read(page)?;
			current = page;
		}
		let step = page * TRACE_PAGE_SIZE + rows.partition_point(|r| r.timestamp < tick);
		edges.push(step as u64);
	}
	edges.push(end);
	Ok((edges, last - first))
}

impl TraceIndex {
	pub fn clock_status(&self, tid: u32) -> &'static str {
		let Some(t) = self.workspace().ok().and_then(|d| d.threads.get(&tid)) else {
			return "unavailable";
		};
		match t.clock.get() {
			None => "unchecked",
			Some(c) if c.missing == t.count => "unavailable",
			Some(c) if c.usable() => "usable",
			_ => "invalid",
		}
	}

	pub fn timeline_with_ticks(&self, tid: u32, range: [u64; 2], bins: u64, time: bool) -> Result<Timeline> {
		let mut result = self.timeline(tid, range, bins, time)?;
		let data = self.workspace()?;
		let thread = &data.threads[&tid];
		let mut current = None;
		let mut rows = Vec::new();
		let mut read = |step: u64| -> Result<Option<u64>> {
			let page = (step / PAGE) as usize;
			if current != Some(page) {
				rows = thread.blocks[page].read(&data.backing, &data.assembly)?;
				current = Some(page);
			}
			let time = rows[(step % PAGE) as usize].timestamp;
			Ok((time != 0).then_some(time))
		};
		for bin in &mut result.bins {
			if bin.start < bin.end {
				bin.first_tick = read(bin.start)?;
				bin.last_tick = read(bin.end - 1)?;
			}
		}
		Ok(result)
	}

	pub fn timeline(&self, tid: u32, range: [u64; 2], bins: u64, time: bool) -> Result<Timeline> {
		let data = self.workspace()?;
		let [start, end] = range;
		let t = data
			.threads
			.get(&tid)
			.filter(|t| start < end && end <= t.count)
			.ok_or_else(|| CortexError::InvalidArg("Invalid timeline range".into()))?;
		let bins = bins.clamp(1, 1024).min(end - start);
		let (edges, ticks) = if time {
			let (edges, ticks) = timestamps(data, t, start, end, bins)?;
			(edges, Some(ticks.to_string()))
		} else {
			(
				(0..=bins)
					.map(|i| start + (u128::from(end - start) * u128::from(i) / u128::from(bins)) as u64)
					.collect(),
				None,
			)
		};
		let mut bins: Vec<_> = edges
			.windows(2)
			.map(|w| Bin {
				start: w[0],
				end: w[1],
				..Default::default()
			})
			.collect();
		let calls = data.calls.nodes(tid);
		let mut cursor = calls.partition_point(|n| n.start_step < start);
		let mut stack = Vec::new();
		let mut prev = cursor.checked_sub(1).map(|i| &calls[i]);
		while let Some(n) = prev {
			if n.end_step >= start && n.total_steps > 0 {
				stack.push(n);
			}
			prev = n.parent_id.map(|id| &calls[id as usize]);
		}
		stack.reverse();
		for bin in &mut bins {
			if bin.start == bin.end {
				continue;
			}
			while stack.last().is_some_and(|n| n.end_step < bin.start) {
				stack.pop();
			}
			bin.depth = stack.last().map_or(0, |n| n.depth);
			while let Some(n) = calls.get(cursor).filter(|n| n.start_step < bin.end) {
				cursor += 1;
				bin.calls += u64::from(n.parent_id.is_some());
				while stack.last().is_some_and(|p| p.depth >= n.depth) {
					stack.pop();
				}
				if n.total_steps > 0 {
					if n.body_start() < bin.end {
						bin.depth = bin.depth.max(n.depth);
					}
					stack.push(n);
				}
			}
			let lo = t.segments.partition_point(|&v| v < bin.start);
			let hi = t.segments.partition_point(|&v| v < bin.end);
			bin.boundaries = (hi - lo) as u64;
			bin.gap = t.clock.get().is_some_and(|c| {
				c.gaps
					.get(c.gaps.partition_point(|&v| v < bin.start))
					.is_some_and(|&v| v < bin.end)
			});
			for p in bin.start / PAGE..=(bin.end - 1) / PAGE {
				let bits = t.memory_bits(data, p as usize)?;
				let base = p * PAGE;
				for (i, &word) in bits.iter().enumerate() {
					let at = base + i as u64 * 64;
					bin.memory +=
						(word & super::filter::mask(at, bin.start, bin.end)).count_ones() as u64;
				}
			}
		}
		Ok(Timeline { bins, ticks })
	}
}

#[derive(Default)]
pub struct Clock {
	first: u64,
	ends: Vec<u64>,
	pub reversed: Vec<u64>,
	pub missing: u64,
	missing_runs: Vec<(u64, u64)>,
	pub gaps: Vec<u64>,
	previous: u64,
}

impl Clock {
	pub fn missing_step(&self, index: u64) -> Option<u64> {
		if index >= self.missing {
			return None;
		}
		let (first, start) = self.missing_runs[self.missing_runs.partition_point(|&(_, i)| i <= index) - 1];
		Some(first + index - start)
	}

	pub(super) fn observe(&mut self, step: u64, tick: u64, flags: u16) {
		if step == 0 {
			self.first = tick;
		}
		if flags & crate::format::DISCONTINUITY != 0 {
			self.gaps.push(step);
		}
		if tick == 0 {
			if self.missing == 0 || self.previous != 0 {
				self.missing_runs.push((step, self.missing));
			}
			self.missing += 1;
		} else if tick < self.previous {
			self.reversed.push(step);
		}
		self.previous = tick;
	}

	pub(super) fn finish_block(&mut self) {
		self.ends.push(self.previous);
	}

	pub(super) fn usable(&self) -> bool {
		self.reversed.is_empty()
			&& self.missing == 0
			&& self.ends.last().is_some_and(|&t| t > self.first)
	}
}

#[derive(Serialize)]
pub struct Findings {
	pub boundaries: usize,
	pub unfinished: usize,
	pub returns: Vec<u64>,
	pub missing: Option<u64>,
	pub zeros: Vec<u64>,
	pub reversed: Option<usize>,
	pub regressions: Vec<u64>,
	pub gaps: Option<usize>,
	pub discontinuities: Vec<u64>,
	pub segments: Vec<u64>,
}

impl TraceIndex {
	pub fn diagnostics(&self, tid: u32, offset: usize) -> Result<Findings> {
		let data = self.workspace()?;
		let t = data
			.threads
			.get(&tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		let mut returns = vec![];
		let mut unfinished = 0;
		for n in data.calls.nodes(tid) {
			if n.total_steps > 0 && n.return_step.is_none() && n.ret_val.is_none() && !n.is_external
			{
				if unfinished >= offset && returns.len() < 100 {
					returns.push(n.end_step);
				}
				unfinished += 1;
			}
		}
		let c = t.clock.get();
		let page = |v: &[u64]| v.iter().skip(offset).take(100).copied().collect();
		Ok(Findings {
			boundaries: t.segments.len(),
			unfinished,
			returns,
			missing: c.map(|c| c.missing),
			zeros: c.map_or_else(Vec::new, |c| {
				(offset as u64..c.missing)
					.take(100)
					.filter_map(|k| c.missing_step(k))
					.collect()
			}),
			reversed: c.map(|c| c.reversed.len()),
			regressions: c.map_or_else(Vec::new, |c| page(&c.reversed)),
			gaps: c.map(|c| c.gaps.len()),
			discontinuities: c.map_or_else(Vec::new, |c| page(&c.gaps)),
			segments: page(&t.segments),
		})
	}

	pub fn scan_clock(&self, tid: u32, mut progress: impl FnMut(u64, u64) -> bool) -> Result<bool> {
		let data = self.workspace()?;
		let t = data
			.threads
			.get(&tid)
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		if let Some(c) = t.clock.get() {
			return Ok(c.usable());
		}
		let mut clock = Clock::default();
		for (i, block) in t.blocks.iter().enumerate() {
			let start = i as u64 * PAGE;
			if self.cancelled.load(Ordering::Relaxed) || !progress(start, t.count) {
				return Err(CortexError::InvalidArg("Scan cancelled".into()));
			}
			for (j, r) in block
				.read(&data.backing, &data.assembly)?
				.iter()
				.enumerate()
			{
				let step = start + j as u64;
				clock.observe(step, r.timestamp, r.flags);
			}
			clock.finish_block();
		}
		Ok(t.clock.get_or_init(|| clock).usable())
	}
}
