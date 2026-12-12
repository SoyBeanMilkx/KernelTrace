use super::archive::{self, Archive};
use super::backing::Backing;
use super::flow_archive::FlowStore;
use super::call_search::CallSearch;
pub use super::call_search::{CallSearchPage, CallSort};
use super::folded_calls::{FoldedBranch, FoldedCalls};
pub use super::folded_calls::FoldedCallPosition;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::callgraph::CallGraphBuilder;
use super::parsed::Block;
use super::strings::{self, StringFilter, TraceString};
use super::so_strings::SoStrings;
use crate::arm64::Disasm;
use crate::error::{CortexError, Result};
use crate::format::{KTRACE_REG_COUNT, reader::KtrFile};
use crate::model::{CallNode, MapRegionInfo, ThreadSummary, TraceSessionInfo, TraceStep};
use rustc_hash::FxHashMap;

pub const TRACE_PAGE_SIZE: usize = 1024;

#[derive(Default, Serialize, serde::Deserialize)]
pub(super) struct Thread {
	pub(super) blocks: Vec<Block>,
	pub(super) memory: FxHashMap<u64, Vec<(usize, u16)>>,
	pub(super) count: u64,
}

impl Thread {
	pub(super) fn valid(&self, data_len: u64) -> bool {
		self.blocks.len() as u64 == self.count.div_ceil(TRACE_PAGE_SIZE as u64)
			&& self.blocks.iter().enumerate().all(|(i, block)| {
				let count = (self.count - (i * TRACE_PAGE_SIZE) as u64).min(TRACE_PAGE_SIZE as u64)
					as usize;
				block.valid(count, data_len)
			}) && self
			.memory
			.values()
			.all(|list| list.iter().all(|&(i, _)| i < self.blocks.len()))
	}
}

pub(super) struct Workspace {
	pub(super) threads: BTreeMap<u32, Thread>,
	pub(super) calls: CallGraphBuilder,
	pub(super) assembly: FxHashMap<u32, Disasm>,
	pub(super) backing: Mutex<Backing>,
	pub(super) strings: OnceLock<std::result::Result<Vec<TraceString>, String>>,
	pub(super) so: std::sync::RwLock<SoStrings>,
}

impl Workspace {
	fn call_row(&self, node: CallNode, folded: Option<&FoldedCalls>, names: &super::annotations::Names) -> CallRow {
		let branch = folded.map(|f| FoldedBranch { parent_id: f.parent(node.id), depth: f.depths[node.id as usize] });
		let caller_name = branch.as_ref().map_or(node.parent_id, |b| b.parent_id)
			.and_then(|id| self.calls.nodes(node.tid).get(id as usize))
			.map(|caller| names.name(caller).to_owned());
		let (has_children, continuing_depths) = self.calls.branches(&node, folded);
		CallRow {
			folded_branch: branch,
			folded_library_calls: folded.map_or(0, |f| f.hidden[node.id as usize]),
			node,
			caller_name,
			has_children,
			continuing_depths,
		}
	}

	pub(super) fn steps(&self, tid: u32, block: usize, base: u64) -> Result<Vec<TraceStep>> {
		let Some(records) = self.threads.get(&tid).and_then(|t| t.blocks.get(block)) else {
			return Ok(Vec::new());
		};
		let mut regs = [0; KTRACE_REG_COUNT];
		Ok(records
			.read(&self.backing, &self.assembly)?
			.into_iter()
			.enumerate()
			.map(|(i, mut row)| {
				let step = (block * TRACE_PAGE_SIZE + i) as u64;
				if row.target.is_some() && let Some(label) = self.calls.jni_label(tid, step) {
					row.target = Some(label.to_owned());
				}
				row.expand(tid, step, base, &self.assembly, &mut regs)
			})
			.collect())
	}
}

#[derive(Serialize)]
pub struct IndexStatus {
	pub threads: Vec<ThreadSummary>,
	pub indexed_bytes: u64,
	pub phase: &'static str,
	pub done: bool,
	pub error: Option<String>,
}

