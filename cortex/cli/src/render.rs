use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};

use cortex_core::arm64::reg_name;
use cortex_core::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN,
	KTRACE_REC_LOOP_BREAK,
};
use cortex_core::format::reader::KtrFile;
use cortex_core::model::{CallGraph, CallNode, TraceSessionInfo, TraceStep};
use serde_json::{Value, json};

const RESULT_STATUS: u32 = 1;
const RESULT_SNAP_READ_ERROR: u32 = 1 << 5;
const NO_SNAP: u32 = 1 << 5;
const NO_LOSSLESS: u32 = 1 << 7;

fn missing_status(info: &TraceSessionInfo) -> bool {
	info.capture.result_flags.is_some_and(|flags| flags & RESULT_STATUS == 0)
}

pub fn capture_steps(info: &TraceSessionInfo) -> Option<u64> {
	if let Some(s) = &info.capture.subset {
		return Some(s.steps);
	}
	info.meta.as_ref().filter(|_| !missing_status(info)).map(|m| m.total_steps)
}

fn cfg_flags(info: &TraceSessionInfo) -> Option<u32> {
	info.meta.as_ref().map(|m| m.cfg_flags).or_else(|| info.capture.subset.as_ref()?.cfg_flags)
}

fn policy(flags: Option<u32>, disable: u32) -> &'static str {
	if flags.is_some_and(|v| v & disable != 0) {
		"disabled"
	} else {
		"unknown"
	}
}

fn snapshot_coverage(info: &TraceSessionInfo) -> &'static str {
	let c = &info.capture;
	if c.dropped_snap.unwrap_or_default() != 0 || c.snap_read_errors.unwrap_or_default() != 0
		|| c.result_flags.unwrap_or_default() & RESULT_SNAP_READ_ERROR != 0 {
		return "partial";
	}
	policy(cfg_flags(info), NO_SNAP)
}

pub fn capture_json(info: &TraceSessionInfo) -> (Value, Value) {
	let mut capture = json!(info.capture);
	let mut meta = json!(info.meta);
	let flags = cfg_flags(info);
	let drops = info.meta.as_ref().filter(|_| missing_status(info)).map(|m| m.dropped_records);
	capture["lossless"] = json!(policy(flags, NO_LOSSLESS));
	capture["snap_read_errors"] = json!(info.capture.snap_read_errors);
	capture["vec_missing"] = json!(info.capture.vec_missing);
	capture["vector_coverage"] = json!(info.vector_coverage());
	capture["snapshot_coverage"] = json!(snapshot_coverage(info));
	capture["observed_drops"] = json!(drops);
	if drops.is_some() {
		for key in ["total_steps", "dropped_records", "atomic_skips", "ext_skips"] {
			meta[key] = Value::Null;
		}
	}
	(capture, meta)
}

