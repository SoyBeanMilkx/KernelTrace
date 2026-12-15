use super::archive::{self, Archive};
use super::backing::Backing;
use super::flow_archive::FlowStore;
use super::call_search::CallSearch;
pub use super::call_search::{CallSearchPage, CallSearchRequest, CallSort};
use super::folded_calls::{FoldedBranch, FoldedCalls};
pub use super::folded_calls::FoldedCallPosition;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use super::callgraph::CallGraphBuilder;
use super::parsed::Block;
pub use super::memory::MemoryCell;
pub use super::filter::TraceFilter;
use super::strings::{StringFilter, StringScope, TraceString};
use super::so_strings::SoStrings;
use crate::arm64::Disasm;
use crate::error::{CortexError, Result};
use crate::format::elf::MainSoSymbols;
use crate::format::ksym::{KsymTable, SymbolStore};
use crate::format::reader::KtrFile;
use crate::model::{CallArgs, CallNode, MapRegionInfo, ThreadSummary, TraceSessionInfo, TraceStep};
use rustc_hash::FxHashMap;

pub const TRACE_PAGE_SIZE: usize = 1024;

struct ArgumentPage {
	tid: u32,
	block: usize,
	rows: Vec<[u64; 8]>,
}

impl ArgumentPage {
	fn read(data: &Workspace, tid: u32, block: usize) -> Result<Self> {
		let records = data.threads.get(&tid).and_then(|t| t.blocks.get(block))
			.ok_or_else(|| CortexError::InvalidFormat("Missing call site block".into()))?;
		let mut rows = Vec::with_capacity(records.count);
		let mut regs = [0; 8];
		for row in records.read(&data.backing, &data.assembly)? {
			if let Some(reset) = row.reset {
				regs.copy_from_slice(&reset[..8]);
			} else if rows.is_empty() {
				return Err(CortexError::InvalidFormat("Missing register baseline".into()));
			}
			rows.push(regs);
			for (i, after) in row.changes {
				if let Some(value) = regs.get_mut(i as usize) {
					*value = after;
				}
			}
		}
		Ok(Self { tid, block, rows })
	}
}

#[derive(Default, Serialize, serde::Deserialize)]
pub(super) struct Thread {
	#[serde(skip)]
	pub(super) rebuild_strings: bool,
	pub(super) blocks: Vec<Block>,
	pub(super) segments: Vec<u64>,
	#[serde(skip)]
	pub(super) clock: OnceLock<super::timeline::Clock>,
	#[serde(skip)]
	pub(super) repaired: OnceLock<super::legacy_memory::Directory>,
	#[serde(skip)]
	pub(super) memory_pages: OnceLock<Vec<u64>>,
	#[serde(skip)]
	pub(super) effects: OnceLock<super::memory::effects::EffectIndex>,
	pub(super) memory: FxHashMap<u64, Vec<(usize, u16)>>,
	pub(super) count: u64,
}