#[derive(Serialize)]
pub struct CallRow {
	#[serde(flatten)]
	pub node: CallNode,
	pub caller_name: Option<String>,
	pub has_children: bool,
	pub continuing_depths: Vec<u16>,
	pub folded_library_calls: u32,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub folded_branch: Option<FoldedBranch>,
}

enum Source {
	Ktr(Box<KtrFile>),
	Atr(Archive),
}

pub struct TraceIndex {
	source: Source,
	pub(super) flows: Mutex<FlowStore>,
	pub(super) names: std::sync::RwLock<super::annotations::Names>,
	session: TraceSessionInfo,
	maps: Vec<MapRegionInfo>,
	data: OnceLock<std::result::Result<Workspace, String>>,
	progress: AtomicU64,
	pub(super) cancelled: AtomicBool,
	string_filter: StringFilter,
	call_search: Mutex<CallSearch>,
}

impl TraceIndex {
	pub fn new(ktr: KtrFile) -> Self {
		let session = ktr.session_info();
		let maps = ktr.trailer.maps.to_region_infos();
		Self::from_source(Source::Ktr(Box::new(ktr)), session, maps, FlowStore::default())
	}

	pub fn open_atr(path: &Path) -> Result<Self> {
		let (archive, session, maps, flows) = Archive::open(path)?;
		let index = Self::from_source(Source::Atr(archive), session, maps, flows);
		index.notebook()?;
		Ok(index)
	}

	fn from_source(source: Source, session: TraceSessionInfo, maps: Vec<MapRegionInfo>, flows: FlowStore) -> Self {
		Self {
			source,
			flows: Mutex::new(flows),
			names: Default::default(),
			session,
			maps,
			data: OnceLock::new(),
			progress: AtomicU64::new(0),
			cancelled: AtomicBool::new(false),
			string_filter: StringFilter::default(),
			call_search: Mutex::default(),
		}
	}

	pub fn session(&self) -> TraceSessionInfo {
		self.session.clone()
	}
	pub(super) fn map_regions(&self) -> &[MapRegionInfo] { &self.maps }
	pub(super) fn session_info(&self) -> &TraceSessionInfo { &self.session }
	pub(super) fn static_byte(&self, va: u64) -> Option<u8> {
		let data = self.workspace().ok()?;
		let rel = (va & 0x00ff_ffff_ffff_ffff).checked_sub(self.session.module_base)?;
		for seg in &data.so.read().unwrap().image.read_only {
			if let Some(off) = rel.checked_sub(seg.offset)
				&& (off as usize) < seg.bytes.len()
			{
				return Some(seg.bytes[off as usize]);
			}
		}
		None
	}

	fn strings(&self) -> Result<&[TraceString]> {
		let data = self.workspace()?;
		data.strings
			.get_or_init(|| strings::recover(data, &self.cancelled).map_err(|e| e.to_string()))
			.as_deref()
			.map_err(|e| CortexError::InvalidFormat(e.clone()))
	}

	pub fn string_page(
		&self,
		query: &str,
		start: usize,
		count: usize,
	) -> Result<(usize, Vec<&TraceString>)> {
		Ok(self.string_filter.page(self.strings()?, query, start, count, |s| &s.text))
	}

	pub fn save_atr(&self, path: &Path) -> Result<()> {
		let data = self.workspace()?;
		let size = data.backing.lock().unwrap().len();
		let tmp = archive::save(
			path,
			size,
			&self.session,
			&self.maps,
			data,
			self.strings()?,
			&self.cancelled,
		)?;
		Ok(self.flows.lock().unwrap().finish_save(tmp, path, &self.cancelled)?)
	}

	pub fn saved_control_flow(&self, tid: u32, call: u32, version: u32) -> Result<Option<String>> {
		if (tid, call, version) == super::annotations::DOCUMENT { return Ok(None); }
		Ok(self.flows.lock().unwrap().get((tid, call, version))?)
	}

	pub fn store_control_flow(&self, tid: u32, call: u32, version: u32, graph: String) -> Result<()> {
		if self.workspace()?.calls.node(tid, call).is_none() {
			return Err(CortexError::InvalidArg("Unknown function invocation".into()));
		}
		Ok(self.flows.lock().unwrap().put((tid, call, version), graph)?)
	}

