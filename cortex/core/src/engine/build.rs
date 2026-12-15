use super::backing::{Backing, IndexWriter};
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};

use rayon::prelude::*;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::callgraph::{CallGraphBuilder, CallStep, StepCallMeta};
use super::filter_cache::Cache;
use super::filter_columns::{Builder, Packed};
use super::index::{TRACE_PAGE_SIZE, Thread, Workspace};
use super::parsed::{Block, EncodeInput, Encoder, Observation};
use super::reorder::ReorderQueue;
use super::strings::{self, Collector, TraceString};
use super::timeline::Clock;
use crate::arm64::{
	Disasm, disassemble,
	flow::{FlowKind, classify_flow},
};
use crate::error::{CortexError, Result};
use crate::format::{
	KTRACE_REC_FULL_REGS, KTRACE_REC_MEM_SNAP, KTRACE_RECORD_HDR_SIZE, KTRACE_REG_COUNT, decode_snap_accesses,
	read_u16_le, read_u32_le, read_u64_le, reader::KtrFile,
};
use crate::model::MemAccess;

type Registers = [u64; KTRACE_REG_COUNT];

pub(super) struct Record {
	pub timestamp: u64,
	pub pc: u64,
	mask: u64,
	tid: u32,
	pub insn: u32,
	pub cpu: u16,
	pub flags: u16,
	pub segment_start: bool,
	pub invocation: u32,
	values: SmallVec<[u64; 2]>,
}

impl Record {
	fn read(bytes: &[u8], mask: u64) -> Self {
		Self {
			timestamp: read_u64_le(bytes, 0),
			pc: read_u64_le(bytes, 8),
			mask,
			tid: read_u32_le(bytes, 0x18),
			insn: read_u32_le(bytes, 0x1c),
			cpu: read_u16_le(bytes, 0x20),
			flags: read_u16_le(bytes, 0x22),
			segment_start: false,
			invocation: read_u32_le(bytes, 0x24),
			values: bytes[KTRACE_RECORD_HDR_SIZE..]
				.as_chunks::<8>().0.iter().copied()
				.map(u64::from_le_bytes)
				.collect(),
		}
	}

	fn apply(&self, regs: &mut Registers, reset: bool) {
		if reset || self.flags & KTRACE_REC_FULL_REGS != 0 {
			regs.fill(0);
		}
		let mut mask = self.mask;
		for value in &self.values {
			let bit = mask.trailing_zeros() as usize;
			if bit < regs.len() {
				regs[bit] = *value;
			}
			mask &= mask - 1;
		}
	}

	fn changed_mask(&self) -> u64 {
		if self.flags & KTRACE_REC_FULL_REGS != 0 {
			(1 << KTRACE_REG_COUNT) - 1
		} else {
			self.mask & ((1 << KTRACE_REG_COUNT) - 1)
		}
	}

	fn x0(&self, previous: u64) -> u64 {
		if self.mask & 1 != 0 {
			self.values[0]
		} else if self.flags & KTRACE_REC_FULL_REGS != 0 {
			0
		} else {
			previous
		}
	}
	fn is_mem_snap(&self) -> bool {
		self.flags & KTRACE_REC_MEM_SNAP != 0
	}

	fn snap_accesses(&self) -> Vec<MemAccess> {
		decode_snap_accesses(self.pc, (self.insn & 0xffff) as usize, &self.values)
	}
}

struct Entry {
	record: Record,
	call: StepCallMeta,
	is_ret: bool,
	snaps: Vec<MemAccess>,
}

struct EncodedPage {
	tid: u32,
	block: Block,
	search: Option<Packed>,
	bytes: Vec<u8>,
	touched: FxHashMap<u64, u16>,
	observations: Vec<(u16, Observation)>,
}

struct Page {
	tid: u32,
	first_regs: Registers,
	last_post: Option<Registers>,
	last_mask: u64,
	rows: Vec<Entry>,
	vectors: super::vector_page::VectorPage,
}

