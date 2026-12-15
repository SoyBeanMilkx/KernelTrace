use super::{Dispatch, Interface, slots};
use crate::arm64::flow::{FlowKind, classify_flow};
use crate::model::{CallNode, MapRegionInfo, MemAccess, TraceStep};

fn pointer_read(rows: &[TraceStep], address: u64) -> Option<u64> {
	let access = rows.iter().flat_map(|row| &row.mem).find(|m| {
		m.addr < address.saturating_add(8) && address < m.addr.saturating_add(u64::from(m.size))
	})?;
	(access.kind == crate::model::AccessKind::Read && access.size == 8 && access.addr == address && access.value? != 0)
		.then_some(access.value?)
}

// Trace the two pointer loads independently. A matching value read into an
// unrelated register is insufficient to establish either link.
fn pointer_load(
	rows: &[TraceStep],
	mut reg: u8,
	invocation: u32,
	allow_offset: bool,
) -> Option<(usize, &MemAccess)> {
	for (i, row) in rows.iter().enumerate().rev() {
		if row.invocation_id != invocation
			|| (row.call_target.is_some() && !(19..=29).contains(&reg))
		{
			break;
		}
		let op = row.insn;
		let rt = (op & 31) as u8;
		if rt == reg && op & 0xffe0_ffe0 == 0xaa00_03e0 {
			reg = ((op >> 16) & 31) as u8;
			continue;
		}
		if allow_offset && rt == reg && op & 0xbf00_0000 == 0x9100_0000 {
			reg = ((op >> 5) & 31) as u8;
			continue;
		}
		let pair = op & 0xfe40_0000 == 0xa840_0000;
		let access = if rt == reg {
			row.mem.first()
		} else if pair && (op >> 10) & 31 == u32::from(reg) {
			row.mem.get(1)
		} else {
			None
		};
		if let Some(m) = access.filter(|m| m.kind == crate::model::AccessKind::Read && m.size == 8 && op & (1 << 26) == 0) {
			return Some((i, m));
		}
		if row.deltas.iter().any(|d| d.index == reg) {
			break;
		}
	}
	None
}

fn version(value: u64) -> bool {
	matches!(
		value as u32,
		0x10001 | 0x10002 | 0x10004 | 0x10006 | 0x10008
	)
}

pub(super) fn dispatch(
	node: &CallNode,
	rows: &[TraceStep],
	data_maps: &[&MapRegionInfo],
) -> Option<Dispatch> {
	let (call_index, reg) = rows.iter().enumerate().find_map(|(i, row)| {
		if row.step != node.start_step
			&& (row.call_id != node.id
				|| row.step < node.start_step
				|| row.step > node.start_step.saturating_add(8))
		{
			return None;
		}
		if row.invocation_id != node.invocation_id {
			return None;
		}
		match classify_flow(row.pc, row.insn) {
			FlowKind::CallIndirect(r) | FlowKind::BranchIndirect(r)
				if r < 31 && row.regs[r as usize] == node.target_va =>
			{
				Some((i, r))
			}
			_ => None,
		}
	})?;
	let call = &rows[call_index];
	let (slot_load, entry) = pointer_load(&rows[..call_index], reg, call.invocation_id, false)?;
	if entry.value? != node.target_va {
		return None;
	}
	let base_reg = ((rows[slot_load].insn >> 5) & 31) as u8;
	let (_, handle) = pointer_load(&rows[..slot_load], base_reg, call.invocation_id, true)?;
	let receiver = call.regs[0];
	let table = handle.value?;
	if handle.addr != receiver || table % 8 != 0 {
		return None;
	}
	let offset = entry.addr.checked_sub(table)?;
	if offset % 8 != 0
		|| offset / 8 >= slots::ENV.len() as u64
		|| !data_maps
			.iter()
			.any(|m| table >= m.start && entry.addr.saturating_add(8) <= m.end)
	{
		return None;
	}
	let slot = (offset / 8) as usize;
	let after = &rows[call_index + 1..];
	let end = after
		.iter()
		.position(|r| r.invocation_id != call.invocation_id || r.call_target.is_some())
		.unwrap_or(after.len());
	let ret = after
		.first()
		.filter(|r| r.invocation_id == call.invocation_id && r.pc == call.pc.wrapping_add(4))
		.map(|r| r.regs[0]);
	let output = if matches!(slot, 4 | 6 | 7 | 219) && ret == Some(0) && call.regs[1] != 0 {
		pointer_read(&after[..end], call.regs[1])
	} else {
		None
	};
	let evidence = match slot {
		6 if version(call.regs[2]) && output.is_some() => Some(Interface::Vm),
		4 if ret.is_some_and(version) => Some(Interface::Env),
		219 if output.is_some() => Some(Interface::Env),
		_ => [Interface::Vm, Interface::Env].into_iter().find(|kind| {
			kind.method(slot).is_some_and(|name| {
				let symbol = node.name.rsplit('!').next().unwrap_or(&node.name);
				symbol == name
					|| symbol == format!("{}::{name}", kind.prefix())
					|| symbol.rsplit_once("::").is_some_and(|(class, method)| {
						method == name && (class.starts_with("art::JNI<") || class == "art::CheckJNI" || class == "art::JavaVMExt")
					})
					|| (symbol.contains("3JNI")
						|| symbol.contains("8CheckJNI")
						|| symbol.contains("JavaVM"))
						&& symbol.contains(&format!("{}{name}E", name.len()))
			})
		}),
	};
	Some(Dispatch {
		tid: node.tid,
		invocation: call.invocation_id,
		id: node.id,
		step: call.step,
		table,
		slot,
		receiver,
		output,
		evidence,
	})
}
