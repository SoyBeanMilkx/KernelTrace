mod common;

use common::{api, fixture};
use cortex_core::format::{KTRACE_REC_FULL_REGS, KTRACE_REC_MEM_SNAP};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn sample(path: &Path, data: &[(u32, u64, u64, &[u8])]) {
	fixture(path, &[]);
	let mut bytes = std::fs::read(path).unwrap();
	for (index, &(op, x0, address, text)) in data.iter().enumerate() {
		let step = index as u64;
		let flags = if step == 0 { KTRACE_REC_FULL_REGS } else { 0 };
		let meta = |f: u16| (1u64 << 32) | (u64::from(f) << 16);
		let pc = 0x1000 + step * if op == 0x94000004 { 16 } else { 4 };
		let words = [step, pc, 1, 7 | (u64::from(op) << 32), meta(flags) | 1, x0];
		bytes.extend(words.into_iter().flat_map(u64::to_le_bytes));
		if !text.is_empty() {
			let words = [step, address, 1, 7 | ((text.len() as u64) << 32), meta(KTRACE_REC_MEM_SNAP)];
			bytes.extend(words.into_iter().flat_map(u64::to_le_bytes));
			bytes.extend_from_slice(text);
			bytes.resize(bytes.len() + 8 - text.len(), 0);
		}
	}
	std::fs::write(path, bytes).unwrap();
}

fn pages(cmd: &str, path: &Path, args: &[&str]) -> Vec<Value> {
	let output = Command::new(env!("CARGO_BIN_EXE_cortex"))
		.args(["--api", "1", cmd]).arg(path).args(args).args(["--format", "jsonl"]).output().unwrap();
	assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
	let pages: Vec<Value> = output.stdout.split_inclusive(|b| *b == b'\n').map(|line| {
		if let Some(i) = args.iter().position(|&s| s == "--max-bytes") {
			assert!(line.len() <= args[i + 1].parse::<usize>().unwrap());
		}
		serde_json::from_slice(line).unwrap()
	}).collect();
	assert_eq!(pages.last().unwrap()["page"]["complete"], true);
	pages
}

fn column(page: &Value, name: &str) -> Value {
	assert_eq!(page["ok"], true, "{page}");
	Value::Array(page["items"].as_array().unwrap().iter().map(|v| v[name].clone()).collect())
}

#[test]
fn numeric_search_preserves_sources_filters_and_page_order() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("numbers.ktr");
	sample(&path, &[
		(0x9100a800, 0, 0, &[]), (0xd503201f, 42, 0, &[]),
		(0xd2800540, 88, 0, &[]), (0xd503201f, 42, 0, &[]),
	]);
	let atr = path.with_extension("atr");
	assert_eq!(api("index", &path, &["--out", atr.to_str().unwrap()])["ok"], true);
	for file in [&path, &atr] {
		let search = |opts: &[&str]| api("search", file, opts);
		let all = search(&["--equals", "42"]);
		assert_eq!(column(&all, "step"), json!(["0","1","2","3"]));
		assert_eq!(all["items"][0]["numeric_matches"], json!([
			{"register":"X0","source":"change"},{"operand_index":2,"source":"immediate"}
		]));
		assert_eq!(all["items"], search(&["--equals", "0x2a"])["items"]);
		let filtered = |s: &str| column(&search(&["--equals", "42", "--numeric-source", s]), "step");
		assert_eq!(filtered("immediate"), json!(["0","2"]));
		assert_eq!(filtered("register"), json!(["1","3"]));
		assert_eq!(filtered("change"), json!(["0","2"]));
		assert_eq!(filtered("memory"), json!([]));
		let single = search(&["--reg", "X0", "--equals", "0x2a"]);
		assert_eq!(column(&single, "step"), json!(["1","3"]));
		assert!(single["items"][0].get("numeric_matches").is_none());
		assert_eq!(search(&["--equals", "42", "--reg", "X0", "--numeric-source", "any"])["ok"], false);
		assert_eq!(search(&["--view", "accesses", "--equals", "42"])["ok"], false);
		assert_eq!(search(&["--equals", "0x2"])["items"], json!([]));
		let args = ["--equals", "42", "--numeric-source", "immediate", "--direction", "desc", "--scan-steps", "1"];
		let results = pages("search", file, &args);
		assert_eq!(results.len(), 4);
		assert_eq!(results[0]["items"], json!([]));
		assert_eq!(column(&results[1], "step"), json!(["2"]));
		assert_eq!(column(&results[3], "step"), json!(["0"]));
	}
}

