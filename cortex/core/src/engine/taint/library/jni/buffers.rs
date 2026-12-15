use super::{Checked, Effects, Evidence, Inputs, Registers, Span};
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::engine::taint::GAP;
use crate::format::KTRACE_REC_EXT_RETURN;
use smallvec::smallvec;

fn array_bytes(ev: &Evidence, step: u64, env: u64, array: u64) -> Option<u64> {
	let lo = step.saturating_sub(64);
	let rows = ev.index.rows(ev.tid, lo, (step - lo) as usize, None).ok()?;
	let i = rows.iter().rposition(|r| r.call_is_external)?;
	let site = &rows[i];
	let next = rows.get(i + 1)?;
	if site.invocation_id != ev.entry.invocation
		|| site.regs[0] != env
		|| rows[i + 1..].iter().enumerate().any(|(j, r)| {
			r.invocation_id != site.invocation_id
				|| r.svc.is_some()
				|| r.flags & GAP != 0 && !(j == 0 && r.flags & GAP == KTRACE_REC_EXT_RETURN)
		}) {
		return None;
	}
	let pc = match classify_flow(site.pc, site.insn) {
		FlowKind::CallDirect(_) | FlowKind::CallIndirect(_) => site.pc.checked_add(4)?,
		FlowKind::BranchDirect(_) | FlowKind::BranchIndirect(_) => site.regs[30],
		_ => return None,
	};
	if next.pc != pc {
		return None;
	}
	let count = match site.call_target.as_deref()? {
		"JNIEnv::GetArrayLength" if site.regs[1] == array => next.regs[0],
		"JNIEnv::NewLongArray" if next.regs[0] == array => site.regs[1],
		_ => return None,
	} as i32;
	(count >= 0).then(|| count as u64 * 8)
}

fn borrowed_bytes(ev: &Evidence, r: &Registers) -> Option<u64> {
	let data = ev.index.workspace().ok()?;
	let (step, call, label) = data
		.calls
		.jni_calls_before(ev.tid, ev.step)
		.filter(|(_, c, label)| {
			c.invocation_id == ev.entry.invocation
				&& c.args[0] == r[0]
				&& match *label {
					"JNIEnv::GetLongArrayElements" => c.ret_val == Some(r[2]),
					"JNIEnv::ReleaseLongArrayElements" => c.args[2] == r[2] && c.args[3] as i32 != 1,
					_ => false,
				}
		})
		.max_by_key(|(s, _, _)| *s)?;
	if label != "JNIEnv::GetLongArrayElements" || call.args[1] != r[1] {
		return None;
	}
	array_bytes(ev, step, r[0], r[1])
}

pub(super) fn model(
	name: &str,
	r: &Registers,
	ret: u64,
	ev: &Evidence,
	e: &mut Effects,
) -> Checked<Option<&'static str>> {
	if name == "ReleaseLongArrayElements" {
		let mode = r[3] as i32;
		e.sink(1, 8, "Java long array");
		e.sink(2, 8, "Borrowed elements pointer");
		e.sink(3, 4, "JNI release mode");
		e.scalar(Inputs::new(), 8, "No JNI return value (void)");
		if e.live.has_memory() {
			let Some(len) = borrowed_bytes(ev, r) else {
				return Ok(Some("Released array extent was not recorded"));
			};
			if !matches!(mode, 0..=2) {
				return Err("Invalid JNI release mode");
			}
			if mode != 2 {
				e.memory_sink(r[2], len, "Released Java array elements")?;
			}
			if mode == 1 && !e.live.memory_spans(r[2], len).is_empty() {
				return Ok(Some("JNI_COMMIT buffer lifetime depends on whether the VM made a copy"));
			}
			if mode != 1 {
				e.fill(r[2], len, None, "End of JNI buffer lifetime")?;
			}
		}
		return Ok(None);
	}
	let handle = Span::reg(1, 8);
	e.query(&[], smallvec![handle], 8, "VM-provided buffer address")?;
	e.sink(2, 8, "isCopy output address");
	if ret == 0 {
		return Ok(None);
	}
	if r[2] != 0 {
		e.fill(r[2], 1, None, "VM isCopy flag")?;
	}
	if !(e.live.has_memory() || e.forward && e.live.tracks(handle)) {
		return Ok(None);
	}
	if name == "GetLongArrayElements" {
		let Some(len) = array_bytes(ev, ev.step, r[0], r[1]) else {
			return Ok(Some("Java array extent was not recorded"));
		};
		e.vm_buffer(ret, len, handle, "Java long array contents")?;
	} else {
		let mut n = 0;
		while n < super::MAX_EXPANSION {
			let addr = ret.checked_add(n).ok_or("Invalid JNI string result")?;
			match ev.post(addr) {
				Some(0) => {
					e.vm_buffer(ret, n, handle, "Java string contents (modified UTF-8)")?;
					e.fill(addr, 1, None, "String terminator")?;
					return Ok(None);
				}
				Some(_) => n += 1,
				None => break,
			}
		}
		e.vm_buffer(ret, n, handle, "Java string contents (modified UTF-8)")?;
		return Ok(Some("Returned JNI string was only partially recorded"));
	}
	Ok(None)
}
