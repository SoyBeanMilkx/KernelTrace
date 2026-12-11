mod dispatch;
mod slots;

use dispatch::dispatch;

use super::index::{TRACE_PAGE_SIZE, Workspace};
use crate::error::{CortexError, Result};
use crate::model::{CallNode, MapRegionInfo, TraceStep};
use rustc_hash::FxHashMap;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Interface {
	Vm,
	Env,
}

impl Interface {
	fn method(self, slot: usize) -> Option<&'static str> {
		let slots: &[&str] = match self {
			Self::Vm => &slots::VM,
			Self::Env => &slots::ENV,
		};
		slots.get(slot).copied().filter(|name| !name.is_empty())
	}

	fn prefix(self) -> &'static str {
		match self {
			Self::Vm => "JavaVM",
			Self::Env => "JNIEnv",
		}
	}
}

fn art(module: &str) -> bool {
	matches!(module, "libart.so" | "libartd.so")
}

fn entry_interface(
	nodes: &[CallNode],
	mut parent: Option<u32>,
	receiver: u64,
) -> Option<Interface> {
	while let Some(id) = parent {
		let node = &nodes[id as usize];
		if !node.is_external && node.args[0] == receiver {
			match node.name.as_str() {
				"JNI_OnLoad" | "JNI_OnUnload" => return Some(Interface::Vm),
				name if name.starts_with("Java_") => return Some(Interface::Env),
				_ => {}
			}
		}
		parent = node.parent_id;
	}
	None
}

struct Dispatch {
	tid: u32,
	invocation: u32,
	id: u32,
	step: u64,
	table: u64,
	slot: usize,
	receiver: u64,
	output: Option<u64>,
	evidence: Option<Interface>,
}

// A handle returned via GetEnv/AttachCurrentThread or GetJavaVM identifies the other
// interface even when both dispatches use byte offset 0x30.
fn label(calls: &mut super::callgraph::CallGraphBuilder, sites: &[Dispatch]) {
	let mut tables = FxHashMap::default();
	for s in sites {
		if let Some(kind) = s.evidence {
			bind(&mut tables, s.table, kind);
		}
	}
	loop {
		let mut changed = false;
		let mut handles = FxHashMap::default();
		for s in sites {
			let key = (s.tid, s.invocation, s.receiver);
			if let Some(&kind) = handles.get(&key) {
				changed |= bind(&mut tables, s.table, kind);
			}
			let output_type = match (tables.get(&s.table), s.slot) {
				(Some(Some(Interface::Vm)), 4 | 6 | 7) => Interface::Env,
				(Some(Some(Interface::Env)), 219) => Interface::Vm,
				_ => continue,
			};
			if let Some(handle) = s.output {
				handles.insert((s.tid, s.invocation, handle), output_type);
			}
		}
		if !changed {
			break;
		}
	}
	for s in sites {
		if let Some(Some(kind)) = tables.get(&s.table)
			&& let Some(method) = kind.method(s.slot)
		{
			calls.label_jni(s.tid, s.id, s.step, format!("{}::{method}", kind.prefix()));
		}
	}
}

fn bind(tables: &mut FxHashMap<u64, Option<Interface>>, table: u64, kind: Interface) -> bool {
	match tables.entry(table) {
		std::collections::hash_map::Entry::Vacant(e) => {
			e.insert(Some(kind));
			true
		}
		std::collections::hash_map::Entry::Occupied(mut e)
			if e.get().is_some_and(|old| old != kind) =>
		{
			e.insert(None);
			true
		}
		_ => false,
	}
}

pub(super) fn resolve(
	data: &mut Workspace,
	maps: &[MapRegionInfo],
	base: u64,
	cancelled: &AtomicBool,
) -> Result<()> {
	let data_maps: Vec<_> = maps
		.iter()
		.filter(|m| {
			m.perms.starts_with('r')
				&& !m.perms.contains('x')
				&& m.path
					.trim_end_matches(" (deleted)")
					.rsplit('/')
					.next()
					.is_some_and(art)
		})
		.collect();
	if data_maps.is_empty() {
		return Ok(());
	}
	let mut sites = Vec::new();
	for (&tid, thread) in &data.threads {
		let mut rows: Vec<TraceStep> = Vec::new();
		let mut first = 0;
		let nodes = data.calls.nodes(tid);
		for node in nodes {
			if cancelled.load(Ordering::Relaxed) {
				return Err(CortexError::InvalidArg("load cancelled".into()));
			}
			if !node.is_external || !art(&node.module) || node.start_step >= thread.count {
				continue;
			}
			let lo = node.start_step.saturating_sub(96);
			let hi = node.start_step.saturating_add(48).min(thread.count);
			if first > lo || first + (rows.len() as u64) < hi {
				let page = lo as usize / TRACE_PAGE_SIZE;
				first = (page * TRACE_PAGE_SIZE) as u64;
				rows = data.steps(tid, page, base)?;
				if first + (rows.len() as u64) < hi {
					rows.extend(data.steps(tid, page + 1, base)?);
				}
			}
			if let Some(mut hit) = dispatch(
				node,
				&rows[(lo - first) as usize..(hi - first) as usize],
				&data_maps,
			) {
				hit.evidence = hit
					.evidence
					.or_else(|| entry_interface(nodes, node.parent_id, hit.receiver));
				sites.push(hit);
			}
		}
	}
	label(&mut data.calls, &sites);
	Ok(())
}