#[test]
fn numeric_search_is_global_and_exact_for_scalar_memory() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("multi.ktr");
	fixture(&path, &[7, 9]);
	let number = format!("0x{:x}", u64::from_le_bytes(*b"child A!"));
	let hits = api("search", &path, &["--equals", &number]);
	assert_eq!(column(&hits, "tid"), json!([7,9]));
	assert_eq!(column(&hits, "step"), json!(["1","1"]));
	assert_eq!(hits["items"][0]["numeric_matches"], json!([{"source":"memory","access_index":0,"kind":"snapshot"}]));
	let miss = api("search", &path, &["--numeric-source", "memory", "--equals", "0x63"]);
	assert_eq!(column(&miss, "step"), json!([]));
}

#[test]
fn buffers_preserve_gaps_and_survive_byte_budget_pagination() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("buffer.ktr");
	let data: Vec<_> = (0..64).map(|i| (0x94000004, 0, 0x8000 + i, &b"*"[..])).collect();
	sample(&path, &data);
	let query = ["--step", "63", "--address", "0x8000", "--length", "66"];
	let read = |opts: &[&str]| api("memory", &path, &[&query[..], opts].concat());
	let full = read(&["--encoding", "hex"]);
	assert_eq!(full["items"].as_array().unwrap().len(), 65);
	assert_eq!(full["items"][1]["source"]["step"], "1");
	let compact = read(&["--output", "compact", "--max-bytes", "1500"]);
	assert_eq!(compact["page"]["returned"], 1, "{compact}");
	assert_eq!(compact["items"][0]["bytes_hex"], "2a".repeat(64) + "????");
	assert_eq!(compact["items"][0]["validity_map"], "K".repeat(64) + "??");
	assert_eq!(compact["items"][0]["known"], false);
	assert!(compact.get("source").is_none());
	let ascii = read(&["--layout", "contiguous", "--fields", "bytes_ascii"]);
	assert_eq!(ascii["items"][0]["bytes_ascii"], "*".repeat(64) + "??");
	assert_eq!(ascii["items"][0]["validity_map"], compact["items"][0]["validity_map"]);
	assert_eq!(read(&["--layout", "contiguous", "--fields", "source"])["ok"], false);
	assert_eq!(read(&["--output", "compact", "--fields", "source"])["data"]["unit"], "span");
	for (mode, budget) in [("compact", "1024"), ("full", "1500")] {
		let results = pages("memory", &path, &[
			"--step", "63", "--address", "0x8000", "--length", "640", "--layout", "contiguous",
			"--output", mode, "--max-bytes", budget,
		]);
		assert!(results.len() > 1);
		let text: String = results.iter().flat_map(|v| v["items"].as_array().unwrap())
			.map(|v| v["bytes_hex"].as_str().unwrap()).collect();
		assert_eq!(text, "2a".repeat(64) + &"??".repeat(576));
	}
}

#[test]
fn history_groups_expand_original_ids_and_obey_intersected_step_ranges() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("strings.ktr");
	let data: Vec<_> = [&b"demo\xc3"[..], b"demo1\xc3", b"demo12", b"sample"]
		.into_iter().map(|s| (0x94000004, 0, 0x8000, s)).collect();
	sample(&path, &data);
	let strings = |opts: &[&str]| api("strings", &path, opts);
	let grouped = strings(&["--group-by", "history"]);
	assert_eq!(column(&grouped, "text"), json!(["demo12","sample"]));
	assert_eq!(column(&grouped, "versions"), json!(["3","1"]));
	assert_eq!(column(&grouped, "group_id"), json!(["0","3"]));
	let rows = pages("strings", &path, &["--group-by", "history", "--expand", "0", "--page-size", "1"]);
	assert_eq!(rows.len(), 4);
	for (i, page) in rows.iter().enumerate() {
		assert_eq!(page["items"][0]["string_id"], i.to_string());
		assert_eq!(page["items"][0]["group_id"], if i < 3 { "0" } else { "3" });
	}
	assert_eq!(strings(&["--group-by", "history", "--expand", "1"])["ok"], false);
	for view in ["dynamic", "summary"] {
		let items = strings(&["--view", view, "--call", "0", "--inv", "1", "--start", "1", "--end", "3"]);
		assert_eq!(column(&items, "text"), json!(["demo1","demo12"]));
	}
	assert_eq!(strings(&["--start", "2", "--end", "2"])["items"], json!([]));
	assert_eq!(strings(&["--end", "5"])["error"]["details"]["step_count"], "4");
}

