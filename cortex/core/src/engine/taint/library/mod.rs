mod effects;
mod evidence;
mod jni;
mod libc;
mod scanf;
mod strings;
mod svc;
mod system;

use super::flow::{Frontier, Inputs, Span, Transfer};
use super::instruction::Registers;
use super::{GAP, ParsedRow, TraceIndex};
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::format::KTRACE_REC_EXT_RETURN;
use crate::model::SvcInfo;
use effects::{Checked, Effects};
use evidence::Evidence;
use libc::{Libc, LibcCall, Op};

#[derive(Clone, Copy)]
pub(super) enum Routine<'a> {
	Libc(Libc),
	Jni(&'a str),
	Svc(&'a SvcInfo),
}

impl<'a> Routine<'a> {
	pub fn resolve(row: &'a ParsedRow, jni_label: Option<&'a str>) -> Option<Self> {
		if let Some(svc) = &row.svc {
			return svc::supported(svc.number).then_some(Self::Svc(svc));
		}
		if !row.external {
			return None;
		}
		let jni = jni_label.or_else(|| {
			let (module, symbol) = row.target.as_deref()?.rsplit_once('!')?;
			matches!(module.rsplit('/').next()?, "libart.so" | "libartd.so").then_some(symbol)
		});
		if let Some(symbol) = jni.filter(|s| s.starts_with("JNIEnv::") || s.starts_with("JavaVM::")) {
			return Some(Self::Jni(symbol));
		}
		Libc::resolve(row).map(Self::Libc)
	}
}

pub(super) struct LibraryCall<'a> {
	routine: Routine<'a>,
	row: &'a ParsedRow,
	resume: Option<&'a ParsedRow>,
	evidence: Evidence<'a>,
}

impl<'a> LibraryCall<'a> {
	pub fn new(
		routine: Routine<'a>,
		row: &'a ParsedRow,
		resume: Option<&'a ParsedRow>,
		index: &'a TraceIndex,
		tid: u32,
		step: u64,
	) -> Self {
		Self { routine, row, resume, evidence: Evidence::new(index, tid, step, row, resume) }
	}

	pub fn label(&self) -> String {
		match self.routine {
			Routine::Svc(s) => format!("svc#{} {} · system call", s.number, s.name),
			Routine::Jni(name) => name.to_owned(),
			Routine::Libc(libc) => {
				let kind =
					if matches!(libc.op, Op::Copy | Op::Move) { "modeled copy" } else { "modeled libc call" };
				format!("{} · {kind}", self.row.target.as_deref().unwrap_or_default())
			}
		}
	}

	pub fn transfers(
		&self,
		r: &Registers,
		live: &Frontier,
		forward: bool,
	) -> Checked<(Vec<Transfer>, Option<&'static str>)> {
		let branch = classify_flow(self.row.pc, self.row.insn);
		let syscall = matches!(self.routine, Routine::Svc(_));
		let pc = match branch {
			FlowKind::CallDirect(_) | FlowKind::CallIndirect(_) if !syscall => self.row.pc.wrapping_add(4),
			FlowKind::BranchDirect(_) | FlowKind::BranchIndirect(_) if !syscall => r[30],
			FlowKind::Svc(0) if syscall => self.row.pc.wrapping_add(4),
			_ => return Err("Unrecognized call site"),
		};
		if !self.resume.is_some_and(|n| {
			n.invocation == self.row.invocation
				&& n.pc == pc
				&& (n.flags & GAP == 0 || !syscall && n.flags & GAP == KTRACE_REC_EXT_RETURN)
		}) {
			return Err("Call has no matching recorded return");
		}
		let ret = self.row.changes.iter().find(|(reg, _)| *reg == 0).map_or(r[0], |&(_, v)| v);
		let mut e = Effects { forward, live, flows: Vec::new() };
		if let Routine::Svc(s) = self.routine {
			if self.row.changes.iter().any(|&(i, _)| i != 0)
				|| s.ret != Some(ret)
				|| s.args != r[..6]
				|| r[8] as u32 != s.number
			{
				return Err("Recorded state conflicts with the system call ABI");
			}
			e.sink(8, 4, "System call number");
			let boundary = svc::model(s, ret, &self.evidence, &mut e)?;
			return Ok((e.flows, boundary));
		}
		if self.row.changes.iter().any(|&(reg, _)| matches!(reg, 18..=29 | 31)) {
			return Err("Recorded state conflicts with the calling convention");
		}
		let boundary = match self.routine {
			Routine::Libc(routine) => {
				LibcCall { routine, evidence: &self.evidence }.model(&mut e, r, ret)?;
				None
			}
			Routine::Jni(name) => jni::model(name, r, ret, &self.evidence, &mut e)?,
			Routine::Svc(_) => unreachable!(),
		};
		if let FlowKind::CallIndirect(reg) | FlowKind::BranchIndirect(reg) = branch
			&& reg < 31
		{
			e.sink(reg, 8, "Call target");
		}
		for reg in (1..=17).chain([30, 32]) {
			let s = Span::reg(reg, 8);
			if live.tracks(s) {
				e.flows.push(Transfer::value(Inputs::new(), s, "Unmodeled caller-saved result"));
			}
		}
		Ok((e.flows, boundary))
	}
}