impl Thread {
	pub(super) fn valid(&self, data_len: u64) -> bool {
		self.segments.first() == Some(&0) && self.segments.is_sorted() && self.segments.last().is_some_and(|&v| v < self.count)
			&& self.blocks.len() as u64 == self.count.div_ceil(TRACE_PAGE_SIZE as u64)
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

#[derive(Default, Clone, Copy, Serialize)]
pub struct BuildTimes {
	pub read_us: u64,
	pub parse_us: u64,
	pub queue_us: u64,
	pub writer_us: u64,
}

pub(super) struct Workspace {
	pub(super) timings: Option<BuildTimes>,
	pub(super) threads: BTreeMap<u32, Thread>,
	pub(super) calls: CallGraphBuilder,
	pub(super) assembly: FxHashMap<u32, Disasm>,
	pub(super) backing: Mutex<Backing>,
	pub(super) strings: Vec<TraceString>,
	pub(super) legacy_strings: OnceLock<Vec<TraceString>>,
	pub(super) string_rebuild: Mutex<()>,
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
		self.step_block(tid, block, base, true, true)
	}
}

#[derive(Serialize)]
pub struct IndexStatus {
	pub threads: Vec<ThreadSummary>,
	pub clocks: BTreeMap<u32, bool>,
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

pub(super) enum Source {
	Ktr(Box<KtrFile>),
	Atr(Box<Archive>),
}

pub struct TraceIndex {
	source: Source,
	pub(super) flows: Mutex<FlowStore>,
	pub(super) search: OnceLock<super::filter_cache::Cache>,
	pub(super) names: std::sync::RwLock<super::annotations::Names>,
	session: TraceSessionInfo,
	maps: Vec<MapRegionInfo>,
	data: OnceLock<std::result::Result<Workspace, String>>,
	progress: AtomicU64,
	pub(super) cancelled: AtomicBool,
	string_filter: StringFilter,
	call_search: Mutex<CallSearch>,
	argument_page: Mutex<Option<ArgumentPage>>,
	pub(super) instances: Mutex<Option<super::profile::InstanceCache>>,
}

impl TraceIndex {
	pub fn new(ktr: KtrFile) -> Self {
		let session = ktr.session_info();
		let maps = ktr.trailer.maps.to_region_infos();
		Self::from_source(Source::Ktr(Box::new(ktr)), session, maps, FlowStore::default())
	}

	pub fn open_atr(path: &Path) -> Result<Self> {
		let (source, session, maps, flows) = Archive::open(path)?;
		let index = Self::from_source(source, session, maps, flows);
		index.notebook()?;
		Ok(index)
	}

	pub fn open_cached_atr(path: &Path, ktr: &KtrFile) -> Result<Option<Self>> {
		let Some(origin) = &ktr.origin else { return Ok(None) };
		let Some((source, session, maps, flows)) = Archive::cached(path, origin)? else { return Ok(None) };
		Ok((flows.version == Some(5)).then(|| Self::from_source(source, session, maps, flows)))
	}

	fn from_source(source: Source, session: TraceSessionInfo, maps: Vec<MapRegionInfo>, flows: FlowStore) -> Self {
		Self {
			source,
			flows: Mutex::new(flows),
			search: OnceLock::new(),
			names: Default::default(),
			session,
			maps,
			data: OnceLock::new(),
			progress: AtomicU64::new(0),
			cancelled: AtomicBool::new(false),
			string_filter: StringFilter::default(),
			call_search: Mutex::default(),
			argument_page: Mutex::default(),
			instances: Mutex::default(),
		}
	}

	pub fn archive_version(&self) -> Option<u8> { self.flows.lock().unwrap().version }

	pub fn session(&self) -> TraceSessionInfo {
		self.session.clone()
	}
	pub fn map_regions(&self) -> &[MapRegionInfo] { &self.maps }
	pub fn session_info(&self) -> &TraceSessionInfo { &self.session }

	pub fn nodes(&self, tid: u32) -> Result<&[CallNode]> {
		let data = self.workspace()?;
		if !data.threads.contains_key(&tid) {
			return Err(CortexError::InvalidArg("Unknown thread".into()));
		}
		Ok(data.calls.nodes(tid))
	}

	pub fn segments(&self, tid: u32) -> Result<&[u64]> {
		self.workspace()?.threads.get(&tid).map(|thread| thread.segments.as_slice())
			.ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))
	}

	pub fn alias(&self, node: &CallNode) -> Option<String> {
		self.names.read().unwrap().alias(node).map(str::to_owned)
	}

	pub fn trace_strings(&self) -> Result<&[TraceString]> {
		self.trace_strings_checked(|| self.cancelled.load(Ordering::Relaxed))
	}

	pub fn ktr(&self) -> Option<&KtrFile> {
		match &self.source {
			Source::Ktr(file) => Some(file),
			Source::Atr(_) => None,
		}
	}

