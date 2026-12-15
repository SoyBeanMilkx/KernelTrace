use super::*;
use cortex_core::engine::references::{Hit, Query as Reference};

fn item(tid: u32, hit: &Hit) -> Result<Value> {
	Ok(json!({
		"tid":tid, "step":hit.step.to_string(), "pc":pc(&hit.pc)?,
		"instruction":hit.instruction, "function":hit.function, "kind":hit.kind
	}))
}

pub(super) fn definition(index: &TraceIndex, q: &Query, tid: u32, step: u64, register: u8) -> Result<Value> {
	let mut cursor = None;
	loop {
		let query = Reference::Register { step, register, source: true, after: false };
		let result = checked(q, index.references(tid, query, cursor))?;
		cursor = result.next;
		if cursor.is_none() {
			return Ok(json!({
				"hit":result.hits.first().map(|h|item(tid, h)).transpose()?,
				"stop":stop(result.stop, result.reason.unwrap())
			}));
		}
	}
}

pub(super) fn run(index: &TraceIndex, q: &Query) -> Result<Page> {
	let (tid, step) = anchor(index, q)?;
	let register = query::register(q.s("reg").unwrap())? as u8;
	let source = q.view("") == "definitions";
	let after = q.s("at") == Some("after");
	let mut cursor = q.pos.as_u64();
	let mut page = Page::new(json!({"unit":"references", "stop":null}));
	for _ in 0..32 {
		let query = Reference::Register { step, register, source, after };
		let result = checked(q, index.references(tid, query, cursor))?;
		for (i, hit) in result.hits.iter().enumerate() {
			let next = result.hits.get(i + 1).map(|h| h.step).or(result.next);
			if !page.push(q, item(tid, hit)?, json!(next)) {
				if next.is_some() {
					return Ok(page);
				}
				page.next = None;
			}
		}
		cursor = result.next;
		if cursor.is_none() {
			page.data["stop"] = stop(result.stop, result.reason.unwrap());
			return Ok(page);
		}
	}
	page.reason = "scan_budget";
	page.next = Some(json!(cursor));
	Ok(page)
}