	pub fn cancel(&self) {
		self.cancelled.store(true, Ordering::Relaxed);
	}
	pub fn build(&self) {
		self.build_in(&std::env::temp_dir());
	}

	pub fn build_in(&self, directory: &Path) {
		self.data
			.get_or_init(|| self.parse(directory).map_err(|e| e.to_string()));
	}

	fn parse(&self, directory: &Path) -> Result<Workspace> {
		let mut data = match &self.source {
			Source::Ktr(ktr) => super::build::parse(ktr, directory, &self.progress, &self.cancelled)?,
			Source::Atr(archive) => archive.restore(&self.cancelled)?,
		};
		super::jni::resolve(&mut data, &self.maps, self.session.module_base, &self.cancelled)?;
		Ok(data)
	}

	pub(super) fn workspace(&self) -> Result<&Workspace> {
		match self.data.get() {
			Some(Ok(data)) => Ok(data),
			Some(Err(error)) => Err(CortexError::InvalidFormat(error.clone())),
			None => Err(CortexError::InvalidArg("trace is loading".into())),
		}
	}

	pub fn status(&self) -> IndexStatus {
		let mut status = IndexStatus {
			threads: Vec::new(),
			done: self.data.get().is_some(),
			indexed_bytes: self.progress.load(Ordering::Relaxed),
			phase: match self.source {
				Source::Ktr(_) => "parsing",
				Source::Atr(_) => "restoring",
			},
			error: None,
		};
		match self.data.get() {
			Some(Ok(data)) => {
				for (&tid, thread) in &data.threads {
					let (call_count, ext_call_count) = data.calls.counts(tid);
					status.threads.push(ThreadSummary {
						tid,
						step_count: thread.count,
						call_count,
						ext_call_count,
					});
				}
			}
			Some(Err(error)) => status.error = Some(error.clone()),
			None => {}
		}
		status
	}

	pub fn steps(&self, tid: u32, block: usize) -> Result<Vec<TraceStep>> {
		self.workspace()?.steps(tid, block, self.session.module_base)
	}

	pub fn call_rows(&self, tid: u32, start: u32, count: u32) -> Result<Vec<CallRow>> {
		self.call_samples(tid, start, count, 1)
	}

	pub fn call_at_step(&self, tid: u32, step: u64, active: u32) -> Result<Option<CallNode>> {
		let calls = &self.workspace()?.calls;
		let nodes = calls.nodes(tid);
		let end = nodes.partition_point(|node| node.start_step <= step);
		let exact = nodes[..end].last().filter(|node| node.start_step == step && node.parent_id.is_some());
		let trampoline = nodes.get(active as usize).filter(|node| node.is_external && (node.start_step..=node.end_step).contains(&step));
		Ok(exact.or(trampoline).and_then(|node| calls.node(tid, node.id)))
	}

	pub fn search_calls(
		&self,
		tid: u32,
		text: &str,
		folded: bool,
		start: usize,
		count: usize,
		call_id: Option<u32>,
	) -> Result<CallSearchPage> {
		let calls = &self.workspace()?.calls;
		let mut search = self.call_search.lock().unwrap();
		search.update(calls, tid, folded, text, CallSort::Call, &self.names.read().unwrap());
		Ok(search.page(calls, start, count, call_id, |node| node))
	}

	pub fn sorted_calls(
		&self, tid: u32, text: &str, folded: bool, sort: CallSort,
		start: usize, count: usize, call_id: Option<u32>,
	) -> Result<CallSearchPage<CallRow>> {
		let data = self.workspace()?;
		let view = folded.then(|| data.calls.folded(tid)).flatten();
		let mut search = self.call_search.lock().unwrap();
		let names = self.names.read().unwrap();
		search.update(&data.calls, tid, folded, text, sort, &names);
		Ok(search.page(&data.calls, start, count, call_id, |node| data.call_row(node, view, &names)))
	}