#[test]
fn descendants_and_direct_children_filter_before_ranking_and_paging() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("calls.ktr");
	fixture(&path, &[7]);
	let ids = |opts: &[&str]| column(&api("calls", &path, opts), "call_id");
	assert_eq!(ids(&["--start", "1", "--end", "3"]), json!([0,1,2]));
	assert_eq!(ids(&["--start", "1", "--end", "3", "--range-mode", "contained"]), json!([2]));
	assert_eq!(ids(&["--start", "1", "--end", "2", "--range-mode", "start"]), json!([2]));
	assert_eq!(ids(&["--descendant-of", "1"]), json!([2]));
	assert_eq!(ids(&["--descendant-of", "0", "--min-depth", "2"]), json!([2]));
	assert_eq!(ids(&["--view", "children", "--call", "0", "--sort-by", "total_steps"]), json!([1,3]));
	assert_eq!(ids(&["--view", "children", "--call", "0", "--min-steps", "1"]), json!([1]));
	assert_eq!(ids(&["--view", "subtree", "--call", "1", "--min-depth", "2", "--sort-by", "self_steps"]), json!([2]));
	assert_eq!(ids(&["--view", "subtree", "--call", "1", "--direction", "desc"]), json!([2,1]));
	for (view, ids) in [("children", vec![1,3]), ("subtree", vec![0,1,2,3])] {
		let results = pages("calls", &path, &["--view", view, "--call", "0", "--page-size", "1"]);
		let selected: Vec<_> = results.iter().map(|p| p["items"][0]["call_id"].as_u64().unwrap()).collect();
		assert_eq!(selected, ids);
	}
	let summary = pages("calls", &path, &["--descendant-of", "0", "--output", "summary", "--page-size", "2"]);
	assert_eq!(summary[0]["items"], json!([]));
	assert_eq!(summary[0]["summary"], json!({"count":2,"first":{"tid":7,"call_id":1},"last":{"tid":7,"call_id":2}}));
	assert_eq!(summary[1]["summary"]["first"]["call_id"], 3);
	assert_eq!(summary[1]["summary"]["count"], 1);
	fixture(&path, &[7,9]);
	assert_eq!(api("calls", &path, &["--descendant-of", "0"])["ok"], false);
	assert_eq!(api("strings", &path, &["--start", "1"])["ok"], false);
}

#[test]
fn command_errors_point_to_valid_options_and_bounds() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("errors.ktr");
	fixture(&path, &[7]);
	let problem = |cmd: &str, args: &[&str]| api(cmd, &path, args)["error"].clone();
	assert_eq!(problem("calls", &["--min-depht", "1"])["details"]["suggestion"], "min_depth");
	assert_eq!(problem("calls", &["--range-mode", "wrong"])["details"]["allowed"], json!(["overlap","start","contained"]));
	assert_eq!(problem("calls", &["--min-depth", "2", "--max-depth", "1"])["code"], "INVALID_ARGUMENT");
	assert_eq!(problem("strings", &["--page-size", "0"])["details"]["minimum"], 1);
	assert_eq!(problem("search", &["--equals", "0x10000000000000000"])["details"]["field"], "equals");
	assert_eq!(problem("memory", &["--step", "5", "--address", "0x8000", "--length", "2"])["details"]["step_count"], "5");
}

#[test]
fn batch_logs_every_response_without_overwriting_existing_files() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("batch.ktr");
	let log = dir.path().join("results.jsonl");
	fixture(&path, &[7]);
	let mut command = Command::new(env!("CARGO_BIN_EXE_cortex"));
	command.args(["--api", "1", "batch"]).arg(&path).args(["--output", "compact", "--result-file"]).arg(&log);
	let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
	let mut input = child.stdin.take().unwrap();
	for request in [
		json!({"id":"a","command":"calls","args":{"output":"full"}}),
		json!({"id":"b","command":"calls","args":{"fields":["nmae"]}}),
		json!({"id":"c","command":"strings","args":{"text":"child"}}),
	] {
		writeln!(input, "{request}").unwrap();
	}
	drop(input);
	let output = child.wait_with_output().unwrap();
	assert_eq!(output.status.code(), Some(7));
	let bytes = std::fs::read(&log).unwrap();
	let mut pos = 0;
	let mut rows = Vec::new();
	for line in output.stdout.split(|&b| b == b'\n').filter(|b| !b.is_empty()) {
		let receipt: Value = serde_json::from_slice(line).unwrap();
		assert!(line.len() < 200);
		assert_eq!(receipt["offset"], pos.to_string());
		let end = pos + receipt["bytes"].as_str().unwrap().parse::<usize>().unwrap();
		assert_eq!(bytes[end - 1], b'\n');
		let row: Value = serde_json::from_slice(&bytes[pos..end]).unwrap();
		assert_eq!(receipt["id"], row["id"]);
		assert_eq!(receipt["ok"], row["ok"]);
		assert_eq!(receipt["error_code"], row["error"]["code"]);
		rows.push(row);
		pos = end;
	}
	assert_eq!(pos, bytes.len());
	assert_eq!(rows.len(), 3);
	assert!(rows[0]["source"].is_object());
	assert_eq!(rows[1]["error"]["details"]["suggestion"], "name");
	assert_eq!(rows[2]["output"], "compact");
	assert_eq!(command.output().unwrap().status.code(), Some(5));
	assert_eq!(std::fs::read(log).unwrap(), bytes);
}
