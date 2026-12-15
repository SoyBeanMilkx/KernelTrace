use super::*;
use cortex_core::engine::profile::{Group, InstructionKey, Location, Scope};
use std::cmp::Reverse;

fn call(at: Location) -> Value {
	json!({"tid":at.tid, "call_id":at.id})
}

fn decimal(n: u64, d: u64) -> Option<String> {
	if d == 0 {
		return None;
	}
	let value = (u128::from(n) * 1_000_000 + u128::from(d / 2)) / u128::from(d);
	let raw = format!("{}.{:06}", value / 1_000_000, value % 1_000_000);
	Some(raw.trim_end_matches('0').trim_end_matches('.').to_owned())
}

pub(super) fn build(index: &TraceIndex, q: &Query) -> Result<Cache> {
	let group = q.s("group").unwrap_or("function");
	let tid = q.n("tid");
	let mut selected_calls = 0u64;
	let mut selected_steps = 0u64;
	let mut thread_count = 0u64;
	let mut range = None;
	if tid.is_none() && (q.u("start").is_some() || q.u("end").is_some() || group == "timeline") {
		return Err(invalid("A timeline or range requires --tid"));
	}
	for thread in index.status().threads {
		if tid.is_some_and(|id| id != thread.tid) {
			continue;
		}
		thread_count += 1;
		let [start, end] = interval(thread.tid, thread.step_count, q.u("start"), q.u("end"), group == "timeline")?;
		if tid.is_some() {
			range = Some([start, end]);
		}
		selected_steps += end - start;
		if start < end {
			let nodes = index.nodes(thread.tid)?;
			let limit = nodes.partition_point(|n| n.start_step < end);
			selected_calls +=
				if start == 0 { limit } else { nodes[..limit].iter().filter(|n| n.end_step >= start).count() } as u64;
		}
		q.check()?;
	}
	if tid.is_some() && thread_count == 0 {
		return Err(error("NOT_FOUND", "Unknown thread").details(json!({"tid":tid})));
	}
	let data = json!({
		"unit":group, "group":group, "selected_steps":selected_steps.to_string(),
		"selected_calls":selected_calls.to_string(), "thread_count":thread_count.to_string()
	});
	let scope = Scope { tid, range };
	let mut cache = match group {
		"function" | "module" | "thread" => metrics(index, q, data, scope, group, selected_steps)?,
		"pc" | "mnemonic" => instructions(index, q, data, scope, group == "mnemonic")?,
		"instances" | "callers" | "callees" => target(index, q, data, scope, group)?,
		"stack" => stack(index, q, data, scope)?,
		"timeline" => timeline(index, q, data, tid.unwrap(), range.unwrap())?,
		_ => return Err(invalid("Unknown stats group")),
	};
	cache.scope["group"] = json!(group);
	if let (Some(tid), Some([start, end])) = (tid, range) {
		cache.scope["tid"] = json!(tid);
		cache.scope["start"] = json!(start.to_string());
		cache.scope["end"] = json!(end.to_string());
	}
	Ok(cache)
}

fn metrics(index: &TraceIndex, q: &Query, data: Value, scope: Scope, group: &str, selected: u64) -> Result<Cache> {
	let group = match group {
		"function" => Group::Function,
		"module" => Group::Module,
		_ => Group::Thread,
	};
	let work = query::Workload::new(q, "self_steps");
	let mut rows = checked(q, index.profile(scope, group))?.rows;
	rows.retain(|r| work.keep(r.total, r.own));
	if q.s("sort_by") == Some("total_steps") || q.s("direction") == Some("asc") {
		rows.sort_unstable_by_key(|r| (work.rank(r.total, r.own), r.first.tid, r.first.id));
	}
	Ok(Cache::new(q, data, rows.len(), move |_, i| {
		let r = &rows[i];
		let key = match group {
			Group::Function => json!(hex(r.target_va)),
			Group::Module => json!(r.module),
			Group::Thread => json!(r.first.tid),
		};
		Ok(json!({
			"key":key, "name":r.name, "module":(group != Group::Thread).then_some(&r.module), "first":call(r.first),
			"calls":r.calls.to_string(), "self_steps":r.own.to_string(), "inclusive_steps":r.total.to_string(),
			"min_self":r.min.to_string(), "median_self":r.median.to_string(), "p95_self":r.p95.to_string(),
			"max_self":r.max.to_string(), "mean_self":decimal(r.own, r.calls as u64), "self_ratio":decimal(r.own, selected)
		}))
	}))
}

fn stack(index: &TraceIndex, q: &Query, data: Value, scope: Scope) -> Result<Cache> {
	let rows = checked(q, index.stack_profile(scope))?;
	let mut order: Vec<_> = (0..rows.len()).collect();
	order.sort_unstable_by_key(|&id| (Reverse(rows[id].steps), id));
	Ok(Cache::new(q, data, order.len(), move |index, i| {
		let id = order[i];
		let frame = &rows[id];
		let n = node(index, frame.first.tid, frame.first.id)?;
		Ok(json!({
			"frame_id":id.to_string(), "parent_frame_id":frame.parent.map(|id| id.to_string()),
			"tid":n.tid, "target_va":hex(n.target_va), "name":frame.name, "depth":frame.depth,
			"calls":frame.calls.to_string(), "self_steps":frame.own.to_string(),
			"inclusive_steps":frame.steps.to_string(), "first":call(frame.first)
		}))
	}))
}

