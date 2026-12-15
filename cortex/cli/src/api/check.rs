use super::*;
use cortex_core::model::Integrity;

struct Group<'a> {
	kind: &'static str,
	level: &'static str,
	message: &'static str,
	count: usize,
	location: Box<dyn Fn(usize) -> Value + 'a>,
}

impl<'a> Group<'a> {
	fn new(
		kind: &'static str,
		level: &'static str,
		message: &'static str,
		count: usize,
		location: impl Fn(usize) -> Value + 'a,
	) -> Self {
		Self { kind, level, message, count, location: Box::new(location) }
	}

	fn row(&self, offset: usize, id: usize) -> Value {
		let mut row = json!({
			"issue_id":id.to_string(),"kind":self.kind,"severity":self.level,
			"tid":null,"step":null,"call_id":null,"raw_index":null,"byte_offset":null,
			"expected":null,"actual":null,"message":self.message,
			"confidence":if self.kind == "unfinished_call" {"unknown"} else {"derived"}
		});
		row.as_object_mut().unwrap().extend((self.location)(offset).as_object().unwrap().clone());
		row
	}
}

fn status(checks: &mut Value, kind: &str, result: &str, count: Option<usize>) {
	checks[kind] = json!({"status":result,"count":count.map(|v|v.to_string()),"first":null,"byte_offset":null});
}

fn report(q: &Query, mut data: Value, groups: Vec<Group<'_>>) -> Result<Page> {
	let mut verdict = if data["coverage"]["file"] == "complete" { "pass" } else { "unknown" };
	let mut entries = Vec::new();
	let mut total = 0;
	let mut id = 0;
	for kind in spec::ISSUES.split_ascii_whitespace() {
		let mut count = 0;
		for group in groups.iter().filter(|g| g.kind == kind && g.count > 0) {
			if count == 0 {
				let first = group.row(0, id);
				let mut loc = Value::Null;
				if first["tid"].is_number() && !first["step"].is_null() {
					loc = json!({"tid":first["tid"],"step":first["step"]});
				}
				let state = match group.level {
					"error" => {
						verdict = "fail";
						"fail"
					}
					"warning" => {
						if verdict != "fail" {
							verdict = "warning";
						}
						"warning"
					}
					_ => "pass",
				};
				let check = &mut data["checks"][kind];
				check["first"] = loc;
				check["byte_offset"] = first["byte_offset"].clone();
				check["status"] = json!(state);
				if data["first_problem"].is_null() {
					data["first_problem"] = first;
				}
			}
			if q.s("kind").is_none_or(|selected| selected == kind) {
				entries.push((total, id, group));
				total += group.count;
			}
			count += group.count;
			id += group.count;
		}
		if count > 0 {
			data["checks"][kind]["count"] = json!(count.to_string());
		}
	}
	data["verdict"] = json!(verdict);
	let mut page = Page::new(data);
	if q.view("summary") == "issues" {
		page.list(q, total, |i| {
			let (base, id, group) = entries[entries.partition_point(|entry| entry.0 <= i) - 1];
			Ok(group.row(i - base, id + i - base))
		})?;
	}
	Ok(page)
}