	pub fn embedded_symbols(&self) -> Option<&SymbolStore> {
		match &self.source {
			Source::Ktr(file) => Some(&file.trailer.symbols),
			Source::Atr(archive) => archive.symbols.embedded.as_ref(),
		}
	}

	pub fn supplemental_symbols(&self) -> &SymbolStore {
		match &self.source {
			Source::Ktr(file) => &file.supplements,
			Source::Atr(archive) => &archive.symbols.supplements,
		}
	}

	pub fn attach_symbol_file(&mut self, path: &Path) -> Result<()> {
		let name = path.file_name().and_then(|p| p.to_str())
			.ok_or_else(|| CortexError::InvalidArg("Expected an SO filename".into()))?;
		if self.data.get().is_some() {
			return Err(CortexError::InvalidArg("Attach symbols before indexing".into()));
		}
		if let Source::Ktr(file) = &mut self.source {
			return file.attach_so(path);
		}
		let table = MainSoSymbols::load_file(path, name)?.functions
			.ok_or_else(|| CortexError::InvalidArg(format!("No functions in {name}")))?;
		self.attach_module_symbols(table)
	}

	pub fn attach_module_symbols(&mut self, table: KsymTable) -> Result<()> {
		if self.data.get().is_some() || table.is_empty() {
			return Err(CortexError::InvalidArg("Attach a non-empty symbol table before indexing".into()));
		}
		let name = &table.so_name;
		let main = self.session.module_name.rsplit('/').next() == Some(name.as_str());
		table.validate_attachment(
			self.maps.iter().map(|m| m.path.as_str()),
			self.embedded_symbols().and_then(|s| s.get(name)),
			self.supplemental_symbols().get(name),
			main,
		)?;
		match &mut self.source {
			Source::Ktr(file) => file.supplements.insert(table),
			Source::Atr(archive) => archive.symbols.supplements.insert(table),
		}
		self.flows.lock().unwrap().archived = false;
		Ok(())
	}

	pub fn archived_main_so(&self) -> Option<&MainSoSymbols> {
		match &self.source {
			Source::Ktr(_) => None,
			Source::Atr(archive) => archive.symbols.main.as_ref(),
		}
	}

	pub fn has_bound_symbols(&self) -> bool {
		matches!(&self.source, Source::Atr(archive) if !archive.symbols.bound.is_empty())
	}

	pub fn bind_symbol_source(&mut self, source: KtrFile) -> Result<()> {
		let Source::Atr(archive) = &mut self.source else {
			return Err(CortexError::InvalidArg("Symbol source requires ATR v5".into()));
		};
		let mut session = source.session_info();
		session.path.clone_from(&self.session.path);
		let symbols = &mut archive.symbols;
		if session != self.session || source.trailer.maps.to_region_infos() != self.maps
			|| symbols.embedded.as_ref().is_some_and(|tables| tables != &source.trailer.symbols) {
			return Err(CortexError::InvalidArg("KTR does not match the ATR symbol source".into()));
		}
		if symbols.embedded.is_none() {
			symbols.embedded = Some(source.trailer.symbols);
			symbols.bound = source.trailer.raw_sym_blobs;
		}
		Ok(())
	}

