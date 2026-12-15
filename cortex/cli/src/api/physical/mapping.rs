use super::*;
use cortex_core::DecodeOptions;
use cortex_core::arm64::flow::{FlowKind, classify_flow};
use cortex_core::engine::reorder::ReorderQueue;
use cortex_core::engine::session::accepts_snapshot;
use cortex_core::format::reader::RecordStream;
use cortex_core::format::{DISCONTINUITY, mark_gap, vectors::Banks};
use cortex_core::model::Integrity;
use std::cell::{OnceCell, RefCell, RefMut};
use std::collections::{BTreeMap, HashMap, VecDeque};

const STRIDE: u64 = 2048;

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct Header {
	pub timestamp: u64,
	pub tid: u32,
	pub invocation: u32,
	pub pc: u64,
	pub insn: u32,
	pub flags: u16,
}

impl Header {
	pub fn read(bytes: &[u8]) -> Self {
		Self {
			timestamp: u64::from_le_bytes(bytes[..8].try_into().unwrap()),
			tid: u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
			invocation: u32::from_le_bytes(bytes[36..40].try_into().unwrap()),
			pc: u64::from_le_bytes(bytes[8..16].try_into().unwrap()),
			insn: u32::from_le_bytes(bytes[28..32].try_into().unwrap()),
			flags: u16::from_le_bytes(bytes[34..36].try_into().unwrap()),
		}
	}

	pub fn key(self) -> (u64, u64, u32) {
		(self.timestamp, self.pc, self.invocation)
	}

	pub fn vector(self) -> bool {
		self.flags & KTRACE_REC_VEC_REGS != 0
	}

	pub fn auxiliary(self) -> bool {
		self.snapshot() || self.vector()
	}

	pub fn snapshot(self) -> bool {
		self.flags & KTRACE_REC_MEM_SNAP != 0
	}
}

#[derive(Default, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(super) struct State {
	pub next: u64,
	pub last: Option<Header>,
	after_svc: bool,
	#[serde(default)]
	banks: Banks,
}

impl State {
	pub fn advance(&mut self, row: Header, uncertain: bool) -> Option<u64> {
		if row.vector() {
			if self.last?.key() != row.key() || !self.banks.accept(row.flags) {
				return None;
			}
			return Some(self.next - 1);
		}
		if row.snapshot() {
			let last = self.last?;
			return (last.invocation == row.invocation
				&& accepts_snapshot(last.pc, last.insn, last.flags, self.after_svc))
			.then(|| self.next - 1);
		}
		self.after_svc = self.last.is_some_and(|last| {
			let mut flags = row.flags;
			mark_gap(&mut flags, uncertain);
			row.invocation == last.invocation
				&& flags & DISCONTINUITY == 0
				&& last.pc.wrapping_add(4) == row.pc
				&& matches!(classify_flow(last.pc, last.insn), FlowKind::Svc(_))
		});
		self.banks = Banks::default();
		self.last = Some(row);
		self.next += 1;
		Some(self.next - 1)
	}
}

#[derive(Default)]
struct Thread {
	state: State,
	last_run: Option<(u64, u64)>,
	first: u64,
	page: Option<u64>,
	runs: VecDeque<(u64, u64)>,
	snapshots: VecDeque<(u64, u64, u8)>,
}

impl Thread {
	fn retain_from(&mut self, first: u64, page: u64) {
		if self.page == Some(page) {
			return;
		}
		self.first = first;
		self.page = Some(page);
		while self.runs.get(1).is_some_and(|&(step, _)| step <= first) {
			self.runs.pop_front();
		}
		while self.snapshots.front().is_some_and(|&(step, _, _)| step < first) {
			self.snapshots.pop_front();
		}
	}