impl Page {
	fn new(tid: u32, first_regs: Registers) -> Self {
		Self {
			tid,
			first_regs,
			last_post: None,
			last_mask: 0,
			rows: Vec::with_capacity(TRACE_PAGE_SIZE),
			vectors: Default::default(),
		}
	}

	fn encode(self, base: u64, searchable: bool) -> Result<EncodedPage> {
		let mut search = searchable.then(|| Builder::new(base, self.rows.len()));
		let mut encoder = Encoder::default();
		let mut regs = self.first_regs;
		let mut rows = self.rows.into_iter().peekable();
		let mut first = true;
		while let Some(entry) = rows.next() {
			let mut next_regs = regs;
			let mut same_inv = false;
			let (post, mask) = if let Some(next) = rows.peek() {
				same_inv = !next.record.segment_start;
				next.record.apply(&mut next_regs, next.record.invocation != entry.record.invocation);
				(same_inv.then_some(&next_regs), next.record.changed_mask())
			} else {
				(self.last_post.as_ref(), self.last_mask)
			};
			encoder.push(EncodeInput {
				step: &entry.record,
				pre: &regs,
				post,
				mask,
				reset: first,
				call: entry.call,
				return_insn: entry.is_ret,
				snaps: entry.snaps,
			}, search.as_mut())?;
			regs = next_regs;
			first = !same_inv;
		}
		let observations = std::mem::take(&mut encoder.observations);
		let (block, bytes, touched) = encoder.finish(self.vectors)?;
		Ok(EncodedPage {
			tid: self.tid,
			block,
			search: search.map(Builder::pack),
			bytes,
			touched,
			observations,
		})
	}
}

struct Cursor {
	regs: Registers,
	clock: Clock,
	pending: Option<Record>,
	vectors: crate::format::vectors::Tracker,
	pending_snaps: Vec<MemAccess>,
	pending_after_svc: bool,
	page: Page,
	step: u64,
}

impl Cursor {
	fn new(tid: u32) -> Self {
		Self {
			regs: [0; KTRACE_REG_COUNT],
			clock: Clock::default(),
			pending: None,
			vectors: Default::default(),
			pending_snaps: Vec::new(),
			pending_after_svc: false,
			page: Page::new(tid, [0; KTRACE_REG_COUNT]),
			step: 0,
		}
	}

	fn advance(
		&mut self,
		mut next: Option<Record>,
		ktr: &KtrFile,
		calls: &mut CallGraphBuilder,
		assembly: &mut FxHashMap<u32, Disasm>,
	) -> Result<Option<Page>> {
		if let Some(row) = next.as_ref().filter(|row| row.flags & crate::format::KTRACE_REC_VEC_REGS != 0) {
			self.vectors.apply((row.timestamp, row.pc, row.invocation), row.flags, row.insn, row.mask, &row.values)?;
			return Ok(None);
		}
		if let Some(snap) = next.as_ref().filter(|row| row.is_mem_snap()) {
			if let Some(pending) = self.pending.as_ref()
				&& pending.invocation == snap.invocation
				&& super::session::accepts_snapshot(pending.pc, pending.insn, pending.flags, self.pending_after_svc)
			{
				self.pending_snaps.extend(snap.snap_accesses());
			}
			return Ok(None);
		}
		let same_inv = self.pending.as_ref().zip(next.as_ref()).is_some_and(|(p, row)| p.invocation == row.invocation);
		if let Some(row) = &mut next {
			crate::format::mark_gap(&mut row.flags, same_inv && ktr.trailer.capture.source_integrity() != crate::model::Integrity::Complete);
			row.segment_start = !same_inv || row.flags & crate::format::DISCONTINUITY != 0;
		}
		let mut next_after_svc = false;
		if let Some(record) = self.pending.take() {
			let lookahead = next
				.as_ref()
				.filter(|row| !row.segment_start);
			let flow = classify_flow(record.pc, record.insn);
			next_after_svc = matches!(flow, FlowKind::Svc(_))
				&& lookahead.is_some_and(|v| v.pc == record.pc.wrapping_add(4));
			let call = calls.track(
				ktr,
				record.tid,
				&CallStep {
					step: self.step,
					pc: record.pc,
					flags: record.flags,
					invocation_id: record.invocation,
					flow,
					pre_regs: &self.regs,
					return_value: lookahead.map(|v| v.x0(self.regs[0])),
					next_pc: lookahead.map(|v| v.pc),
					next_flags: lookahead.map_or(0, |v| v.flags),
				},
			);
			if self.page.rows.is_empty() {
				self.page.first_regs = self.regs;
			}
			let is_ret = assembly
				.entry(record.insn)
				.or_insert_with(|| disassemble(record.insn))
				.mnemonic == "ret";
			self.clock.observe(self.step, record.timestamp, record.flags);
			self.page.vectors.push(self.page.rows.len(), self.vectors.state.as_ref());
			self.page.rows.push(Entry {
				record,
				call,
				is_ret,
				snaps: std::mem::take(&mut self.pending_snaps),
			});
			self.step += 1;
		}
		if let Some(row) = &next {
			self.vectors.begin((row.timestamp, row.pc, row.invocation), row.flags);
			row.apply(&mut self.regs, !same_inv);
		}
		let ready = self.page.rows.len() == TRACE_PAGE_SIZE
			|| (next.is_none() && !self.page.rows.is_empty());
		if ready && next.as_ref().is_some_and(|row| !row.segment_start) {
			self.page.last_post = Some(self.regs);
			self.page.last_mask = next.as_ref().unwrap().changed_mask();
		}
		self.pending = next;
		self.pending_after_svc = next_after_svc;
		Ok(ready.then(|| {
			self.clock.finish_block();
			let tid = self.page.tid;
			std::mem::replace(&mut self.page, Page::new(tid, self.regs))
		}))
	}
}

