use super::*;
use cortex_core::engine::diff::{self as core, Counts, FunctionDelta, Pair, Range, Site};

struct Selection {
	range: Range,
	filter: Option<u32>,
	scope: Value,
}

fn selection(index: &TraceIndex, side: &str, q: &Query) -> Result<Selection> {
	let tid = q.n(&format!("{side}_tid")).ok_or_else(|| invalid(format!("Missing --{side}-tid")))?;
	let count = length(index, tid)?;
	let call = q.n(&format!("{side}_call"));
	let start = q.u(&format!("{side}_start"));
	let end = q.u(&format!("{side}_end"));
	let mut scope = json!({"tid":tid});
	let mut filter = None;
	let [start, end] = if let Some(id) = call {
		if start.is_some() || end.is_some() {
			return Err(invalid(format!("Conflicting {side} call and step selections")));
		}
		let n = node(index, tid, id)?;
		let mode = q.s("scope").unwrap_or("inclusive");
		if mode == "self" {
			filter = Some(id);
		}
		if n.total_steps == 0 || filter.is_some() && n.self_steps == 0 {
			return Err(error("OUT_OF_RANGE", "Selected call body is empty").details(json!({
				"side":side,"tid":tid,"call_id":id,"step":n.start_step.to_string()
			})));
		}
		scope["call"] = json!(id);
		scope["scope"] = json!(mode);
		[n.body_start(), n.end_step + 1]
	} else {
		interval(tid, count, start, end, true)?
	};
	scope["start"] = json!(start.to_string());
	scope["end"] = json!(end.to_string());
	Ok(Selection { range: Range { tid, start, end: Some(end - 1) }, filter, scope })
}

fn site(ctx: &Context, tid: u32, site: Option<&Site>) -> Result<Value> {
	let Some(s) = site else { return Ok(Value::Null) };
	let location = ctx.resolve(s.pc)?;
	let mapped = !location.module.is_empty();
	let mut value = json!({
		"tid":tid,"step":s.step.to_string(),"call_id":s.call,"pc":hex(s.pc),
		"module":mapped.then_some(location.module),"module_offset":mapped.then(||hex(location.module_offset)),
		"symbol":location.symbol,"insn":s.insn.map(word),"mnemonic":s.mnemonic,"operands":s.operands
	});
	if !mapped {
		value["unavailable"] = json!({"module":"unmapped","module_offset":"unmapped"});
	}
	if value["symbol"].is_null() {
		value["unavailable"]["symbol"] = json!(if mapped { "not_recorded" } else { "unmapped" });
	}
	if s.insn.is_none() {
		for field in ["insn", "mnemonic", "operands"] {
			value["unavailable"][field] = json!("not_applicable");
		}
	}
	Ok(value)
}

pub(super) fn path(ctx: &Context, q: &Query) -> Result<Page> {
	let right = ctx.right(q)?;
	let left_index = ctx.index()?;
	let a = selection(left_index, "left", q)?;
	q.check()?;
	let right_index = right.index()?;
	let b = selection(right_index, "right", q)?;
	let include = q.flag("include_code");
	let diff = checked(
		q,
		core::compare_scoped(left_index, right_index, [a.range, b.range], [a.filter, b.filter], include, |_, _| {
			q.check().is_ok()
		}),
	)?;
	let pair = |p: &Pair| -> Result<Value> {
		Ok(json!({
			"left":site(ctx, a.range.tid, p.left.as_ref())?,
			"right":site(right, b.range.tid, p.right.as_ref())?
		}))
	};
	let result = match diff.reason {
		"boundary" | "unmapped" => "unknown",
		"equal" => "equal",
		_ => "different",
	};
	let basis = if std::ptr::eq(ctx, right) {
		"va"
	} else if diff.reason == "unmapped" {
		if diff.matched == 0 { "unknown" } else { "mixed" }
	} else if diff.reason == "boundary" && diff.matched == 0 {
		"unknown"
	} else {
		"image_offset"
	};
	let mut page = Page::new(json!({
		"right_source":right.source(),"result":result,"reason":diff.reason,"confidence":diff.confidence,
		"match_basis":basis,"include_code":include,"matched":diff.matched.to_string(),
		"previous":diff.previous.as_ref().map(pair).transpose()?, "at":pair(&diff.at)?
	}));
	page.scope = json!({"left":a.scope,"right":b.scope});
	Ok(page)
}

fn side(tid: u32, counts: &Counts) -> Value {
	if counts.calls == 0 {
		return Value::Null;
	}
	json!({
		"name":counts.name,"calls":counts.calls.to_string(),"self_steps":counts.self_steps.to_string(),
		"child_calls":counts.child_calls.to_string(),"first":{"tid":tid,"call_id":counts.first_call}
	})
}

fn delta(row: &FunctionDelta, tids: [u32; 2]) -> Value {
	let (a, b) = (&row.left, &row.right);
	let offset = row.image.is_some();
	let change = |x: u64, y: u64| (i128::from(y) - i128::from(x)).to_string();
	let delta = row.side.is_none().then(|| {
		json!({
			"calls":change(a.calls,b.calls),"self_steps":change(a.self_steps,b.self_steps),
			"child_calls":change(a.child_calls,b.child_calls)
		})
	});
	json!({
		"key":{
			"module":row.image,"offset":offset.then(||hex(row.offset)),"va":(!offset).then(||hex(row.offset)),
			"side":row.side.map(|side| if side == 0 { "left" } else { "right" })
		},
		"match_basis":if row.side.is_some() { "unknown" } else if offset { "image_offset" } else { "va" },
		"confidence":row.confidence, "status":row.status(),
		"left":side(tids[0],a), "right":side(tids[1],b), "delta":delta
	})
}

pub(super) fn profile(ctx: &Context, q: &Query) -> Result<Cache> {
	let right = ctx.right(q)?;
	let left_index = ctx.index()?;
	let a = selection(left_index, "left", q)?;
	q.check()?;
	let right_index = right.index()?;
	let b = selection(right_index, "right", q)?;
	let tids = [a.range.tid, b.range.tid];
	let mut rows = checked(q, core::function_changes(left_index, right_index, tids, || q.check().is_err()))?;
	let mut unchanged = 0usize;
	let mut unmatched = 0usize;
	let total = rows.len();
	let all = q.flag("include_unchanged");
	rows.retain(|row| match row.status() {
		"unchanged" => {
			unchanged += 1;
			all
		}
		"unmatched" => {
			unmatched += 1;
			true
		}
		_ => true,
	});
	let data = json!({
		"unit":"function_delta", "right_source":right.source(),
		"changed":(total - unchanged - unmatched).to_string(), "unchanged":unchanged.to_string(),
		"unmatched":unmatched.to_string()
	});
	let mut cache = Cache::new(q, data, rows.len(), move |_, i| Ok(delta(&rows[i], tids)));
	cache.scope = json!({"left":a.scope,"right":b.scope});
	Ok(cache)
}
