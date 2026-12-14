use super::*;
use cortex_core::DecodeOptions;
use cortex_core::engine::reorder::ReorderQueue;
use cortex_core::format::{KTRACE_REC_FULL_REGS, KTRACE_REG_COUNT};
use cortex_core::model::Integrity;
use mapping::{Header, State};
use std::collections::HashMap;

type Registers = [u64; KTRACE_REG_COUNT];

pub(super) struct Selection {
	pub start: u64,
	pub end: u64,
	pub limited: bool,
	tid: u32,
	pub unlinked: u64,
	first: Option<u64>,
}

impl Selection {
	pub fn report(&self, page: &mut Page) {
		page.scope = json!({"tid":self.tid,"start":self.start.to_string(),"end":self.end.to_string()});
		if let Some(step) = self.first {
			page.warnings.push(json!({
				"code":"SNAPSHOT_LINK_UNAVAILABLE",
				"message":"Snapshot bytes preserved, but the subset lacks the context required to reattach them",
				"count":self.unlinked.to_string(),"first":{"tid":self.tid,"step":step.to_string()}
			}));
		}
	}
}

fn apply(regs: &mut Registers, reset: bool, bytes: &[u8]) {
	if reset {
		regs.fill(0);
	}
	let mut mask = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
	for word in bytes[KTRACE_RECORD_HDR_SIZE..].as_chunks::<8>().0 {
		if let Some(value) = regs.get_mut(mask.trailing_zeros() as usize) {
			*value = u64::from_le_bytes(*word);
		}
		mask &= mask - 1;
	}
}

fn baseline(regs: &Registers, row: &mut Header, bytes: &mut Vec<u8>) {
	row.flags |= KTRACE_REC_FULL_REGS;
	bytes[16..24].copy_from_slice(&((1u64 << KTRACE_REG_COUNT) - 1).to_le_bytes());
	bytes[34..36].copy_from_slice(&row.flags.to_le_bytes());
	bytes.truncate(KTRACE_RECORD_HDR_SIZE);
	for value in regs {
		bytes.extend_from_slice(&value.to_le_bytes());
	}
}

fn timestamp(bytes: &[u8]) -> u64 {
	u64::from_le_bytes(bytes[..8].try_into().unwrap())
}

pub(super) fn copy(
	ktr: &KtrFile,
	q: &Query,
	tid: u32,
	mut write: impl FnMut(Header, &[u8]) -> std::io::Result<()>,
) -> Result<Selection> {
	let start = q.u("start").unwrap_or(0);
	let stop = q.u("end");
	let uncertain = ktr.trailer.capture.source_integrity() != Integrity::Complete;
	let mut source = State::default();
	let mut child = State::default();
	let mut regs = [0; KTRACE_REG_COUNT];
	let mut ticks = HashMap::new();
	let mut failure = None;
	let mut result = Selection { start, end: 0, limited: false, tid, unlinked: 0, first: None };
	let mut emit = |bytes: &mut Vec<u8>| -> cortex_core::Result<bool> {
		if let Err(e) = q.check() {
			failure = Some(e);
			return Ok(false);
		}
		let mut row = Header::read(bytes);
		let reset = source.last.is_none_or(|prev| prev.invocation != row.invocation);
		let Some(step) = source.advance(row, uncertain) else {
			result.limited = true;
			return Ok(true);
		};
		if stop.is_some_and(|end| step >= end) {
			result.limited = true;
			return Ok(false);
		}
		if !row.snapshot() {
			apply(&mut regs, reset || row.flags & KTRACE_REC_FULL_REGS != 0, bytes);
			if step == start || reset && step > start {
				baseline(&regs, &mut row, bytes);
			}
		}
		if step < start {
			result.limited = true;
			return Ok(true);
		}
		let tick = timestamp(bytes);
		if let Some(prev) = ticks.insert(row.invocation, tick) && tick < prev {
			failure = Some(error("INVALID_CLOCK", "Re-indexing this slice would change its logical order")
				.details(json!({
					"tid":tid, "invocation_id":row.invocation, "step":step.to_string(),
					"previous_tick":prev.to_string(), "tick":tick.to_string(), "committed":false
				})));
			return Ok(false);
		}
		if child.advance(row, uncertain).is_none() {
			result.unlinked += 1;
			result.first.get_or_insert(step);
		}
		write(row, bytes)?;
		Ok(true)
	};
	let mut order = ReorderQueue::new(DecodeOptions::default().reorder_window);
	let mut stream = ktr.record_stream()?;
	let mut raw = 0u64;
	let mut buffer = Vec::new();
	let mut skipped = false;
	let mut more = true;
	while more && stream.position() < ktr.records_end {
		if raw.is_multiple_of(4096) {
			q.check()?;
		}
		let offset = stream.position();
		let stamp = stream.read_record(|bytes, _| {
			if Header::read(bytes).tid != tid {
				skipped = true;
				return None;
			}
			buffer.clear();
			buffer.extend_from_slice(bytes);
			Some(timestamp(bytes))
		}).map_err(|e| corrupt(e, raw, offset))?;
		raw += 1;
		if let Some(stamp) = stamp.flatten() {
			more = order.push_keyed(tid, stamp, std::mem::take(&mut buffer), &mut |mut bytes| {
				let keep = emit(&mut bytes)?;
				buffer = bytes;
				Ok(keep)
			})?;
		}
	}
	if more {
		order.finish(&mut |mut bytes| emit(&mut bytes))?;
	}
	if let Some(e) = failure {
		return Err(e);
	}
	if source.next == 0 {
		return Err(error("NOT_FOUND", "Unknown thread").details(json!({"tid":tid})));
	}
	result.end = stop.unwrap_or(source.next);
	if start > result.end || result.end > source.next {
		return Err(outside().details(json!({"tid":tid,"step_count":source.next.to_string()})));
	}
	result.limited |= skipped;
	Ok(result)
}