fn instructions(index: &TraceIndex, q: &Query, data: Value, scope: Scope, mnemonic: bool) -> Result<Cache> {
	let rows = checked(q, index.instruction_profile(scope, mnemonic, || q.check().is_err()))?;
	let count = rows.iter().map(|r| r.hits).sum();
	Ok(Cache::new(q, data, rows.len(), move |_, i| {
		let r = &rows[i];
		let key = match &r.key {
			InstructionKey::Address(pc, insn) => json!({"pc":hex(*pc),"insn":word(*insn)}),
			InstructionKey::Mnemonic(name) => json!(name),
		};
		Ok(json!({
			"key":key, "hits":r.hits.to_string(), "ratio":decimal(r.hits, count),
			"first":{"tid":r.first.0,"step":r.first.1.to_string()},
			"last":{"tid":r.last.0,"step":r.last.1.to_string()}
		}))
	}))
}

fn target(index: &TraceIndex, q: &Query, mut data: Value, scope: Scope, group: &str) -> Result<Cache> {
	let target = q.u("target").ok_or_else(|| invalid("This group requires --target"))?;
	let instances = group == "instances";
	let reorder = q.s("sort_by") == Some("self_steps") || q.s("direction") == Some("asc");
	let mut summary =
		checked(q, index.target_profile(scope, target, instances && !reorder, 0, if instances { usize::MAX } else { 0 }))?;
	if !instances {
		let rows = if group == "callers" { summary.callers } else { summary.callees };
		return Ok(Cache::new(q, data, rows.len(), move |index, i| {
			let edge = &rows[i];
			let n = node(index, edge.first.tid, edge.first.id)?;
			Ok(json!({
				"target_va":hex(edge.target_va), "module":n.module, "name":edge.name,
				"first":call(edge.first), "calls":edge.calls.to_string(), "steps":edge.steps.to_string()
			}))
		}));
	}
	data["histogram"] = Value::Array(
		summary
			.histogram
			.into_iter()
			.map(|(lower, count)| {
				let upper = if lower == 0 { Some(1) } else { lower.checked_mul(2) };
				json!({"lower":lower.to_string(), "upper":upper.map(|n| n.to_string()), "count":count.to_string()})
			})
			.collect(),
	);
	let work = query::Workload::new(q, "total_steps");
	summary.rows.retain(|r| work.keep(r.total, r.own));
	if reorder {
		summary.rows.sort_unstable_by_key(|r| (work.rank(r.total, r.own), r.at.tid, r.at.id));
	}
	let threshold = summary.outlier_above;
	data["eligible_count"] = json!(summary.eligible_count.to_string());
	data["outlier_above"] = json!(threshold.map(|v| v.to_string()));
	Ok(Cache::new(q, data, summary.rows.len(), move |index, i| {
		let row = &summary.rows[i];
		let n = node(index, row.at.tid, row.at.id)?;
		let high = threshold.filter(|_| row.full && row.total > 0).map(|v| row.total > v);
		Ok(json!({
			"tid":n.tid, "call_id":n.id, "callsite_step":n.parent_id.map(|_| row.start.to_string()),
			"body_start":n.body_start().to_string(), "self_steps":row.own.to_string(),
			"inclusive_steps":row.total.to_string(), "child_calls":row.children.to_string(),
			"clipped":!row.full, "high":high
		}))
	}))
}

fn timeline(index: &TraceIndex, q: &Query, mut data: Value, tid: u32, range: [u64; 2]) -> Result<Cache> {
	let axis = q.s("axis").unwrap_or("step");
	let bins = q.u("bins").unwrap_or(128);
	if !(1..=1024).contains(&bins) {
		return Err(invalid("--bins must be between 1 and 1024"));
	}
	let time = axis == "time";
	if time && !checked(q, index.scan_clock(tid, |_, _| q.check().is_ok()))? {
		return Err(error("INVALID_CLOCK", "Missing, reversed or zero-span timestamps")
			.details(json!({"tid":tid,"clock_status":index.clock_status(tid)})));
	}
	let summary = index.timeline_with_ticks(tid, range, bins, time).map_err(|e| match e {
		cortex_core::CortexError::InvalidArg(msg) if time => error("INVALID_CLOCK", msg),
		other => other.into(),
	})?;
	let status = index.clock_status(tid);
	let info = index.session_info();
	let freq = info
		.meta
		.as_ref()
		.map(|m| m.cntfrq)
		.filter(|&v| v > 0)
		.or_else(|| info.capture.subset.as_ref()?.cntfrq.filter(|&v| v > 0));
	data["axis"] = json!(axis);
	data["bins"] = json!(summary.bins.len());
	data["ticks"] = json!(summary.ticks);
	data["cntfrq"] = json!(freq.map(|v| v.to_string()));
	data["clock_status"] = json!(status);
	let mut cache = Cache::new(q, data, summary.bins.len(), move |_, i| {
		let bin = &summary.bins[i];
		let mut row = json!({
			"bin_index":i, "start":bin.start.to_string(), "end":bin.end.to_string(),
			"steps":(bin.end - bin.start).to_string(), "first_tick":bin.first_tick.map(|v| v.to_string()),
			"last_tick":bin.last_tick.map(|v| v.to_string()), "calls":bin.calls.to_string(),
			"memory_steps":bin.memory.to_string(), "max_depth":bin.depth,
			"boundaries":bin.boundaries.to_string(), "gap":(status != "unchecked").then_some(bin.gap)
		});
		if status == "unchecked" {
			row["unavailable"] = json!({"gap":"not_scanned"});
		}
		Ok(row)
	});
	cache.scope = json!({"axis":axis, "bins":bins});
	Ok(cache)
}