pub fn render_info<W: Write>(
	w: &mut W,
	ktr: &KtrFile,
	show_maps: bool,
	show_syms: bool,
) -> io::Result<()> {
	let h = &ktr.header;
	writeln!(w, "file:         {}", ktr.path.display())?;
	writeln!(w, "version:      v{}", h.version)?;
	writeln!(w, "size:         {} bytes ({:.2} MB)", ktr.file_bytes, ktr.file_bytes as f64 / (1024.0 * 1024.0))?;
	writeln!(w, "target_pid:   {}", h.target_pid)?;
	writeln!(w, "module:       {} (base=0x{:x}, entry=0x{:x})", h.module_name, h.module_base, h.entry_pc)?;
	if h.entry_pc >= h.module_base && h.entry_pc != 0 {
		writeln!(w, "entry_off:    +0x{:x}", h.entry_pc - h.module_base)?;
	}
	writeln!(w, "ranges ({}):", h.ranges.len())?;
	for r in &h.ranges {
		writeln!(w, "  0x{:012x} - 0x{:012x} ({} KB)", r.start, r.end, (r.end - r.start) / 1024)?;
	}

	let info = ktr.session_info();
	let capture = &info.capture;
	let flags = cfg_flags(&info);
	writeln!(w, "capture:      {:?}", capture.integrity)?;
	writeln!(w, "lossless:     {}", policy(flags, NO_LOSSLESS))?;
	writeln!(w, "snapshot_coverage: {}", snapshot_coverage(&info))?;
	writeln!(w, "vector_coverage: {}", info.vector_coverage())?;
	if let Some(count) = info.capture.vec_missing {
		writeln!(w, "vec_missing: {count}")?;
	}
	if let Some(s) = &capture.subset {
		writeln!(w, "subset:       {} steps, limited={}, source={:?}", s.steps, s.limited, s.source_integrity)?;
		if let Some(hz) = s.cntfrq {
			writeln!(w, "  cntfrq:     {hz} Hz")?;
		}
	}
	if let Some(meta) = &info.meta {
		writeln!(w, "meta:")?;
		if let Some(flags) = capture.result_flags {
			writeln!(w, "  flags:      {flags:#x}")?;
		}
		if let Some(bytes) = capture.written_bytes {
			writeln!(w, "  written:    {bytes}")?;
		}
		if let Some(snap) = capture.dropped_snap {
			writeln!(w, "  drop_snap:  {snap}")?;
		}
		if let Some(errors) = capture.snap_read_errors {
			writeln!(w, "  snap_read_errors: {errors}")?;
		}
		if let Some(a) = &capture.accounting {
			let reason = ["unknown", "request", "return", "step-limit", "loop-limit", "range-exit", "error"];
			writeln!(w, "  stop:       {}", reason.get(a.stop_reason as usize).unwrap_or(&"unknown"))?;
			writeln!(w, "  produced:   {}", a.produced_bytes)?;
			writeln!(w, "  failures:   slots={} records={} loops={}", a.slot_failures, a.record_errors, a.loop_breaks)?;
		}
		writeln!(w, "  cntfrq:     {} Hz", meta.cntfrq)?;
		if missing_status(&info) {
			writeln!(w, "  status:     unavailable")?;
			writeln!(w, "  observed_drops: {}", meta.dropped_records)?;
		} else {
			writeln!(w, "  steps:      {}", meta.total_steps)?;
			writeln!(w, "  dropped:    {}", meta.dropped_records)?;
			writeln!(w, "  atomic_skp: {}", meta.atomic_skips)?;
			writeln!(w, "  ext_skips:  {}", meta.ext_skips)?;
		}
	}
	if let Some(flags) = flags {
		writeln!(w, "  cfg_flags:  {flags:#x}")?;
	}

	writeln!(
		w,
		"trailer:      maps={} regions, syms={} libs",
		ktr.trailer.maps.len(),
		ktr.trailer.sym_libs.len()
	)?;

	if show_syms && !ktr.trailer.sym_libs.is_empty() {
		writeln!(w, "embedded symbols:")?;
		for lib in &ktr.trailer.sym_libs {
			writeln!(w, "  {:<26} syms={:<6} bytes={}", lib.so_name, lib.sym_count, lib.bytes)?;
		}
	}

	if show_maps && !ktr.trailer.maps.is_empty() {
		writeln!(w, "process maps:")?;
		for m in ktr.trailer.maps.entries() {
			writeln!(
				w,
				"  {:012x}-{:012x} {} {:08x} {}",
				m.start, m.end, m.perms, m.file_offset, m.path
			)?;
		}
	}

	Ok(())
}

pub fn render_step<W: Write>(w: &mut W, s: &TraceStep, full_regs: bool) -> io::Result<()> {
	let disasm = if s.operands.is_empty() {
		s.mnemonic.clone()
	} else {
		format!("{} {}", s.mnemonic, s.operands)
	};

	write!(
		w,
		"#{:<8} t={:<6} inv={:<2} +0x{:06x} {:08x}  {:<34}",
		s.step, s.tid, s.invocation_id, s.offset, s.insn, disasm
	)?;

	if let Some(target) = &s.call_target {
		let tag = if s.call_is_external { "EXT" } else { "CALL" };
		write!(w, " ; {tag} {target}")?;
	}

	if let Some(svc) = &s.svc {
		write!(
			w,
			" ; SVC #{} {}({:#x}, {:#x}, {:#x}, {:#x})",
			svc.number, svc.name, svc.args[0], svc.args[1], svc.args[2], svc.args[3]
		)?;
		if let Some(ret) = svc.ret {
			write!(w, " => {ret:#x}")?;
		}
	}

	for m in &s.mem {
		let op = match m.kind {
			cortex_core::model::AccessKind::Read => "R",
			cortex_core::model::AccessKind::Write => "W",
			cortex_core::model::AccessKind::Snapshot => "Snapshot",
		};
		write!(w, " ; {op}{}[{:#x}]=", m.size, m.addr)?;
		match m.value {
			Some(value) => write!(w, "{value:#x}")?,
			None => write!(w, "?")?,
		}
		write!(w, " ({:?})", m.confidence())?;
	}

	if !s.deltas.is_empty() {
		write!(w, " |")?;
		for d in &s.deltas {
			write!(w, " {}={:#x}", d.name, d.after)?;
		}
	}

	let ev = format_flags(s.flags);
	if !ev.is_empty() {
		write!(w, " [{ev}]")?;
	}
	writeln!(w)?;

	if full_regs && !s.regs.is_empty() {
		for row in 0..8 {
			write!(w, "    ")?;
			for col in 0..4 {
				let idx = row * 4 + col;
				if idx < s.regs.len() {
					write!(w, "{:<4}={:016x}  ", reg_name(idx), s.regs[idx])?;
				}
			}
			writeln!(w)?;
		}
		if s.regs.len() > 32 {
			writeln!(w, "    {:<4}={:016x}", reg_name(32), s.regs[32])?;
		}
		if let Some(vectors) = &s.vectors {
			for (i, value) in vectors.values().enumerate() {
				writeln!(w, "    V{i:<3}={}", value.as_deref().unwrap_or("unknown"))?;
			}
		}
	}

	Ok(())
}

