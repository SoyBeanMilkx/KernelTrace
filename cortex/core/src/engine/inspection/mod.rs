mod jni;
mod jni_links;
mod libc;
mod memory;
mod methods;
mod observations;
mod prototype;
mod system;
#[cfg(test)]
mod tests;

use super::index::TraceIndex;
use super::jni::method_from_symbol;
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::error::{CortexError, Result};
use crate::model::CallNode;
use memory::Memory;
use prototype::{Kind, Prototype, scalar};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Target {
	Call(u32),
	Svc(u64),
}

#[derive(Serialize, Debug)]
pub struct FileOrigin {
	pub step: u64,
	pub path: Option<String>,
}

#[derive(Serialize, Debug)]
pub struct Field {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub file: Option<FileOrigin>,
	pub text: String,
	pub raw: Option<String>,
	pub is_address: bool,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub type_name: Option<&'static str>,
}

impl Field {
	fn with_type(self, kind: Kind) -> Self {
		Self { type_name: kind.type_name(), ..self }
	}

	fn value(text: String, raw: u64) -> Self {
		Self {
			text,
			raw: Some(format!("{raw:#x}")),
			is_address: false,
			type_name: None,
			file: None,
		}
	}
	fn address(text: String, address: u64) -> Self {
		Self {
			is_address: address != 0,
			..Self::value(text, address)
		}
	}
	fn text(text: &str) -> Self {
		Self {
			text: text.into(),
			raw: None,
			is_address: false,
			type_name: None,
			file: None,
		}
	}
	fn missing() -> Self {
		Self::text("Not recorded")
	}
}

#[derive(Serialize, Debug)]
pub struct Argument {
	pub name: String,
	pub value: Field,
}

#[derive(Serialize, Debug)]
pub struct Method {
	pub index: usize,
	pub name: Field,
	pub signature: Field,
	pub function: Field,
}

#[derive(Serialize, Debug)]
pub struct Inspection {
	#[serde(skip_serializing_if = "Option::is_none")]
	pub jni: Option<jni_links::JniContext>,
	pub arguments: Vec<Argument>,
	pub result: Field,
	pub typed: bool,
	pub variadic_registers: Vec<Argument>,
	pub method_count: usize,
	pub methods: Vec<Method>,
}

fn field(
	memory: &Memory,
	resume_step: u64,
	ret: Option<u64>,
	kind: Kind,
	value: u64,
) -> Result<Field> {
	let text = match kind {
		Kind::Utf | Kind::CString => memory.string(value, kind == Kind::Utf)?,
		Kind::OutUtf | Kind::OutCString => {
			memory.returned_string(resume_step, value, kind == Kind::OutUtf)?
		}
		Kind::OutSizedStr => memory.returned_sized_string(resume_step, value, ret)?,
		Kind::Pointer => scalar(kind, value),
		_ => return Ok(Field::value(scalar(kind, value), value)),
	};
	Ok(Field::address(text, value))
}

struct Frame<'a> {
	proto: Option<Prototype>,
	receiver: Option<&'static str>,
	regs: &'a [u64],
	ret: Option<u64>,
	syscall: bool,
}

fn describe(frame: Frame, entry: &Memory, resume_step: u64) -> Result<Inspection> {
	let anonymous = frame.proto.is_some_and(|p| p.args.get(2) == Some(&("prot", Kind::Protection)))
		&& frame.regs.get(3).is_some_and(|flags| flags & super::memory::effects::MAP_ANONYMOUS != 0);
	let mut arguments = Vec::new();
	let mut gp = 0;
	let mut arg = |name: &str, kind: Kind| -> Result<()> {
		let value = if kind == Kind::Fp {
			Field::text("FP register not recorded")
		} else {
			let value = frame.regs.get(gp).copied();
			gp += 1;
			match value {
				Some(v) => {
					let mut field = field(entry, resume_step, frame.ret, kind, v)?;
					if matches!(kind, Kind::Fd | Kind::DirFd) && !anonymous && v as i32 >= 0 {
						field.file = entry.file(v as i32)?;
					}
					field
				}
				None => Field::missing(),
			}
		};
		arguments.push(Argument {
			name: name.into(),
			value: value.with_type(kind),
		});
		Ok(())
	};
	if let Some(name) = frame.receiver.filter(|_| frame.proto.is_some()) {
		arg(name, Kind::Pointer)?;
	}
	let result_kind = if let Some(proto) = &frame.proto {
		for &(name, kind) in proto.args {
			arg(name, kind)?;
		}
		proto.result
	} else {
		for i in 0..frame.regs.len() {
			arg(&format!("x{i}"), Kind::Raw)?;
		}
		Kind::Raw
	};
	let result = match (result_kind, frame.ret) {
		(Kind::Void, _) => Field::text("void"),
		(Kind::Fp, _) => Field::text("FP register not recorded"),
		(_, None) => Field::missing(),
		(_, Some(v)) if frame.syscall && (-4095..0).contains(&(v as i64)) => {
			let errno = -(v as i64);
			let name = match errno {
				1 => "EPERM",
				2 => "ENOENT",
				3 => "ESRCH",
				4 => "EINTR",
				5 => "EIO",
				9 => "EBADF",
				11 => "EAGAIN",
				12 => "ENOMEM",
				13 => "EACCES",
				14 => "EFAULT",
				17 => "EEXIST",
				20 => "ENOTDIR",
				21 => "EISDIR",
				22 => "EINVAL",
				24 => "EMFILE",
				28 => "ENOSPC",
				32 => "EPIPE",
				38 => "ENOSYS",
				110 => "ETIMEDOUT",
				_ => "",
			};
			Field::value(format!("-{errno} {name}").trim_end().into(), v)
		}
		(Kind::CString | Kind::Utf, Some(v)) => Field::address(
			entry.returned_string(resume_step, v, result_kind == Kind::Utf)?,
			v,
		),
		(_, Some(v)) => field(entry, resume_step, frame.ret, result_kind, v)?,
	};
	Ok(Inspection {
		jni: None,
		arguments,
		result: result.with_type(result_kind),
		typed: frame.proto.is_some(),
		variadic_registers: if frame.proto.is_some_and(|p| p.variadic) {
			frame
				.regs
				.iter()
				.enumerate()
				.skip(gp)
				.map(|(i, &raw)| Argument {
					name: format!("x{i}"),
					value: Field::value(format!("{raw:#x}"), raw),
				})
				.collect()
		} else {
			Vec::new()
		},
		method_count: 0,
		methods: Vec::new(),
	})
}

