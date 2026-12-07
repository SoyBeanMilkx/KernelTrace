use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};

use cortex_core::arm64::reg_name;
use cortex_core::format::{
	KTRACE_REC_ATOMIC_SKIP, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN,
	KTRACE_REC_LOOP_BREAK,
};
use cortex_core::format::reader::KtrFile;
use cortex_core::model::{CallGraph, CallNode, TraceStep};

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

	if let Some(meta) = &ktr.trailer.meta {
		writeln!(w, "meta:")?;
		writeln!(w, "  cntfrq:     {} Hz", meta.cntfrq)?;
		writeln!(w, "  steps:      {}", meta.total_steps)?;
		writeln!(w, "  dropped:    {}", meta.dropped_records)?;
		writeln!(w, "  atomic_skp: {}", meta.atomic_skips)?;
		writeln!(w, "  ext_skips:  {}", meta.ext_skips)?;
		writeln!(w, "  cfg_flags:  0x{:x}", meta.cfg_flags)?;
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
		let op = if m.is_write { "W" } else { "R" };
		write!(w, " ; {op}{}[{:#x}]={:#x}", m.size, m.addr, m.value)?;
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
	}

	Ok(())
}

fn format_flags(flags: u16) -> String {
	let mut tags = Vec::new();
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
	if let Some(limit) = max_depth {
		if indent > limit {
			return Ok(());
		}
	}
	for _ in 0..indent {
		write!(w, "  ")?;
	}
	let kind = if node.is_external { "EXT" } else { "INT" };
	let ret_str = node
		.ret_val
		.map(|v| format!(" => {v:#x}"))
		.unwrap_or_default();
	writeln!(
		w,
		"[{kind}] {} (inv={} steps={} args=[{:#x}, {:#x}, {:#x}, {:#x}]{ret_str})",
		node.name,
		node.invocation_id,
		node.total_steps,
		node.args[0],
		node.args[1],
		node.args[2],
		node.args[3],
	)?;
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
