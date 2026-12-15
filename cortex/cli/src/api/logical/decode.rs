use super::*;
use cortex_core::arm64::reg_name;
use cortex_core::engine::search_index::Events;
use cortex_core::model::AccessKind;
use serde::ser::SerializeMap;

fn events(row: &TraceStep) -> Vec<&'static str> {
	Events::of(row).names()
}

fn selection(index: &TraceIndex, q: &Query, page: &mut Page) -> Result<Vec<Window>> {
	let mut ranges = windows(index, q)?;
	if let Some(step) = q.u("step") {
		let r = &mut ranges[0];
		check_step(r.tid, step, r.count, None)?;
		let before = q.u("before").unwrap_or(0);
		let after = q.u("after").unwrap_or(0);
		r.start = step.saturating_sub(before);
		r.end = (step + 1).saturating_add(after).min(r.count);
		page.data["window"] = json!({
			"start":r.start.to_string(),"end":r.end.to_string(),
			"clipped_before":before > step,"clipped_after":after > r.count - step - 1
		});
	} else if let Some(steps) = q.args.get("steps") {
		let steps = steps
			.as_array()
			.filter(|v| (1..=4096).contains(&v.len()))
			.ok_or_else(|| invalid("--steps requires 1 to 4096 step numbers"))?;
		let r = ranges[0];
		ranges.clear();
		for (i, value) in steps.iter().enumerate() {
			let step = value
				.as_u64()
				.or_else(|| value.as_str()?.parse().ok())
				.ok_or_else(|| invalid("Invalid step number"))?;
			check_step(r.tid, step, r.count, Some(i))?;
			ranges.push(Window { start: step, end: step + 1, ..r });
		}
	}
	Ok(ranges)
}

fn detail(ctx: &Context, q: &Query, step: &Step, item: &mut Value) -> Result<()> {
	let row = step.row;
	let mut reasons = json!({});
	if q.wants("timestamp") {
		item["timestamp"] = json!(row.timestamp.to_string());
	}
	if q.wants("cpu") {
		item["cpu"] = json!(row.cpu);
	}
	if q.wants("depth") {
		item["depth"] = json!(row.depth);
	}
	if q.wants("events") {
		item["events"] = json!(events(row));
	}
	if ["module", "module_offset", "symbol", "symbol_offset"].iter().any(|s| q.wants(s)) {
		let loc = ctx.resolve(row.pc)?;
		let mapped = !loc.module.is_empty();
		item["module"] = json!(mapped.then_some(&loc.module));
		item["module_offset"] = json!(mapped.then(|| hex(loc.module_offset)));
		item["symbol"] = json!(loc.symbol);
		item["symbol_offset"] = json!(loc.symbol.as_ref().map(|_| hex(loc.symbol_offset)));
		for key in ["module", "module_offset", "symbol", "symbol_offset"] {
			if q.wants(key) && item[key].is_null() {
				reasons[key] = json!(if mapped { "not_recorded" } else { "unmapped" });
			}
		}
	}
	if q.wants("regs_before") {
		item["regs_before"] =
			row.regs.iter().enumerate().map(|(i, &value)| (reg_name(i).to_owned(), json!(hex(value)))).collect();
	}
	if q.wants("vectors_before") {
		if let Some(vectors) = &row.vectors {
			item["vectors_before"] = vectors.values().enumerate()
				.map(|(i, value)| (format!("V{i}"), json!(value))).collect();
		} else {
			item["vectors_before"] = Value::Null;
			reasons["vectors_before"] = json!("not_recorded");
		}
	}
	if q.wants("after_status") {
		item["after_status"] = json!(if step.after { "known" } else { "unknown" });
	}
	if q.wants("deltas") {
		if step.after {
			item["deltas"] = row
				.deltas
				.iter()
				.map(|d| {
					json!({
						"name":d.name,"before":hex(d.before),"after":hex(d.after),"confidence":"derived"
					})
				})
				.collect();
		} else {
			item["deltas"] = Value::Null;
			reasons["deltas"] = json!("boundary");
		}
	}
	if q.wants("raw_index") || q.wants("byte_offset") || q.wants("mem") && !row.mem.is_empty() {
		let loc = physical::locate(ctx, q, row.tid, row.step)?;
		for (key, value) in
			[("raw_index", loc.as_ref().map(|v| v.raw_index)), ("byte_offset", loc.as_ref().map(|v| v.byte_offset))] {
			if q.wants(key) {
				item[key] = json!(value.map(|v| v.to_string()));
				if value.is_none() {
					reasons[key] = json!("not_indexed");
				}
			}
		}
		if q.wants("mem") {
			let mut snaps = loc.iter().flat_map(|v| &v.snapshots);
			item["mem"] = row
				.mem
				.iter()
				.enumerate()
				.map(|(i, m)| {
					let raw = if m.kind == AccessKind::Snapshot {
						snaps.next().copied()
					} else {
						loc.as_ref().map(|v| v.raw_index)
					};
					json!({"access_index":i,"kind":m.kind,"address":hex(m.addr),"size":m.size,
					"value":m.value.map(hex),"confidence":m.confidence(),"raw_index":raw.map(|v| v.to_string())})
				})
				.collect();
		}
	} else if q.wants("mem") {
		item["mem"] = json!([]);
	}
	if q.wants("svc") {
		item["svc"] = json!(row.svc.as_ref().map(|v| json!({
			"number":v.number,"name":v.name,"args":v.args.map(hex),"ret":v.ret.map(hex)
		})));
	}
	if reasons.as_object().is_some_and(|v| !v.is_empty()) {
		item["unavailable"] = reasons;
	}
	Ok(())
}