	fn record(&mut self, row: Header, raw: u64, step: u64, words: u32) {
		if row.vector() || step < self.first {
			return;
		}
		if row.snapshot() {
			let bytes = (row.insn & 0xffff).min(words * 8);
			let count = bytes / 8 + (bytes % 8).count_ones();
			self.snapshots.push_back((step, raw, count as u8));
		} else if self.runs.back().is_none_or(|&(start, first)| first + (step - start) != raw) {
			self.runs.push_back((step, raw));
		}
	}

	fn locate(&self, step: u64) -> Result<(u64, Vec<u64>)> {
		let idx = self.runs.partition_point(|&(start, _)| start <= step);
		let &(start, first) = self.runs.get(idx.wrapping_sub(1)).ok_or_else(outside)?;
		let offset = self.snapshots.partition_point(|&(s, _, _)| s < step);
		let snapshots = self
			.snapshots
			.range(offset..)
			.take_while(|&&(s, _, _)| s == step)
			.flat_map(|&(_, raw, n)| std::iter::repeat_n(raw, usize::from(n)))
			.collect();
		Ok((first + (step - start), snapshots))
	}
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum View {
	Counts(Option<(u32, u32)>),
	Raw,
	Steps(Option<u32>),
}

#[derive(Default)]
struct Links {
	threads: HashMap<u32, Thread>,
	by_raw: BTreeMap<u64, (u64, Option<u64>)>,
	first: u64,
	seen: u64,
	high: u64,
	snapshots: u64,
	vectors: u64,
	attached: u64,
	unattached: Vec<u64>,
	instructions: u64,
}

impl Links {
	fn add(&mut self, row: Header, raw: u64, words: u32, uncertain: bool, view: View) -> cortex_core::Result<bool> {
		let thread = self.threads.entry(row.tid).or_default();
		let step = thread.state.advance(row, uncertain);
		if row.vector() && step.is_none() {
			return Err(cortex_core::CortexError::InvalidFormat(format!("Invalid Q/V association at raw record {raw}")));
		}
		self.seen += 1;
		if let View::Counts(group) = view {
			if row.vector() {
				self.vectors += 1;
			} else if row.snapshot() {
				self.snapshots += 1;
				if step.is_some() {
					self.attached += 1;
				} else if group.is_none() {
					self.unattached.push(raw);
				}
			} else {
				self.instructions += u64::from(kind(row.insn, row.flags) == "instruction");
			}
			return Ok(true);
		}
		if matches!(view, View::Steps(_)) {
			if let Some(step) = step {
				thread.record(row, raw, step, words);
			}
			return Ok(true);
		}
		self.high = self.high.max(raw);
		if raw < self.first {
			thread.last_run = None;
			return Ok(true);
		}
		if !row.auxiliary()
			&& let Some(step) = step {
			if let Some((start, first)) = thread.last_run
				&& first + (step - start) == raw
				&& let Some(run) = self.by_raw.get_mut(&first) {
				run.0 = raw;
				return Ok(true);
			}
			thread.last_run = Some((step, raw));
		}
		self.by_raw.insert(raw, (raw, step));
		Ok(true)
	}

	fn retain_from(&mut self, first: u64) {
		self.first = first;
		while self.by_raw.first_key_value().is_some_and(|(_, &(end, _))| end < first) {
			self.by_raw.pop_first();
		}
	}

