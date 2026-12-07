use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use crate::engine::callgraph::{CallGraphBuilder, StepCallMeta};
use crate::engine::reorder::ReorderQueue;
use crate::engine::replay::{ReplayEngine, ReplayedStep};
use crate::engine::{DecodeOptions, SessionAnalysis, SplitEntry};
use crate::error::Result;
use crate::format::reader::KtrFile;
use crate::format::writer::KtrWriter;
use crate::format::{KTRACE_REG_COUNT, RawRecord};
use crate::model::{CallGraph, ThreadSummary, TraceSessionInfo, TraceStep};

pub fn inspect_file<P: AsRef<Path>>(path: P, main_so: Option<&Path>) -> Result<TraceSessionInfo> {
	let mut ktr = KtrFile::open(path)?;
	if let Some(so) = main_so {
		ktr.attach_main_so(so)?;
	}
	Ok(ktr.session_info())
}

fn run_pipeline<F>(
	ktr: &KtrFile,
	opts: &DecodeOptions,
	disassemble: bool,
	callgraph: &mut CallGraphBuilder,
	mut on_replayed: F,
) -> Result<bool>
where
	F: FnMut(ReplayedStep, StepCallMeta) -> Result<bool>,
{
	let mut stream = ktr.record_stream()?;
	let mut reorder = ReorderQueue::new(opts.reorder_window);
	let mut replay = ReplayEngine::new(disassemble);
	let mut raw = empty_raw_record();
	let mut stopped_early = false;

	{
		let mut on_ordered = |rec: RawRecord| -> Result<bool> {
			if let Some(rs) = replay.push(rec) {
				let meta = callgraph.on_step(ktr, &rs);
				if !on_replayed(rs, meta)? {
					return Ok(false);
				}
			}
			Ok(true)
		};

		while stream.next_record(&mut raw)? {
			if let Some(tid) = opts.tid {
				if raw.tid != tid {
					continue;
				}
			}
			if let Some(inv) = opts.invocation_id {
				if raw.invocation_id != inv {
					continue;
				}
			}
			if !reorder.push(raw.clone(), &mut on_ordered)? {
				stopped_early = true;
				break;
			}
		}

		if !stopped_early && !reorder.finish(&mut on_ordered)? {
			stopped_early = true;
		}
	}

	if !stopped_early {
		for rs in replay.flush() {
			let meta = callgraph.on_step(ktr, &rs);
			if !on_replayed(rs, meta)? {
				stopped_early = true;
				break;
			}
		}
	}

	Ok(stopped_early)
}

pub fn stream_decode<F>(ktr: &KtrFile, opts: &DecodeOptions, mut on_step: F) -> Result<u64>
where
	F: FnMut(TraceStep) -> Result<bool>,
{
	let mut callgraph = CallGraphBuilder::new();
	let mut emitted = 0u64;
	let mut seen_matching = 0u64;

	run_pipeline(ktr, opts, opts.disassemble, &mut callgraph, |rs, meta| {
		if seen_matching < opts.start_step {
			seen_matching += 1;
			return Ok(true);
		}
		seen_matching += 1;
		let trace_step = to_trace_step(ktr, rs, meta);
		emitted += 1;
		if !on_step(trace_step)? {
			return Ok(false);
		}
		if let Some(max) = opts.max_steps {
			if emitted >= max {
				return Ok(false);
			}
		}
		Ok(true)
	})?;

	Ok(emitted)
}

pub fn analyze_window(ktr: &KtrFile, opts: &DecodeOptions) -> Result<SessionAnalysis> {
	let mut callgraph = CallGraphBuilder::new();
	let mut steps_by_tid: BTreeMap<u32, Vec<TraceStep>> = BTreeMap::new();
	let mut emitted = 0u64;
	let mut seen_matching = 0u64;

	let truncated = run_pipeline(ktr, opts, opts.disassemble, &mut callgraph, |rs, meta| {
		if seen_matching < opts.start_step {
			seen_matching += 1;
			return Ok(true);
		}
		seen_matching += 1;
		let tid = rs.tid;
		let trace_step = to_trace_step(ktr, rs, meta);
		steps_by_tid.entry(tid).or_default().push(trace_step);
		emitted += 1;
		if let Some(max) = opts.max_steps {
			if emitted >= max {
				return Ok(false);
			}
		}
		Ok(true)
	})?;

	let finished_graphs = callgraph.finish();
	let mut call_graphs_by_tid: BTreeMap<u32, CallGraph> = BTreeMap::new();
	let mut threads = Vec::new();

	for (tid, (graph, ext_count)) in finished_graphs {
		let step_count = steps_by_tid.get(&tid).map(|v| v.len() as u64).unwrap_or(0);
		threads.push(ThreadSummary {
			tid,
			step_count,
			call_count: graph.nodes.len() as u32,
			ext_call_count: ext_count,
		});
		call_graphs_by_tid.insert(tid, graph);
	}

	let mut session = ktr.session_info();
	if session.total_steps == 0 {
		session.total_steps = emitted;
	}
	session.loaded_steps = emitted;
	session.truncated = truncated;
	session.threads = threads;

	Ok(SessionAnalysis {
		session,
		steps_by_tid,
		call_graphs_by_tid,
		maps: ktr.trailer.maps.to_region_infos(),
	})
}