fn workers() -> &'static rayon::ThreadPool {
	static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
	POOL.get_or_init(|| {
		let n = std::thread::available_parallelism().map_or(1, |n| n.get());
		rayon::ThreadPoolBuilder::new()
			.num_threads(n.saturating_sub(2).clamp(1, 8))
			.build()
			.expect("trace decoder thread pool")
	})
}

fn write_pages(
	directory: &Path,
	receiver: mpsc::Receiver<Vec<Page>>,
	active: &mut Duration,
	cache: Option<&Cache>,
	base: u64,
	cancelled: &AtomicBool,
) -> Result<(BTreeMap<u32, Thread>, Backing, Vec<TraceString>)> {
	let mut writer = BufWriter::with_capacity(4 << 20, IndexWriter::new(directory)?);
	let mut threads = BTreeMap::<u32, Thread>::new();
	let mut offset = 0;
	let mut collectors = FxHashMap::<u32, Collector>::default();
	for pages in receiver {
		let started = Instant::now();
		if cancelled.load(Ordering::Relaxed) {
			return Err(CortexError::InvalidArg("load cancelled".into()));
		}
		let searchable = cache.is_some_and(Cache::writable);
		let results: Vec<_> = workers().install(|| {
			pages.into_par_iter().map(|p| p.encode(base, searchable)).collect()
		});
		for result in results {
			let EncodedPage {
				tid,
				mut block,
				search,
				bytes,
				touched,
				observations,
			} = result?;
			block.offset = offset;
			writer.write_all(&bytes)?;
			if let (Some(cache), Some(page)) = (cache, search) {
				cache.store(&block, page);
			}
			offset += bytes.len() as u64;
			let thread = threads.entry(tid).or_default();
			let collector = collectors.entry(tid).or_default();
			for (i, access) in observations {
				let step = thread.count + u64::from(i);
				match access {
					Observation::Access(access) => collector.observe(step, &access),
					Observation::Boundary(invocation) => {
						thread.segments.push(step);
						collector.boundary(step, invocation);
					}
				}
			}
			for (region, mask) in touched {
				thread
					.memory
					.entry(region)
					.or_default()
					.push((thread.blocks.len(), mask));
			}
			thread.count += block.count as u64;
			thread.blocks.push(block);
		}
		*active += started.elapsed();
	}
	let flush = Instant::now();
	writer.flush()?;
	let mut rows = Vec::new();
	for (tid, collector) in collectors {
		collector.finish(tid, &mut rows);
	}
	strings::sort(&mut rows);
	*active += flush.elapsed();
	Ok((
		threads,
		writer.into_inner().map_err(|e| e.into_error())?.backing,
		rows,
	))
}