impl TraceIndex {
	pub fn inspect(&self, tid: u32, target: Target, method_start: usize) -> Result<Inspection> {
		match target {
			Target::Call(id) => {
				let node = self
					.workspace()?
					.calls
					.node(tid, id)
					.ok_or_else(|| CortexError::InvalidArg("unknown call".into()))?;
				self.inspect_call(&node, method_start)
			}
			Target::Svc(step) => {
				let rows = self.rows(tid, step, 2, None)?;
				let svc = rows
					.first()
					.and_then(|r| r.svc.as_ref())
					.ok_or_else(|| CortexError::InvalidArg("no syscall at this step".into()))?;
				let entry = Memory::at(self, tid, step, rows[0].invocation_id);
				let ret = rows
					.get(1)
					.filter(|r| {
						r.invocation_id == rows[0].invocation_id
							&& r.flags & crate::format::DISCONTINUITY == 0
							&& r.pc == rows[0].pc.wrapping_add(4)
					})
					.and(svc.ret);
				describe(
					Frame {
						proto: system::syscall(&svc.name),
						receiver: None,
						regs: &svc.args,
						ret,
						syscall: true,
					},
					&entry,
					step.saturating_add(1),
				)
			}
		}
	}

	fn inspect_call(&self, node: &CallNode, method_start: usize) -> Result<Inspection> {
		let tid = node.tid;
		let rows = self.rows(tid, node.start_step, 10, None)?;
		let first = rows
			.first()
			.ok_or_else(|| CortexError::InvalidArg("missing call site".into()))?;
		let trampoline = |row: &&crate::model::TraceStep| {
			matches!(classify_flow(row.pc, row.insn), FlowKind::BranchIndirect(reg)
				if reg < 31 && row.regs[reg as usize] == node.target_va)
		};
		let site = rows
			.iter()
			.skip(1)
			.take_while(|r| {
				node.is_external && r.call_id == node.id && r.invocation_id == node.invocation_id
			})
			.find(trampoline)
			.unwrap_or(first);
		let ret = if node.is_external {
			let next = rows.get((site.step - first.step + 1) as usize);
			next.filter(|r| {
				r.invocation_id == site.invocation_id
					&& super::callgraph::external_resume(
						first.pc, classify_flow(site.pc, site.insn), site.regs[30], r.pc, r.flags,
					)
			})
			.map(|r| r.regs[0])
		} else {
			node.ret_val
		};
		let module = node.module.rsplit('/').next().unwrap_or(&node.module);
		let symbol = node.name.rsplit('!').next().unwrap_or(&node.name);
		let method = self.workspace()?.calls.jni_label(tid, site.step)
			.and_then(|label| method_from_symbol(module, label))
			.or_else(|| method_from_symbol(module, symbol));
		let (receiver, proto) = match method {
			Some((receiver, name)) => (Some(receiver), jni::signature(name)),
			None => (None, system::library(module, symbol, &site.regs)),
		};
		let entry = Memory::at(self, tid, site.step, node.invocation_id);
		let mut detail = describe(
			Frame {
				proto,
				receiver,
				regs: &site.regs[..8],
				ret,
				syscall: false,
			},
			&entry,
			node.end_step.max(site.step).saturating_add(1),
		)?;
		if let (Some((receiver, name)), Some(proto)) = (method, proto) {
			detail.arguments[0].value.type_name = Some(if receiver == "vm" { "JavaVM*" } else { "JNIEnv*" });
			if receiver == "env" {
				detail.jni = jni_links::context(&entry, node, name, &proto, &site.regs, ret);
			}
		}
		if method == Some(("env", "RegisterNatives")) {
			detail.method_count = (site.regs[3] as i32).max(0) as usize;
			detail.methods =
				methods::page(&entry, site.regs[2], detail.method_count, method_start)?;
		}
		Ok(detail)
	}
}