	fn link(&self, raw: u64) -> Option<Option<u64>> {
		let (&start, &(end, first)) = self.by_raw.range(..=raw).next_back()?;
		(raw <= end).then(|| first.map(|step| step + (raw - start)))
	}
}

#[derive(Default)]
pub(in crate::api) struct Mapping {
	pub(super) input: RefCell<Option<RecordStream>>,
	scan: RefCell<Option<Scan>>,
	offsets: RefCell<Offsets>,
	totals: OnceCell<(Value, Vec<u64>)>,
}

pub(super) struct Scan {
	reader: RecordStream,
	order: ReorderQueue<(Header, u64, u32)>,
	offsets: BTreeMap<u64, u64>,
	corrupt: Option<Error>,
	view: View,
	raw: u64,
	links: Links,
	uncertain: bool,
	done: bool,
}

impl Scan {
	fn new(ktr: &KtrFile, resume: &Value, view: View) -> Result<Self> {
		let mut links = Links::default();
		let mut first = 0;
		let mut offset = ktr.records_start;
		if let Some(state) = resume.get(2).filter(|v| v.is_array()) {
			first = state[0].as_u64().unwrap_or(0);
			offset = state[1].as_u64().ok_or_else(|| error("INVALID_CURSOR", "Missing byte offset"))?;
			let states: HashMap<u32, State> = serde_json::from_value(state[2].clone())
				.map_err(|_| error("INVALID_CURSOR", "Invalid raw replay state"))?;
			for (tid, state) in states {
				if state.next == 0 || state.next > first || state.last.is_none_or(|h| h.tid != tid) {
					return Err(error("INVALID_CURSOR", "Invalid thread position"));
				}
				links.threads.insert(tid, Thread { state, ..Thread::default() });
			}
			links.seen = first;
		}
		Ok(Self {
			reader: ktr.record_stream_at(offset)?,
			order: ReorderQueue::new(DecodeOptions::default().reorder_window),
			view,
			raw: first,
			links,
			done: false,
			offsets: BTreeMap::new(),
			corrupt: None,
			uncertain: ktr.trailer.capture.source_integrity() != Integrity::Complete,
		})
	}

	fn advance(&mut self, q: &Query) -> Result<()> {
		if self.raw.is_multiple_of(4096) {
			q.check()?;
		}
		let offset = self.reader.position();
		if let Some(e) = &self.corrupt {
			return Err(e.clone());
		}
		if matches!(self.view, View::Steps(_)) && self.raw.is_multiple_of(STRIDE) {
			self.offsets.insert(self.raw / STRIDE, offset);
		}
		let item = self
			.reader
			.read_record(|bytes, mask| {
				(Header::read(bytes), mask)
			})
			.map_err(|e| {
				let err = corrupt(e, self.raw, offset);
				self.corrupt = Some(err.clone());
				err
			})?;
		let mut emit = |(header, raw, words)| self.links.add(header, raw, words, self.uncertain, self.view);
		if let Some((header, mask)) = item {
			if let View::Counts(group) = self.view {
				if group.is_some_and(|key| key != (header.tid, header.invocation)) {
					let err = cortex_core::CortexError::InvalidFormat("Record in wrong output group".into());
					return Err(corrupt(err, self.raw, offset));
				}
				let len = header.insn;
				if header.snapshot() && (!(1..=256).contains(&len) || mask != (1u64 << len.div_ceil(8)) - 1) {
					let err = cortex_core::CortexError::InvalidFormat(format!("Invalid snapshot length={len}, reg_mask=0x{mask:016x}"));
					return Err(corrupt(err, self.raw, offset));
				}
			}
			if !matches!(self.view, View::Steps(Some(tid)) if tid != header.tid) {
				self.order.push_keyed(header.tid, header.timestamp, (header, self.raw, mask.count_ones()), &mut emit)?;
			}
			self.raw += 1;
		} else {
			self.order.finish(&mut emit)?;
			self.done = true;
		}
		Ok(())
	}

	pub fn lookup(&mut self, q: &Query, raw: u64) -> Result<Option<u64>> {
		loop {
			if let Some(link) = self.links.link(raw) {
				return Ok(link);
			}
			if self.done {
				return Err(outside());
			}
			self.advance(q)?;
		}
	}