	pub fn static_byte(&self, va: u64) -> Option<u8> {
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

	pub fn string_page(
		&self,
		query: &str,
		start: usize,
		count: usize,
	) -> Result<(usize, Vec<&TraceString>)> {
		self.scoped_strings(None, query, start, count)
	}

	pub fn scoped_strings(
		&self,
		scope: Option<(u32, Option<[u64; 2]>)>,
		query: &str,
		start: usize,
		count: usize,
	) -> Result<(usize, Vec<&TraceString>)> {
		self.string_results(scope, None, query, start, count)
	}

	pub fn string_results(
		&self,
		scope: Option<(u32, Option<[u64; 2]>)>,
		call: Option<u32>,
		query: &str,
		start: usize,
		count: usize,
	) -> Result<(usize, Vec<&TraceString>)> {
		let rows = self.trace_strings()?;
		let (window, includes) = self.string_window(rows, scope, call)?;
		let key = scope.map(|(tid, range)| StringScope { tid, range: range.unwrap_or([0, u64::MAX]), call });
		Ok(self.string_filter.page(&rows[window], key, query, start, count, |s| {
			includes(s.step) && s.text.contains(query)
		}))
	}

	pub fn string_window(
		&self,
		rows: &[TraceString],
		scope: Option<(u32, Option<[u64; 2]>)>,
		self_call: Option<u32>,
	) -> Result<(std::ops::Range<usize>, impl Fn(u64) -> bool + '_)> {
		let mut window = 0..rows.len();
		let mut nodes = &[][..];
		if let Some((tid, range)) = scope {
			let [mut first, mut end] = range.unwrap_or([0, u64::MAX]);
			if let Some(id) = self_call {
				nodes = self.nodes(tid)?;
				let node = nodes.get(id as usize).ok_or_else(|| CortexError::InvalidArg("Unknown call".into()))?;
				first = first.max(node.body_start());
				end = end.min(node.end_step.saturating_add(1));
			}
			let bound = |step| rows.partition_point(|s| (s.tid, s.step) < (tid, step));
			window = bound(first)..bound(end.max(first));
		}
		Ok((window, move |step| {
			let Some(owner) = self_call else { return true };
			let mut current = nodes[..nodes.partition_point(|n| n.start_step < step)].last();
			while let Some(node) = current.filter(|n| n.id > owner) {
				if node.end_step >= step {
					return false;
				}
				current = node.parent_id.and_then(|id| nodes.get(id as usize));
			}
			true
		}))
	}

	pub fn needs_archive(&self) -> bool {
		self.data.get().is_some_and(|data| data.is_ok()) && !self.flows.lock().unwrap().archived
	}

	pub fn save_atr(&self, path: &Path) -> Result<()> {
		let data = self.workspace()?;
		let size = data.backing.lock().unwrap().len();
		let (tmp, attachments) = archive::save(
			path,
			size,
			&self.session,
			&self.maps,
			data,
			&self.source,
			&self.cancelled,
		)?;
		Ok(self.flows.lock().unwrap().finish_save(tmp, path, attachments, &self.cancelled)?)
	}

	pub fn saved_control_flow(&self, tid: u32, call: u32, version: u32) -> Result<Option<String>> {
		if (tid, call) == (u32::MAX, u32::MAX) { return Ok(None); }
		Ok(self.flows.lock().unwrap().get((tid, call, version))?)
	}

	pub fn store_control_flow(&self, tid: u32, call: u32, version: u32, graph: String) -> Result<()> {
		if self.workspace()?.calls.node(tid, call).is_none() {
			return Err(CortexError::InvalidArg("Unknown function invocation".into()));
		}
		Ok(self.flows.lock().unwrap().put((tid, call, version), graph)?)
	}

	pub fn build_times(&self) -> Option<BuildTimes> {
		self.data.get()?.as_ref().ok()?.timings
	}

	pub fn indexed_bytes(&self) -> u64 {
		self.progress.load(Ordering::Relaxed)
	}

	pub fn cancel(&self) {
		self.cancelled.store(true, Ordering::Relaxed);
	}
	pub fn build(&self) {
		self.build_in(&std::env::temp_dir());
	}

	pub fn prepare(&self) -> Result<()> {
		if self.data.get().is_none() {
			let parsed = self.parse(&std::env::temp_dir())?;
			let _ = self.data.set(Ok(parsed));
		}
		self.workspace().map(|_| ())
	}

	pub fn reset_cancellation(&self) {
		self.cancelled.store(false, Ordering::Relaxed);
	}

	pub fn build_in(&self, directory: &Path) {
		self.data.get_or_init(|| {
			self.search.get_or_init(|| super::filter_cache::Cache::new(directory));
			self.parse(directory).map_err(|e| e.to_string())
		});
	}

	fn parse(&self, directory: &Path) -> Result<Workspace> {
		let mut data = match &self.source {
			Source::Ktr(ktr) => super::build::parse(ktr, directory, &self.progress, &self.cancelled, self.search.get())?,
			Source::Atr(archive) => archive.restore(&self.cancelled)?,
		};
		if let Source::Atr(archive) = &self.source {
			data.calls.restore_symbols(&archive.symbols);
		}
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
			clocks: BTreeMap::new(),
			done: self.data.get().is_some(),
			indexed_bytes: self.indexed_bytes(),
			phase: match self.source {
				Source::Ktr(_) => "parsing",
				Source::Atr(_) => "restoring",
			},
			error: None,
		};
		match self.data.get() {
			Some(Ok(data)) => {
				for (&tid, thread) in &data.threads {
					if let Some(clock) = thread.clock.get() {
						status.clocks.insert(tid, clock.usable());
					}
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

	pub fn call_arguments(&self, node: &CallNode) -> Result<[u64; 8]> {
		let prefix = match node.args {
			CallArgs::Registers(regs) => return Ok(regs),
			CallArgs::Archived(regs) => regs,
		};
		let tid = node.tid;
		let block = node.start_step as usize / TRACE_PAGE_SIZE;
		let mut cache = self.argument_page.lock().unwrap();
		let page = match &*cache {
			Some(page) if (page.tid, page.block) == (tid, block) => page,
			_ => cache.insert(ArgumentPage::read(self.workspace()?, tid, block)?),
		};
		page.rows.get(node.start_step as usize % TRACE_PAGE_SIZE)
			.filter(|regs| regs[..4] == prefix).copied()
			.ok_or_else(|| CortexError::InvalidFormat("Inconsistent call site registers".into()))
	}

	fn fill_arguments<'a>(&self, calls: impl IntoIterator<Item = &'a mut CallNode>) -> Result<()> {
		for node in calls {
			node.args = CallArgs::Registers(self.call_arguments(node)?);
		}
		Ok(())
	}

	pub fn call_at_step(&self, tid: u32, step: u64, active: u32) -> Result<Option<CallNode>> {
		let calls = &self.workspace()?.calls;
		let mut node = super::callgraph::target_at(calls.nodes(tid), step, active).cloned();
		self.fill_arguments(&mut node)?;
		Ok(node)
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
		search.update(calls, &CallSearchRequest {tid, query:text.into(), fold_libraries:folded, sort:CallSort::Call, start,count,stride:1,call_id,range:None}, &self.names.read().unwrap());
		let mut page = search.page(calls, start, count, 1, call_id, |node| node);
		drop(search);
		self.fill_arguments(&mut page.rows)?;
		Ok(page)
	}

	pub fn sorted_calls(&self, request: &CallSearchRequest) -> Result<CallSearchPage<CallRow>> {
		let data = self.workspace()?;
		let view = request.fold_libraries.then(|| data.calls.folded(request.tid)).flatten();
		let mut search = self.call_search.lock().unwrap();
		let names = self.names.read().unwrap();
		search.update(&data.calls, request, &names);
		let mut page = search.page(&data.calls, request.start, request.count, request.stride, request.call_id, |node| data.call_row(node, view, &names));
		drop(names);
		drop(search);
		self.fill_arguments(page.rows.iter_mut().map(|row| &mut row.node))?;
		Ok(page)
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
		let mut rows: Vec<_> = (start..total)
			.step_by(stride.max(1) as usize)
			.take(count as usize)
			.filter_map(|i| {
				data.calls
					.node(tid, folded.map_or(i, |f| f.ids[i as usize]))
			})
			.map(|node| data.call_row(node, folded, &names))
			.collect();
		drop(names);
		self.fill_arguments(rows.iter_mut().map(|row| &mut row.node))?;
		Ok(rows)
	}
}
