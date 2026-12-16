mod content;
mod notes;
mod strings;
pub(super) use strings::{Group, Summary};

use super::*;
use cortex_core::engine::inventory::Inventory;
use cortex_core::model::TraceSessionInfo;

pub(super) fn inventory<'a>(ctx: &'a Context, q: &Query) -> Result<&'a Inventory> {
	context::cached(&ctx.inventory, || {
		let result = ctx.index()?.inventory(|| q.check().is_err());
		q.check()?;
		Ok(result?)
	})
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let mut page = match (q.cmd.as_str(), q.view("")) {
		("strings", view) => strings::run(ctx, q, view)?,
		("info", "overview") => overview(ctx, q)?,
		("info", "threads") => threads(ctx, q)?,
		("info", "invocations") => invocations(ctx, q)?,
		("notes", view) => notes::run(ctx, q, view)?,
		_ => content::run(ctx, q)?,
	};
	if let Some(ktr) = ctx.reader()?.ktr()
		&& !ktr.trailer.invalid_symbols.is_empty() {
		page.warnings.push(json!({
			"code":"INVALID_SYMBOLS", "message":"One or more embedded symbol tables could not be parsed",
			"count":ktr.trailer.invalid_symbols.len().to_string(), "first":null
		}));
	}
	Ok(page)
}

fn threads(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.index()?;
	let summary = inventory(ctx, q)?;
	let mut page = Page::new(json!({"unit":"threads"}));
	let threads = index.status().threads;
	page.list(q, threads.len(), |i| {
		let t = &threads[i];
		let info = &summary[&t.tid];
		Ok(json!({
			"tid":t.tid, "step_count":t.step_count.to_string(), "call_count":t.call_count.to_string(),
			"external_call_count":t.ext_call_count.to_string(), "invocation_count":info.invocations.len().to_string(),
			"segment_count":index.segments(t.tid)?.len().to_string(), "clock_status":index.clock_status(t.tid),
			"first_tick":info.first_tick.map(|t|t.to_string()), "last_tick":info.last_tick.map(|t|t.to_string())
		}))
	})?;
	Ok(page)
}

fn invocations(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.index()?;
	let tids = if let Some(tid) = q.n("tid") {
		vec![tid]
	} else {
		index.status().threads.into_iter().map(|t| t.tid).collect()
	};
	let mut page = Page::new(json!({"unit":"invocations"}));
	let mut groups = Vec::with_capacity(tids.len());
	let mut total = 0;
	for tid in tids {
		let rows = index.invocations(tid, || q.check().is_err());
		q.check()?;
		let rows = rows?;
		let base = total;
		total += rows.len();
		groups.push((base, tid, rows));
	}
	page.list(q, total, |i| {
		let (base, tid, rows) = &groups[groups.partition_point(|g| g.0 <= i) - 1];
		let v = &rows[i - base];
		Ok(json!({
			"tid":tid, "invocation_id":v.id, "first_step":v.first.to_string(), "last_step":v.last.to_string(),
			"step_count":v.steps.to_string(), "segment_count":v.segments.to_string(), "root_count":v.roots.to_string()
		}))
	})?;
	Ok(page)
}

pub(super) fn capture(info: &TraceSessionInfo) -> Value {
	let (mut capture, meta) = crate::render::capture_json(info);
	capture["meta"] = meta;
	stringify_counts(&mut capture);
	capture
}

pub(super) fn capture_steps(info: &TraceSessionInfo) -> Value {
	json!(crate::render::capture_steps(info).map(|n| n.to_string()))
}

fn stringify_counts(value: &mut Value) {
	if let Some(object) = value.as_object_mut() {
		for (key, field) in object {
			if field.is_number() && !spec::in_set("result_flags cfg_flags stop_reason", key) {
				*field = json!(field.to_string());
			} else {
				stringify_counts(field);
			}
		}
	}
}