const COMPACT: &str = "invocation_id segment_id kind pc insn mnemonic operands call_id flags call_target";

struct Row<'a> {
	step: &'a Step<'a>,
	fields: &'a [&'static str],
	request: Option<u64>,
	call_target: Value,
	extra: Value,
}

impl serde::Serialize for Row<'_> {
	fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
		let mut output = serializer.serialize_map(None)?;
		let row = self.step.row;
		let kind = physical::kind(row.insn, row.flags);
		let code = kind != "control";
		output.serialize_entry("tid", &row.tid)?;
		output.serialize_entry("step", &row.step.to_string())?;
		if let Some(request) = self.request {
			output.serialize_entry("request_index", &request)?;
		}
		for &field in self.fields {
			match field {
				"invocation_id" => output.serialize_entry(field, &row.invocation_id)?,
				"segment_id" => output.serialize_entry(field, &self.step.segment.to_string())?,
				"kind" => output.serialize_entry(field, kind)?,
				"pc" => output.serialize_entry(field, &hex(row.pc))?,
				"insn" => output.serialize_entry(field, &code.then(|| word(row.insn)))?,
				"mnemonic" => output.serialize_entry(field, &code.then_some(&row.mnemonic))?,
				"operands" => output.serialize_entry(field, &code.then_some(&row.operands))?,
				"call_id" => output.serialize_entry(field, &row.call_id)?,
				"call_target" => output.serialize_entry(field, &self.call_target)?,
				"flags" => output.serialize_entry(field, &row.flags)?,
				_ => unreachable!(),
			}
		}
		if let Some(extra) = self.extra.as_object() {
			for (key, value) in extra {
				output.serialize_entry(key, value)?;
			}
		}
		output.end()
	}
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.index()?;
	let mut page = Page::new(json!({"unit":"step"}));
	let ranges = selection(index, q, &mut page)?;
	let discrete = q.args.get("steps").is_some();
	let fields = COMPACT.split_ascii_whitespace().filter(|key| q.wants(key)).collect::<Vec<_>>();
	let full = q.args["fields"].as_array().map_or(q.s("detail") == Some("full"), |keys| {
		keys.iter().filter_map(Value::as_str).any(|k| !spec::in_set(COMPACT, k) && !spec::in_set(q.shape.keys, k))
	});
	let regs = full && (q.wants("regs_before") || q.wants("vectors_before") || q.wants("deltas"));
	let mut selected = Selection::new(ctx, q, ranges, regs, q.wants("mnemonic") || q.wants("operands"))?;
	scope(&mut page, q, &selected.ranges);
	if selected.inv.is_none() && selected.owner.is_none() {
		page.total = Some(selected.total);
	}
	let start = q.pos.as_u64().unwrap_or(0);
	let total = selected.total;
	page.scanned = Some(0);
	for pos in start..total {
		page.scanned = Some(pos - start + 1);
		let step = selected.read(q, pos)?;
		if !step.included {
			continue;
		}
		let mut extra = Value::Null;
		if full {
			detail(ctx, q, &step, &mut extra)?;
			if let Some(obj) = extra.as_object_mut() {
				obj.retain(|key, _| key == "unavailable" || q.wants(key));
			}
		}
		let call_target = if let Some(name) = step.row.call_target.as_ref().filter(|_| q.wants("call_target")) {
			let call = target(index, step.row)?;
			let alias = call.and_then(|n| index.alias(n));
			json!({
				"call_id":call.map(|v| v.id),"va":call.map(|v| hex(v.target_va)),
				"module":call.map(|v| &v.module),"name":alias.as_ref().unwrap_or(name),"external":step.row.call_is_external
			})
		} else {
			Value::Null
		};
		let row = Row { step: &step, fields: &fields, request: discrete.then_some(pos), call_target, extra };
		if !page.write_row(q, &row, json!(pos + 1)) {
			if pos + 1 == total {
				page.next = None;
			}
			break;
		}
	}
	Ok(page)
}
