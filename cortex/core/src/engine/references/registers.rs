use super::{BLOCK_BUDGET, PAGE_HITS, Page, Workspace, hit};
use crate::arm64::registers::RegisterAccess;
use crate::engine::index::TRACE_PAGE_SIZE;
use crate::engine::parsed::ParsedRow;
use crate::error::Result;
use crate::format::{
	DISCONTINUITY, KTRACE_REC_CALL_RETURN, KTRACE_REC_EXT_RETURN, KTRACE_REC_FUNC_RETURN,
	KTRACE_REC_LOOP_BREAK,
};

const GAP: u16 = DISCONTINUITY
	| KTRACE_REC_CALL_RETURN
	| KTRACE_REC_EXT_RETURN
	| KTRACE_REC_FUNC_RETURN
	| KTRACE_REC_LOOP_BREAK;
const BOUNDARY: &str = "Trace boundary — register dependencies beyond this point are unknown.";

fn opaque(row: &ParsedRow) -> bool {
	row.external || row.svc.is_some()
}

pub(super) fn search(
	data: &Workspace,
	tid: u32,
	origin: u64,
	register: u8,
	source: bool,
	after: bool,
	cursor: Option<u64>,
) -> Result<Page> {
	let thread = &data.threads[&tid];
	let load = |step: u64| thread.blocks[step as usize / TRACE_PAGE_SIZE].read(&data.backing, &data.assembly);
	let mut rows = load(origin)?;
	let mut block = origin as usize / TRACE_PAGE_SIZE;
	let anchor = &rows[origin as usize % TRACE_PAGE_SIZE];
	let invocation = anchor.invocation;
	let mut page = Page::default();
	if cursor.is_none() && source && ((!after && anchor.flags & GAP != 0) || (after && opaque(anchor))) {
		page.stop = Some(origin);
		return Ok(page.finish(BOUNDARY));
	}
	let mut next = cursor.or_else(|| match (source, after) {
		(true, false) => origin.checked_sub(1),
		(false, true) => origin.checked_add(1),
		_ => Some(origin),
	});
	let mut effects = RegisterAccess::new()?;
	let bit = 1u64 << register;
	let mut loaded = 1;
	while let Some(step) = next.filter(|&s| s < thread.count) {
		let index = step as usize / TRACE_PAGE_SIZE;
		if index != block {
			if loaded >= BLOCK_BUDGET {
				page.next = Some(step);
				return Ok(page);
			}
			rows = load(step)?;
			block = index;
			loaded += 1;
		}
		let row = &rows[step as usize % TRACE_PAGE_SIZE];
		let recorded_after_anchor = after && step == origin + 1 && row.flags & DISCONTINUITY == 0;
		if row.invocation != invocation
			|| (!source && step != origin && !recorded_after_anchor && row.flags & GAP != 0)
		{
			page.stop = Some(step);
			return Ok(page.finish(BOUNDARY));
		}
		let Some((reads, writes)) = effects.masks(row.insn) else {
			page.stop = Some(step);
			return Ok(page.finish("Instruction access metadata unavailable."));
		};
		if !source && reads & bit != 0 {
			page.hits.push(hit(data, tid, step, row, "Use"));
		}
		if opaque(row) {
			page.stop = Some(step);
			return Ok(page.finish(BOUNDARY));
		}
		if writes & bit != 0 {
			if source {
				page.hits.push(hit(data, tid, step, row, "Definition"));
			}
			page.stop = Some(step);
			return Ok(page.finish(if source {
				"Reaching definition found."
			} else {
				"The register is overwritten here."
			}));
		}
		if row.changes.iter().any(|&(r, _)| r == register) || (source && row.flags & GAP != 0) {
			page.stop = Some(step);
			return Ok(page.finish(BOUNDARY));
		}
		next = if source { step.checked_sub(1) } else { step.checked_add(1) };
		if page.hits.len() >= PAGE_HITS {
			page.next = next;
			return Ok(page);
		}
	}
	Ok(page.finish(if source {
		"Reached the start of this thread."
	} else {
		"Reached the end of this thread."
	}))
}