pub(super) fn counts(ctx: &Context, q: &Query, full: bool) -> Result<Value> {
	let reader = ctx.reader()?;
	let session = reader.session_info();
	let mut values = if full && ctx.is_ktr() {
		physical::counts(ctx, q)?
	} else {
		json!({
			"raw_records":null, "non_snapshot_records":null, "vector_records":null, "snapshots":null, "attached_snapshots":null,
			"unattached_snapshots":null, "instruction_steps":null
		})
	};
	let status = reader.status();
	values["capture_steps"] = capture_steps(session);
	values["indexed_steps"] =
		json!(status.done.then(|| status.threads.iter().map(|t| t.step_count).sum::<u64>().to_string()));
	values["threads"] = json!(status.done.then(|| status.threads.len().to_string()));
	if full && !ctx.is_ktr() {
		values["instruction_steps"] =
			json!(inventory(ctx, q)?.values().map(|s| s.instructions).sum::<u64>().to_string());
	}
	values["maps"] = json!(reader.map_regions().len().to_string());
	values["symbols"] = json!(ctx.symbol_count()?.map(|n| n.to_string()));
	Ok(values)
}

fn supports_notes(reader: &TraceIndex) -> bool {
	reader.archive_version().is_some()
}

pub(super) fn symbol_status(ctx: &Context, page: &mut Page) -> Result<()> {
	let reader = ctx.reader()?;
	let available = page.data["counts"]["symbols"].as_str().is_some_and(|v| v != "0");
	let entries = &reader.session_info().sym_libs;
	let status = if available {
		json!({"status":"available","reason":null})
	} else if !entries.is_empty() && reader.embedded_symbols().is_none() {
		page.warnings.push(json!({
			"code":"SYMBOL_SOURCE_REQUIRED","count":entries.len().to_string(),"first":null,
			"message":"The archive lists symbol tables without entries. Use --symbol-source <original.ktr> or attach --so."
		}));
		json!({"status":"unavailable","reason":"not_indexed"})
	} else {
		json!({"status":"unavailable","reason":"not_recorded"})
	};
	page.data["capabilities"]["symbols"] = status;
	if ctx.symbol_source.is_some() {
		page.data["origin"]["origin_check"] = json!("metadata");
	}
	Ok(())
}

fn overview(ctx: &Context, q: &Query) -> Result<Page> {
	let fast = q.flag("fast");
	let reader = if fast { ctx.reader()? } else { ctx.index()? };
	let info = reader.session_info();
	let legacy = reader.archive_version().is_some_and(|v| v < 5);
	let built = reader.status().done;
	let maps = reader.map_regions();
	let counts = counts(ctx, q, !fast)?;
	let mut capabilities = json!({});
	for name in "bytes ktr_raw sections steps invocations maps registers memory calls dynamic_strings static_strings cfg taint references stats diff clock notes split".split_ascii_whitespace() {
		let ready = match name {
			"bytes" => Some(true),
			"ktr_raw" | "sections" | "split" => Some(ctx.is_ktr()),
			"notes" => Some(supports_notes(reader)),
			"maps" => Some(!maps.is_empty() || reader.ktr().is_some_and(|file| file.trailer.maps_raw.is_some())),
			"static_strings" if !ctx.so.is_empty() => Some(true),
			"static_strings" if built => Some(reader.has_static_image()?),
			"clock" => ctx.inventory.get().map(|threads| threads.keys().any(|&tid| reader.clock_status(tid) == "usable")),
			_ => built.then_some(true),
		};
		let (status, reason) = match ready {
			Some(true) => ("available", None),
			Some(false) => ("unavailable", Some("not_recorded")),
			None => ("unchecked", Some("not_scanned")),
		};
		capabilities[name] = json!({"status":status,"reason":reason});
	}
	let ranges: Vec<_> = info.ranges.iter().map(|r| json!({"start":hex(r.start),"end":hex(r.end)})).collect();
	let mut page = Page::new(json!({
		"arch":"aarch64", "target_pid":info.target_pid, "module_name":info.module_name,
		"module_base":hex(info.module_base), "entry_pc":hex(info.entry_pc), "ranges":ranges,
		"origin":{"ktr_version":info.version,"ktr_bytes":info.file_bytes.to_string(),
			"origin_check":if legacy {"metadata"} else {"none"}},
		"index":{"state":if !built {"unloaded"} else if legacy {"rebuilt"} else {"ready"},
			"revision":ctx.source()["trace_id"],"rules_version":"2"},
		"counts":counts,"capture":capture(info),"capabilities":capabilities
	}));
	symbol_status(ctx, &mut page)?;
	Ok(page)
}