	pub fn call_samples(
		&self,
		tid: u32,
		start: u32,
		count: u32,
		stride: u32,
	) -> Result<Vec<CallRow>> {
		self.graph_calls(tid, start, count, stride, false)
	}

	pub fn folded_call_position(&self, tid: u32, id: Option<u32>) -> Result<FoldedCallPosition> {
		Ok(self.workspace()?.calls.folded_position(tid, id))
	}

	pub fn graph_calls(
		&self,
		tid: u32,
		start: u32,
		count: u32,
		stride: u32,
		fold_libraries: bool,
	) -> Result<Vec<CallRow>> {
		let data = self.workspace()?;
		let folded = if fold_libraries {
			data.calls.folded(tid)
		} else {
			None
		};
		let total = folded.map_or_else(|| data.calls.counts(tid).0, |f| f.ids.len() as u32);
		let names = self.names.read().unwrap();
		Ok((start..total)
			.step_by(stride.max(1) as usize)
			.take(count as usize)
			.filter_map(|i| {
				data.calls
					.node(tid, folded.map_or(i, |f| f.ids[i as usize]))
			})
			.map(|node| data.call_row(node, folded, &names))
			.collect())
	}
}

struct Matches {
	block: usize,
	first: u64,
	bits: Vec<u64>,
}

pub struct TraceFilter {
	tid: u32,
	pub count: u64,
	matches: Vec<Matches>,
}

impl TraceFilter {
	pub fn position(&self, step: u64) -> Option<u64> {
		let block = usize::try_from(step / TRACE_PAGE_SIZE as u64).ok()?;
		let index = self.matches.binary_search_by_key(&block, |entry| entry.block).ok()?;
		let entry = &self.matches[index];
		let offset = step as usize % TRACE_PAGE_SIZE;
		let word = *entry.bits.get(offset / 64)?;
		let bit = 1u64 << (offset % 64);
		if word & bit == 0 { return None; }
		Some(entry.first + entry.bits[..offset / 64].iter().map(|w| u64::from(w.count_ones())).sum::<u64>()
			+ u64::from((word & (bit - 1)).count_ones()))
	}
}