fn format_flags(flags: u16) -> String {
	let mut tags = Vec::new();
	if flags & cortex_core::format::REC_GAP != 0 {
		tags.push("GAP");
	}
	if (flags & KTRACE_REC_ATOMIC_SKIP) != 0 {
		tags.push("ATOMIC_SKIP");
	}
	if (flags & KTRACE_REC_EXT_RETURN) != 0 {
		tags.push("EXT_RET");
	}
	if (flags & KTRACE_REC_LOOP_BREAK) != 0 {
		tags.push("LOOP_BRK");
	}
	if (flags & KTRACE_REC_CALL_RETURN) != 0 {
		tags.push("CALL_RET");
	}
	if (flags & KTRACE_REC_FUNC_RETURN) != 0 {
		tags.push("FUNC_RET");
	}
	tags.join(",")
}

pub fn render_call_tree<W: Write>(
	w: &mut W,
	graphs: &BTreeMap<u32, CallGraph>,
	max_depth: Option<u16>,
) -> io::Result<()> {
	for (tid, graph) in graphs {
		writeln!(w, "=== tid {tid} ({} calls) ===", graph.nodes.len())?;
		let mut children: HashMap<Option<u32>, Vec<&CallNode>> = HashMap::new();
		for node in &graph.nodes {
			children.entry(node.parent_id).or_default().push(node);
		}
		if let Some(roots) = children.get(&None) {
			for root in roots {
				render_node(w, root, &children, 0, max_depth)?;
			}
		}
	}
	Ok(())
}

fn render_node<W: Write>(
	w: &mut W,
	node: &CallNode,
	children: &HashMap<Option<u32>, Vec<&CallNode>>,
	indent: u16,
	max_depth: Option<u16>,
) -> io::Result<()> {
	if let Some(limit) = max_depth
		&& indent > limit
	{
		return Ok(());
	}
	for _ in 0..indent {
		write!(w, "  ")?;
	}
	let kind = if node.is_external { "EXT" } else { "INT" };
	let ret_str = node
		.ret_val
		.map(|v| format!(" => {v:#x}"))
		.unwrap_or_default();
	write!(
		w,
		"[{kind}] {} (inv={} steps={} body={:?} args=[",
		node.name,
		node.invocation_id,
		node.total_steps,
		node.body_confidence(),
	)?;
	for (i, arg) in node.args.iter().enumerate() {
		if i != 0 {
			write!(w, ", ")?;
		}
		write!(w, "{arg:#x}")?;
	}
	writeln!(w, "]{ret_str})")?;
	if let Some(kids) = children.get(&Some(node.id)) {
		for kid in kids {
			render_node(w, kid, children, indent + 1, max_depth)?;
		}
	}
	Ok(())
}

pub fn render_call_dot<W: Write>(w: &mut W, graphs: &BTreeMap<u32, CallGraph>) -> io::Result<()> {
	writeln!(w, "digraph ktrace_calls {{")?;
	writeln!(w, "  rankdir=LR;")?;
	writeln!(w, "  node [shape=box, fontname=\"Consolas\"];")?;
	for (tid, graph) in graphs {
		for n in &graph.nodes {
			let style = if n.is_external {
				"style=dashed"
			} else {
				"style=solid"
			};
			writeln!(
				w,
				"  t{tid}_n{} [label=\"{}\\n({} steps)\", {style}];",
				n.id,
				n.name.replace('"', "\\\""),
				n.total_steps
			)?;
		}
		for e in &graph.edges {
			let style = if e.is_external {
				"style=dashed"
			} else {
				"style=solid"
			};
			writeln!(
				w,
				"  t{tid}_n{} -> t{tid}_n{} [label=\"{}\", {style}];",
				e.from_id, e.to_id, e.count
			)?;
		}
	}
	writeln!(w, "}}")?;
	Ok(())
}
