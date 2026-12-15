use super::{Checked, Effects, Evidence, Registers};
use crate::arm64::mem::pair_address;
use crate::engine::taint::GAP;
use crate::model::TraceStep;

struct Argument {
	fp: bool,
	size: u8,
}

fn signature(name: &str, r: &Registers, ev: &Evidence) -> Option<Vec<Argument>> {
	let lookup =
		if name.starts_with("CallStatic") { "JNIEnv::GetStaticMethodID" } else { "JNIEnv::GetMethodID" };
	let data = ev.index.workspace().ok()?;
	let (site, c, _) = data
		.calls
		.jni_calls_before(ev.tid, ev.step)
		.filter(|(_, c, label)| {
			c.invocation_id == ev.entry.invocation
				&& *label == lookup
				&& c.args[0] == r[0]
				&& c.ret_val == Some(r[2])
		})
		.max_by_key(|(s, _, _)| *s)?;
	let row = ev.index.rows(ev.tid, site, 1, None).ok()?.pop()?;
	let base = c.args[3];
	let mut sig = Vec::new();
	for i in 0..4096 {
		let addr = base.checked_add(i)?;
		let b = row
			.mem
			.iter()
			.filter(|m| !m.is_write())
			.find_map(|m| {
				let off = addr.checked_sub(m.addr)?;
				let value = m.value?;
				(off < u64::from(m.size) && off < 8).then(|| value.to_le_bytes()[off as usize])
			})
			.or_else(|| ev.index.static_byte(addr))?;
		if b == 0 {
			break;
		}
		sig.push(b);
	}
	let mut bytes = sig.strip_prefix(b"(")?.iter().copied();
	let mut args = Vec::new();
	loop {
		let mut ty = bytes.next()?;
		if ty == b')' {
			break;
		}
		let array = ty == b'[';
		while ty == b'[' {
			ty = bytes.next()?;
		}
		let size = match ty {
			b'L' => {
				bytes.find(|&b| b == b';')?;
				8
			}
			b'B' | b'Z' => 1,
			b'S' | b'C' => 2,
			b'I' => 4,
			b'J' | b'F' | b'D' => 8,
			_ => return None,
		};
		args.push(Argument { fp: !array && matches!(ty, b'F' | b'D'), size: if array { 8 } else { size } });
	}
	let ty = bytes.next()?;
	let matches_return = match name {
		"CallBooleanMethodV" => ty == b'Z',
		"CallIntMethodV" => ty == b'I',
		"CallLongMethodV" => ty == b'J',
		"CallVoidMethodV" => ty == b'V',
		_ => matches!(ty, b'L' | b'['),
	};
	matches_return.then_some(args)
}

fn scalar_only(row: &TraceStep) -> bool {
	row.mnemonic == "nop"
		|| matches!(row.mnemonic.as_str(), "add" | "sub" | "mov")
			&& row.operands.split(',').next().is_some_and(|rd| rd.starts_with(['x', 'w']) || rd == "sp")
		|| matches!(row.mnemonic.as_str(), "ldr" | "ldur") && row.insn & (1 << 26) == 0
}

// Clang often copies the 32-byte va_list with LDP/STP Q registers. Recover it
// only when the load, unchanged lanes, store, and original field writes all agree.
fn copied_list(ev: &Evidence, dest: u64) -> Option<[u8; 32]> {
	let lo = ev.step.saturating_sub(32);
	let rows = ev.index.rows(ev.tid, lo, (ev.step - lo) as usize, None).ok()?;
	let mut rev = rows.iter().rev().take_while(|r| {
		r.invocation_id == ev.entry.invocation && r.flags & GAP == 0 && !r.call_is_external && r.svc.is_none()
	});
	let store = rev.find(|r| !scalar_only(r))?;
	let addr = |r: &TraceStep| Some(pair_address(r.insn, r.regs.as_slice().try_into().ok()?, 4));
	if store.insn & 0xffc00000 != 0xad000000 || addr(store)? != dest {
		return None;
	}
	let load = rev.find(|r| !scalar_only(r))?;
	let lanes = 0x7c1f;
	if load.insn & 0xffc00000 != 0xad400000
		|| load.insn & lanes != store.insn & lanes
		|| load.insn & 31 == (load.insn >> 10) & 31
	{
		return None;
	}
	let base = addr(load)?;
	let mut out = [0; 32];
	let mut populated = 0u32;
	for row in rev {
		if !scalar_only(row) && !matches!(row.mnemonic.as_str(), "stp" | "str" | "stur") {
			break;
		}
		if !scalar_only(row) && (row.insn & (1 << 26) != 0 || !row.mem.iter().any(|m| m.is_write())) {
			break;
		}
		for m in row.mem.iter().filter(|m| m.is_write()) {
			for (i, b) in m.value?.to_le_bytes().into_iter().take(m.size as usize).enumerate() {
				let Some(off) = m.addr.checked_add(i as u64)?.checked_sub(base).filter(|&n| n < 32) else {
					continue;
				};
				let bit = 1 << off;
				if populated & bit == 0 {
					out[off as usize] = b;
					populated |= bit;
				}
			}
		}
		if populated == u32::MAX {
			return Some(out);
		}
	}
	None
}

fn slots(bytes: [u8; 32], args: &[Argument]) -> Option<Vec<(u64, u8)>> {
	let u64_at = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
	let i32_at = |i| i32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
	let mut stack = u64_at(0);
	let mut offsets = [i32_at(24), i32_at(28)];
	let tops = [u64_at(8), u64_at(16)];
	let mut out = Vec::new();
	for arg in args {
		let file = usize::from(arg.fp);
		let stride = if arg.fp { 16 } else { 8 };
		let off = &mut offsets[file];
		let addr = if *off < 0 {
			if *off < -8 * stride || *off % stride != 0 {
				return None;
			}
			let a = tops[file].checked_add_signed(i64::from(*off))?;
			*off += stride;
			a
		} else {
			let a = stack;
			stack = stack.checked_add(8)?;
			a
		};
		if addr == 0 || addr & 7 != 0 {
			return None;
		}
		out.push((addr, arg.size));
	}
	Some(out)
}

pub(super) fn uses(name: &str, r: &Registers, ev: &Evidence, e: &mut Effects) -> Checked<()> {
	let Some(args) = signature(name, r, ev) else {
		return Ok(());
	};
	if args.is_empty() {
		return Ok(());
	}
	let mut bytes = [0; 32];
	let recorded = bytes.iter_mut().enumerate().all(|(off, b)| {
		r[3].checked_add(off as u64).and_then(|a| ev.incoming(a).ok()).is_some_and(|value| {
			*b = value;
			true
		})
	});
	let list = if recorded { Some(bytes) } else { copied_list(ev, r[3]) };
	if let Some(slots) = list.and_then(|v| slots(v, &args)) {
		for (addr, size) in slots {
			e.memory_sink(addr, u64::from(size), "Argument passed to Java method")?;
		}
	}
	Ok(())
}