pub(super) fn parse(
	ktr: &KtrFile,
	directory: &Path,
	progress: &AtomicU64,
	cancelled: &AtomicBool,
	cache: Option<&Cache>,
) -> Result<Workspace> {
	let mut input = ktr.record_stream()?;
	let mut assembly = FxHashMap::default();
	let mut calls = CallGraphBuilder::new();
	let mut cursors = FxHashMap::default();
	let mut reorder = ReorderQueue::new(super::DecodeOptions::default().reorder_window);
	let (tx, rx) = mpsc::sync_channel(1);
	let mut writing = Duration::ZERO;
	let mut waiting = Duration::ZERO;
	let mut parsing = Duration::ZERO;
	let (mut threads, backing, strings) = std::thread::scope(|scope| -> Result<_> {
		let writer = scope.spawn(|| write_pages(directory, rx, &mut writing, cache, ktr.header.module_base, cancelled));
		let started = Instant::now();
		let scan = (|| -> Result<()> {
			let mut send = |pages| -> Result<()> {
				let start = Instant::now();
				tx.send(pages).map_err(|_| CortexError::InvalidArg("decoder stopped".into()))?;
				waiting += start.elapsed();
				Ok(())
			};
			let mut batch = Vec::new();
			let mut enqueue = |page| -> Result<()> {
				batch.push(page);
				if batch.len() == 32 {
					send(std::mem::take(&mut batch))?;
				}
				Ok(())
			};
			let mut emit = |record: Record| -> Result<bool> {
				let cursor = cursors
					.entry(record.tid)
					.or_insert_with(|| Cursor::new(record.tid));
				if let Some(page) = cursor.advance(Some(record), ktr, &mut calls, &mut assembly)? {
					enqueue(page)?;
				}
				Ok(true)
			};
			let mut checkpoint = 0;
			while let Some(record) = input.read_record(Record::read)? {
				reorder.push_keyed(record.tid, record.timestamp, record, &mut emit)?;
				if input.position() >= checkpoint {
					progress.store(input.position(), Ordering::Relaxed);
					checkpoint = input.position() + (1 << 20);
					if cancelled.load(Ordering::Relaxed) {
						return Err(CortexError::InvalidArg("load cancelled".into()));
					}
				}
			}
			reorder.finish(&mut emit)?;
			for cursor in cursors.values_mut() {
				if let Some(page) = cursor.advance(None, ktr, &mut calls, &mut assembly)? {
					enqueue(page)?;
				}
			}
			send(batch)
		})();
		parsing = started.elapsed().saturating_sub(input.read_time() + waiting);
		drop(tx);
		let result = writer
			.join()
			.map_err(|_| CortexError::InvalidFormat("decoder thread stopped".into()))??;
		scan?;
		Ok(result)
	})?;
	for (tid, cursor) in cursors {
		if let Some(thread) = threads.get_mut(&tid) {
			thread.clock = cursor.clock.into();
		}
	}
	calls.close_frames();
	progress.store(ktr.file_bytes, Ordering::Relaxed);
	Ok(Workspace {
		timings: Some(super::index::BuildTimes {
			read_us: input.read_time().as_micros() as u64,
			parse_us: parsing.as_micros() as u64,
			queue_us: waiting.as_micros() as u64,
			writer_us: writing.as_micros() as u64,
		}),
		legacy_strings: Default::default(),
		string_rebuild: Default::default(),
		threads,
		calls,
		assembly,
		backing: Mutex::new(backing),
		strings,
		so: ktr
			.main_so
			.as_ref()
			.map(|s| s.static_segments.clone())
			.unwrap_or_default().into(),
	})
}