	pub fn checkpoint(&self, next: u64, offset: u64) -> Option<Value> {
		if self.links.seen != next || self.links.high >= next || self.links.threads.len() > 4 {
			return None;
		}
		let states: BTreeMap<_, _> = self
			.links
			.threads
			.iter()
			.filter(|(_, thread)| thread.state.next != 0)
			.map(|(&tid, thread)| (tid, thread.state))
			.collect();
		Some(json!([next, offset, states]))
	}
}

#[derive(Default)]
struct Offsets {
	blocks: BTreeMap<u64, u64>,
	current: u64,
	offsets: Vec<u64>,
	end: Option<u64>,
}

impl Offsets {
	fn load(&mut self, ktr: &KtrFile, q: &Query, requested: Option<u64>) -> Result<u64> {
		let raw = requested.unwrap_or(u64::MAX);
		let target = raw / STRIDE;
		if let Some(end) = self.end {
			if requested.is_none() {
				return Ok(end);
			}
			if raw > end {
				return Err(outside());
			}
		}
		if self.blocks.is_empty() {
			self.blocks.insert(0, ktr.records_start);
		}
		if self.current != target || self.offsets.len() as u64 <= raw % STRIDE {
			let (&start, &offset) = self.blocks.range(..=target).next_back().unwrap();
			let mut reader = ktr.record_stream_at(offset)?;
			for block in start..=target {
				q.check()?;
				self.current = block;
				self.offsets.clear();
				for i in 0..STRIDE {
					let at = reader.position();
					if at == ktr.records_end {
						let count = block * STRIDE + i;
						self.end = Some(count);
						if requested.is_none() {
							return Ok(count);
						}
						return if raw <= count {
							self.offsets.push(at);
							Ok(self.offsets[(raw % STRIDE) as usize])
						} else {
							Err(outside())
						};
					}
					self.offsets.push(at);
					match reader.read_record(|_, _| ()) {
						Ok(Some(())) => {}
						Ok(None) => break,
						Err(_) if block * STRIDE + i >= raw => return Ok(self.offsets[(raw % STRIDE) as usize]),
						Err(e) => return Err(corrupt(e, block * STRIDE + i, at)),
					}
				}
				self.blocks.insert(block + 1, reader.position());
			}
		}
		self.offsets.get((raw - self.current * STRIDE) as usize).copied().ok_or_else(outside)
	}
}

impl Mapping {
	pub fn get(ctx: &Context) -> &Self {
		ctx.physical.get_or_init(Self::default)
	}

	pub(super) fn raw(&self, ktr: &KtrFile, pos: &Value, first: u64) -> Result<RefMut<'_, Scan>> {
		let mut cache = self.scan.borrow_mut();
		if cache.as_ref().is_none_or(|s| s.view != View::Raw || first < s.links.first) {
			*cache = Some(Scan::new(ktr, pos, View::Raw)?);
		}
		let mut scan = RefMut::map(cache, |scan| scan.as_mut().unwrap());
		scan.links.retain_from(first);
		Ok(scan)
	}

	fn steps(&self, ktr: &KtrFile, q: &Query, tid: u32, step: u64) -> Result<RefMut<'_, Scan>> {
		let mut cache = self.scan.borrow_mut();
		let view = View::Steps(q.n("tid"));
		if cache.as_ref().is_none_or(|s| s.view != view || s.links.threads.get(&tid).is_some_and(|t| step < t.first)) {
			*cache = Some(Scan::new(ktr, &Value::Null, view)?);
		}
		let mut scan = RefMut::map(cache, |scan| scan.as_mut().unwrap());
		if !q.desc() && q.args.get("steps").is_none() {
			scan.links.threads.entry(tid).or_default().retain_from(step, q.pos.as_u64().unwrap_or(0));
		}
		Ok(scan)
	}

	pub fn offset(&self, ktr: &KtrFile, q: &Query, raw: u64) -> Result<u64> {
		let mut offsets = self.offsets.borrow_mut();
		if offsets.current == raw / STRIDE
			&& let Some(&at) = offsets.offsets.get((raw % STRIDE) as usize) {
			return Ok(at);
		}
		if let Some(scan) = &*self.scan.borrow()
			&& let Some(&offset) = scan.offsets.get(&(raw / STRIDE)) {
			offsets.blocks.insert(raw / STRIDE, offset);
		}
		offsets.blocks.insert(0, ktr.records_start);
		offsets.load(ktr, q, Some(raw))
	}

	pub fn count(&self, ktr: &KtrFile, q: &Query) -> Result<u64> {
		self.offsets.borrow_mut().load(ktr, q, None)
	}

	pub fn restore_reverse(&self, q: &Query) -> Result<()> {
		if let Some(points) = q.pos.get(3) {
			let entries: Vec<(u64, u64)> = serde_json::from_value(points.clone())
				.map_err(|_| error("INVALID_CURSOR", "Invalid reverse record position"))?;
			self.offsets.borrow_mut().blocks.extend(entries);
		}
		Ok(())
	}

	pub fn reverse_points(&self, raw: u64) -> Value {
		let offsets = self.offsets.borrow();
		let mut block = raw / STRIDE;
		let mut points = Vec::new();
		while block > 0 {
			if let Some(offset) = offsets.blocks.get(&block) {
				points.push((block, offset));
			}
			block &= block - 1;
		}
		json!(points)
	}
}