fn damaged(q: &Query, mut data: Value, kind: &'static str, err: Error) -> Result<Page> {
	if !matches!(err.code, "CORRUPT_INPUT" | "UNSUPPORTED_FORMAT") {
		return Err(err);
	}
	let e = json!(err);
	let byte_offset = e["details"]["byte_offset"].clone();
	data["coverage"]["file"] = json!("partial");
	data["coverage"][if kind == "archive_page" { "steps" } else { "records" }] = json!("partial");
	report(
		q,
		data,
		vec![Group::new(kind, "error", "Unable to validate the entire input", 1, move |_| {
			json!({
				"byte_offset":byte_offset, "raw_index":e["details"]["raw_index"], "actual":e["message"]
			})
		})],
	)
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let level = q.s("level").unwrap_or("quick");
	let full = level == "full";
	let mut data = json!({
		"level":level,"capture_integrity":"unknown","checks":{},"counts":{},
		"first_problem":null,"coverage":{"file":"complete","records":"not_scanned","steps":"not_scanned",
			"calls":"not_scanned","clock":"not_scanned"}
	});
	for kind in spec::ISSUES.split_ascii_whitespace() {
		status(&mut data["checks"], kind, "not_scanned", None);
	}
	let reader = match ctx.reader() {
		Ok(v) => v,
		Err(e) => {
			let kind = if json!(e)["message"].as_str().is_some_and(|m| m.contains("footer") || m.contains("TLV")) {
				"trailer"
			} else {
				"header"
			};
			return damaged(q, data, kind, e);
		}
	};
	let is_ktr = ctx.is_ktr();
	let session = reader.session_info();
	let mut groups = Vec::new();
	data["capture_integrity"] = json!(session.capture.integrity);
	data["capture"] = catalog::capture(session);
	let checks = &mut data["checks"];
	status(checks, "header", "pass", Some(0));
	if is_ktr {
		let file = ctx.ktr()?;
		status(checks, "archive_page", "unavailable", None);
		if file.footer.is_some() {
			status(checks, "trailer", "pass", Some(0));
			status(checks, "symbol_parse", "pass", Some(0));
			let offsets = &file.trailer.invalid_symbols;
			groups.push(Group::new(
				"symbol_parse",
				"warning",
				"Unreadable symbol table",
				offsets.len(),
				|i| json!({"byte_offset":offsets[i].to_string()}),
			));
		} else {
			status(checks, "trailer", "unavailable", None);
			status(checks, "symbol_parse", "unavailable", None);
		}
	} else {
		for kind in ["trailer", "record_layout", "symbol_parse", "unattached_snapshot"] {
			status(checks, kind, "unavailable", None);
		}
	}
	if session.capture.subset.is_some() {
		status(checks, "subset", "pass", Some(0));
		if session.capture.subset.as_ref().is_some_and(|s| s.limited) {
			groups.push(Group::new(
				"subset",
				"warning",
				"Input is a limited subset",
				1,
				|_| json!({"actual":"limited"}),
			));
		}
	} else {
		status(checks, "subset", "unavailable", None);
	}
	if session.capture.integrity == Integrity::Partial {
		groups.push(Group::new(
			"accounting",
			"warning",
			"Capture reports incomplete data",
			1,
			|_| json!({"actual":"partial"}),
		));
	} else if session.capture.accounting.is_some() {
		status(checks, "accounting", "pass", Some(0));
	} else {
		status(checks, "accounting", "unavailable", None);
	}
	if !is_ktr {
		data["coverage"]["records"] = json!("unavailable");
	}
	if full
		&& is_ktr
		&& let Err(err) = physical::counts(ctx, q) {
		return damaged(q, data, "record_layout", err);
	}
	if full || q.n("tid").is_some() {
		if let Err(err) = ctx.index() {
			return damaged(q, data, if is_ktr { "record_layout" } else { "archive_page" }, err);
		}
		if let Some(tid) = q.n("tid") {
			reader.segments(tid)?;
		}
	}
	data["counts"] = match catalog::counts(ctx, q, full) {
		Ok(counts) => counts,
		Err(err) => return damaged(q, data, "archive_page", err),
	};
	if full {
		let summary = match catalog::inventory(ctx, q) {
			Ok(v) => v,
			Err(err) => return damaged(q, data, if is_ktr { "step_count_mismatch" } else { "archive_page" }, err),
		};
		if is_ktr {
			data["coverage"]["records"] = json!("complete");
			status(&mut data["checks"], "record_layout", "pass", Some(0));
			status(&mut data["checks"], "unattached_snapshot", "pass", Some(0));
			let unlinked = physical::unattached(ctx, q)?;
			groups.push(Group::new(
				"unattached_snapshot",
				"warning",
				"Snapshot not associated with a step",
				unlinked.len(),
				|i| json!({"raw_index":unlinked[i].to_string()}),
			));
			let counts = &data["counts"];
			let count = |key: &str| counts[key].as_str().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
			let expected = (count("non_snapshot_records") - count("vector_records")).to_string();
			if counts["indexed_steps"] != expected {
				let result = json!({"expected":expected,"actual":counts["indexed_steps"]});
				groups.push(Group::new(
					"step_count_mismatch",
					"error",
					"Indexed row count differs from step record count",
					1,
					move |_| result.clone(),
				));
			}
		} else {
			status(&mut data["checks"], "archive_page", "pass", Some(0));
		}
		for unit in ["steps", "calls", "clock"] {
			data["coverage"][unit] = json!("complete");
		}
		for kind in [
			"step_count_mismatch",
			"segment_boundary",
			"discontinuity",
			"unfinished_call",
			"missing_tick",
			"reversed_tick",
		] {
			status(&mut data["checks"], kind, "pass", Some(0));
		}
		for (&tid, info) in summary {
			if q.n("tid").is_some_and(|n| n != tid) {
				continue;
			}
			let clock = reader.clock(tid)?;
			let segments = reader.segments(tid)?;
			let loc = move |step: u64| json!({"tid":tid,"step":step.to_string()});
			groups.push(Group::new(
				"segment_boundary",
				"info",
				"Start of recorded segment",
				segments.len(),
				move |i| loc(segments[i]),
			));
			groups.push(Group::new(
				"discontinuity",
				"warning",
				"Discontinuous execution evidence",
				clock.gaps.len(),
				move |i| loc(clock.gaps[i]),
			));
			groups.push(Group::new("missing_tick", "warning", "Missing timestamp", clock.missing as usize, move |i| {
				loc(clock.missing_step(i as u64).unwrap())
			}));
			groups.push(Group::new(
				"reversed_tick",
				"warning",
				"Timestamp regression",
				clock.reversed.len(),
				move |i| loc(clock.reversed[i]),
			));
			groups.push(Group::new(
				"unfinished_call",
				"warning",
				"Return not confirmed",
				info.unfinished.len(),
				move |i| {
					let (step, call) = info.unfinished[i];
					json!({"tid":tid,"step":step.to_string(),"call_id":call})
				},
			));
		}
	}
	report(q, data, groups)
}