impl TraceIndex {
	pub fn filter(
		&self,
		tid: u32,
		kind: &str,
		text: &str,
		start: u64,
		end: u64,
		cancelled: impl Fn() -> bool,
	) -> Result<TraceFilter> {
		let data = self.workspace()?;
		let mut view = TraceFilter {
			tid,
			count: 0,
			matches: Vec::new(),
		};
		let Some(thread) = data.threads.get(&tid) else {
			return Ok(view);
		};
		let category = match kind {
			"all" => None,
			"calls" => Some(0),
			"mem" => Some(1),
			"svc" => Some(2),
			"events" => Some(3),
			_ => return Err(CortexError::InvalidArg("unknown trace filter".into())),
		};
		let query = text.trim().to_lowercase();
		for (block_id, block) in thread
			.blocks
			.iter()
			.enumerate()
			.skip(start as usize / TRACE_PAGE_SIZE)
		{
			if cancelled() || self.cancelled.load(Ordering::Relaxed) {
				return Err(CortexError::InvalidArg("search cancelled".into()));
			}
			let base = (block_id * TRACE_PAGE_SIZE) as u64;
			if base >= end {
				break;
			}
			let mut bits = match category {
				Some(i) => block.categories[i].clone(),
				None => vec![u64::MAX; block.count.div_ceil(64)],
			};
			if bits.is_empty() {
				continue;
			}
			let lo = start.saturating_sub(base) as usize;
			let hi = block.count.min((end - base) as usize);
			for (word, value) in bits.iter_mut().enumerate() {
				let first = (word * 64) as u64;
				let left = (lo as u64).saturating_sub(first).min(64) as u32;
				let right = (hi as u64).saturating_sub(first).min(64) as u32;
				*value &= u64::MAX.checked_shl(left).unwrap_or(0)
					& u64::MAX.checked_shr(64 - right).unwrap_or(0);
			}
			if !query.is_empty() && bits.iter().any(|&word| word != 0) {
				for (i, row) in block
					.read(&data.backing, &data.assembly)?
					.iter()
					.enumerate()
				{
					let Some(word) = bits.get_mut(i / 64) else {
						break;
					};
					let bit = 1u64 << (i % 64);
					if *word & bit == 0 {
						continue;
					}
					let op = &data.assembly[&row.insn];
					let addr = |v: u64| format!("{v:#x}").contains(&query);
					let matched = op.mnemonic.contains(&query)
						|| op.operands.to_lowercase().contains(&query)
						|| addr(row.pc) || addr(
						row.pc.saturating_sub(self.session.module_base),
					) || row.target.as_deref().is_some_and(|original| {
						original.to_lowercase().contains(&query)
							|| data.calls.jni_label(tid, base + i as u64)
								.is_some_and(|name| name.to_lowercase().contains(&query))
					})
						|| row.svc.as_ref().is_some_and(|s| {
							s.name.contains(&query) || s.number.to_string() == query
						}) || row.changes.iter().any(|&(r, v)| {
						crate::arm64::reg_name(r as usize)
							.to_lowercase()
							.contains(&query) || addr(v)
					}) || row.mem.iter().any(|m| addr(m.addr) || addr(m.value));
					if !matched {
						*word &= !bit;
					}
				}
			}
			let count = bits.iter().map(|w| w.count_ones() as u64).sum::<u64>();
			if count != 0 {
				view.matches.push(Matches {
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
			let first_block = view.matches.partition_point(|m| m.first <= start) - 1;
			for entry in &view.matches[first_block..] {
				let mut ordinal = entry.first;
				let block = self.steps(tid, entry.block)?;
				for (i, row) in block.into_iter().enumerate() {
					if entry
						.bits
						.get(i / 64)
						.is_some_and(|w| *w & (1 << (i % 64)) != 0)
					{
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

#[derive(Serialize)]
pub struct MemoryCell {
	pub offset: usize,
	pub address: u64,
	pub value: u8,
	pub step: u64,
	pub write: bool,
}

impl TraceIndex {
	pub fn memory(&self, tid: u32, step: u64, base: u64, size: usize) -> Result<Vec<MemoryCell>> {
		let data = self.workspace()?;
		let Some(thread) = data.threads.get(&tid) else {
			return Ok(Vec::new());
		};
		if size == 0 || step >= thread.count {
			return Ok(Vec::new());
		}
		let last = base.saturating_add((size - 1) as u64);
		let block = step as usize / TRACE_PAGE_SIZE;
		let mut cells = BTreeMap::new();
		let read_block = |id: usize, cells: &mut BTreeMap<u64, MemoryCell>| -> Result<()> {
			let records = thread.blocks[id].read(&data.backing, &data.assembly)?;
			for (i, row) in records.iter().enumerate().rev() {
				let here = (id * TRACE_PAGE_SIZE + i) as u64;
				if here > step {
					continue;
				}
				for m in row.mem.iter().rev() {
					for i in 0..m.size {
						let address = m.addr.wrapping_add(i as u64);
						if (base..=last).contains(&address) {
							cells.entry(address).or_insert_with(|| MemoryCell {
								offset: (address - base) as usize,
								address,
								value: (m.value >> (i * 8)) as u8,
								step: here,
								write: m.is_write,
							});
						}
					}
				}
			}
			Ok(())
		};
		read_block(block, &mut cells)?;
		let mut history = std::collections::BTreeSet::new();
		for region in (base >> 4)..=(last >> 4) {
			let Some(list) = thread.memory.get(&region) else {
				continue;
			};
			let mut needed = 0u16;
			for i in 0..16 {
				let address = (region << 4) + i;
				if (base..=last).contains(&address) && !cells.contains_key(&address) {
					needed |= 1 << i;
				}
			}
			for &(id, mask) in list[..list.partition_point(|&(id, _)| id < block)]
				.iter()
				.rev()
			{
				if needed == 0 {
					break;
				}
				if mask & needed != 0 {
					history.insert(id);
					needed &= !mask;
				}
			}
		}
		for id in history.into_iter().rev() {
			read_block(id, &mut cells)?;
		}
		Ok(cells.into_values().collect())
	}
}