pub fn build_call_graphs(
	ktr: &KtrFile,
	opts: &DecodeOptions,
) -> Result<(BTreeMap<u32, CallGraph>, u64)> {
	let mut callgraph = CallGraphBuilder::new();
	let mut processed = 0u64;

	run_pipeline(ktr, opts, false, &mut callgraph, |_rs, _meta| {
		processed += 1;
		if let Some(max) = opts.max_steps {
			if processed >= max {
				return Ok(false);
			}
		}
		Ok(true)
	})?;

	let graphs = callgraph
		.finish()
		.into_iter()
		.map(|(tid, (g, _))| (tid, g))
		.collect();
	Ok((graphs, processed))
}

pub fn split_invocations<P: AsRef<Path>>(
	ktr: &KtrFile,
	out_dir: P,
	max_steps: Option<u64>,
) -> Result<Vec<SplitEntry>> {
	let out_dir = out_dir.as_ref();
	fs::create_dir_all(out_dir)?;

	let stem = ktr
		.path
		.file_stem()
		.and_then(|s| s.to_str())
		.unwrap_or("trace");

	let mut stream = ktr.record_stream()?;
	let mut writers: HashMap<(u32, u32), (String, KtrWriter)> = HashMap::new();
	let mut raw = empty_raw_record();
	let mut total = 0u64;

	while stream.next_record(&mut raw)? {
		let key = (raw.tid, raw.invocation_id);
		if !writers.contains_key(&key) {
			let fname = format!("{stem}_tid{}_inv{}.ktr", key.0, key.1);
			let fpath = out_dir.join(&fname);
			let fpath_str = fpath.to_string_lossy().into_owned();
			let writer = KtrWriter::create(&fpath, &ktr.header)?;
			writers.insert(key, (fpath_str, writer));
		}
		if let Some((_, writer)) = writers.get_mut(&key) {
			writer.write_record(&raw)?;
		}
		total += 1;
		if let Some(limit) = max_steps {
			if total >= limit {
				break;
			}
		}
	}

	let mut results = Vec::with_capacity(writers.len());
	let mut keys: Vec<(u32, u32)> = writers.keys().copied().collect();
	keys.sort_unstable();
	for key in keys {
		if let Some((path, writer)) = writers.remove(&key) {
			let steps = writer.finish_with_trailer(&ktr.trailer)?;
			results.push(SplitEntry {
				tid: key.0,
				invocation_id: key.1,
				path,
				steps,
			});
		}
	}

	Ok(results)
}

fn empty_raw_record() -> RawRecord {
	RawRecord {
		timestamp: 0,
		pc: 0,
		reg_mask: 0,
		tid: 0,
		insn: 0,
		cpu: 0,
		flags: 0,
		invocation_id: 0,
		reg_vals: [0u64; KTRACE_REG_COUNT],
		reg_count: 0,
	}
}

fn to_trace_step(ktr: &KtrFile, rs: ReplayedStep, meta: StepCallMeta) -> TraceStep {
	let offset = ktr.header.offset_of(rs.pc);
	TraceStep {
		step: rs.step,
		timestamp: rs.timestamp,
		tid: rs.tid,
		invocation_id: rs.invocation_id,
		cpu: rs.cpu,
		pc: rs.pc,
		offset,
		insn: rs.insn,
		mnemonic: rs.mnemonic,
		operands: rs.operands,
		flags: rs.flags,
		depth: meta.depth,
		call_id: meta.call_id,
		regs: rs.pre_regs.to_vec(),
		deltas: rs.deltas,
		mem: rs.mem,
		svc: rs.svc,
		call_target: meta.call_target,
		call_is_external: meta.call_is_external,
	}
}
