use super::*;
use cortex_core::arm64::{branch, reg_name};
use cortex_core::format::{DISCONTINUITY, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN};

pub(super) fn run(index: &TraceIndex, q: &Query) -> Result<Page> {
	let (tid, step) = anchor(index, q)?;
	let rows = index.rows(tid, step, 2, None)?;
	let row = rows.first().ok_or_else(|| error("NOT_FOUND", "Step unavailable"))?;
	let decision = branch::decision(row.pc, row.insn, &row.regs)
		.ok_or_else(|| invalid("Expected B.cond, CBZ, CBNZ, TBZ or TBNZ"))?;
	let fall = row.pc.wrapping_add(4);
	let expected = if decision.taken { decision.target } else { fall };
	let gap = DISCONTINUITY | KTRACE_REC_CALL_RETURN | KTRACE_REC_EXT_RETURN | KTRACE_REC_FUNC_RETURN;
	let next = rows.get(1).filter(|r| r.invocation_id == row.invocation_id && r.flags & gap == 0);
	let definition = decision.source.map(|reg| references::definition(index, q, tid, step, reg)).transpose()?;
	Ok(Page::new(json!({
		"tid":tid, "step":step.to_string(), "pc":hex(row.pc), "insn":word(row.insn),
		"instruction":format!("{} {}",row.mnemonic,row.operands).trim_end(),
		"test":decision.test, "taken":decision.taken, "target":hex(decision.target), "fallthrough":hex(fall),
		"expected":hex(expected), "observed":next.map(|r|hex(r.pc)),
		"matches":next.map(|r|r.pc == expected), "source":decision.source.map(|r|reg_name(r as usize)),
		"definition":definition
	})))
}