pub(in crate::api) struct Location {
	pub raw_index: u64,
	pub byte_offset: u64,
	pub snapshots: Vec<u64>,
}

pub(in crate::api) fn locate(ctx: &Context, q: &Query, tid: u32, step: u64) -> Result<Option<Location>> {
	if !ctx.is_ktr() {
		return Ok(None);
	}
	let ktr = ctx.ktr()?;
	let cache = Mapping::get(ctx);
	let mut scan = cache.steps(ktr, q, tid, step)?;
	while !scan.done && scan.links.threads.get(&tid).is_none_or(|t| t.state.next <= step + 1) {
		scan.advance(q)?;
	}
	let thread = scan.links.threads.get(&tid).ok_or_else(outside)?;
	let (raw_index, snapshots) = thread.locate(step)?;
	drop(scan);
	Ok(Some(Location { raw_index, byte_offset: cache.offset(ktr, q, raw_index)?, snapshots }))
}

fn count_records(ktr: &KtrFile, q: &Query, group: Option<(u32, u32)>) -> Result<Links> {
	let mut scan = Scan::new(ktr, &Value::Null, View::Counts(group))?;
	while !scan.done {
		scan.advance(q)?;
	}
	Ok(scan.links)
}

pub(super) fn verify(ktr: &KtrFile, q: &Query, group: (u32, u32)) -> Result<(u64, u64, u64, u64)> {
	let links = count_records(ktr, q, Some(group))?;
	Ok((links.seen - links.snapshots - links.vectors, links.vectors, links.snapshots, links.snapshots - links.attached))
}

fn measure<'a>(ctx: &'a Context, q: &Query) -> Result<&'a (Value, Vec<u64>)> {
	let totals = &Mapping::get(ctx).totals;
	if let Some(value) = totals.get() {
		return Ok(value);
	}
	let mut links = count_records(ctx.ktr()?, q, None)?;
	links.unattached.sort_unstable();
	let data = json!({
		"raw_records":links.seen.to_string(),
		"non_snapshot_records":(links.seen - links.snapshots).to_string(),
		"vector_records":links.vectors.to_string(),
		"snapshots":links.snapshots.to_string(),
		"attached_snapshots":links.attached.to_string(),
		"unattached_snapshots":(links.snapshots - links.attached).to_string(),
		"instruction_steps":links.instructions.to_string()
	});
	Ok(totals.get_or_init(|| (data, links.unattached)))
}

pub(in crate::api) fn counts(ctx: &Context, q: &Query) -> Result<Value> {
	if !ctx.is_ktr() || q.flag("fast") {
		return Ok(json!({"raw_records":null, "non_snapshot_records":null, "vector_records":null, "snapshots":null,
			"attached_snapshots":null, "unattached_snapshots":null, "instruction_steps":null}));
	}
	Ok(measure(ctx, q)?.0.clone())
}

pub(in crate::api) fn unattached<'a>(ctx: &'a Context, q: &Query) -> Result<&'a [u64]> {
	Ok(&measure(ctx, q)?.1)
}
