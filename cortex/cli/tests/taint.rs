mod common;

use common::{api, fixture};
use cortex_core::format::KTRACE_REC_FULL_REGS;
use serde_json::{Value, json};
use std::path::Path;

const FORWARD: &[&str] = &["--view", "forward", "--reg", "X0", "--step", "0", "--at", "before"];
const GROUP: &[&str] = &["--group-by", "call"];
const ADD: u32 = 0x91000400;
const RESET: u32 = 0xd2800000;

fn instructions(path: &Path, rows: impl IntoIterator<Item = (u64, u32)>) {
	fixture(path, &[]);
	let mut data = std::fs::read(path).unwrap();
	for (i, (pc, op)) in rows.into_iter().enumerate() {
		let flags = if i == 0 { KTRACE_REC_FULL_REGS } else { 0 };
		let meta = (1u64 << 32) | (u64::from(flags) << 16);
		let words = [i as u64, pc, 0, 7 | (u64::from(op) << 32), meta];
		data.extend(words.into_iter().flat_map(u64::to_le_bytes));
	}
	std::fs::write(path, data).unwrap();
}

fn pages(path: &Path, options: &[&str]) -> (Vec<Value>, Value) {
	let mut rows = Vec::new();
	let mut cursor = String::new();
	let mut n = 0;
	loop {
		let mut args = FORWARD.to_vec();
		args.extend_from_slice(options);
		if !cursor.is_empty() {
			args.extend(["--cursor", &cursor]);
		}
		let page = api("taint", path, &args);
		assert_eq!(page["ok"], true, "{page}");
		for item in page["items"].as_array().unwrap() {
			n += item["node_count"].as_str().map_or(1, |s| s.parse::<usize>().unwrap());
			rows.push(item.clone());
		}
		let data = &page["data"];
		assert_eq!(data["summary"]["nodes"], n.to_string());
		if page["page"]["complete"] == true {
			return (rows, data.clone());
		}
		assert_eq!(data["summary"]["status"], "partial");
		assert_eq!(data["stop"], Value::Null);
		cursor = page["page"]["next_cursor"].as_str().unwrap().into();
		assert!(rows.len() < 300);
	}
}

#[test]
fn grouping_preserves_call_transitions_and_original_nodes() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("branches.ktr");
	instructions(&path, [
		(0x1000, ADD), (0x1004, 0x94000003), (0x1010, ADD), (0x1014, ADD),
		(0x1018, 0xd65f03c0), (0x1008, ADD), (0x100c, RESET),
	]);
	let (raw, data) = pages(&path, &[]);
	let (groups, grouped) = pages(&path, &[GROUP, &["--page-size", "1"]].concat());
	assert_eq!(grouped["summary"], data["summary"]);
	assert_eq!(data["summary"], json!({
		"nodes":"4", "edges":"4", "groups":"3", "min_step":"0", "max_step":"5", "status":"complete"
	}));
	assert_eq!(data["stop"]["step"], "6");
	assert_eq!(groups.len(), 3);
	assert_eq!(groups[0]["call_id"], groups[2]["call_id"]);
	assert_eq!(groups[1]["node_count"], "2");
	assert_eq!(groups[1]["edge_count"], "2");
	for group in &groups {
		let key = group["group_step"].as_str().unwrap();
		let (expanded, _) = pages(&path, &[GROUP, &["--expand", key, "--page-size", "1"]].concat());
		let actual = expanded.iter().filter(|r| r["kind"] == "node").collect::<Vec<_>>();
		let expected = raw.iter().filter(|r| r["group_step"] == key).collect::<Vec<_>>();
		assert_eq!(actual, expected);
	}
	let bad = api("taint", &path, &[FORWARD, &["--expand", "0"]].concat());
	assert_eq!(bad["ok"], false);
}

#[test]
fn counts_survive_batch_boundaries_byte_trimming_and_export() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("long.ktr");
	instructions(&path, (0..=200).map(|i| (0x1000 + i * 4, if i == 200 { RESET } else { ADD })));
	let (raw, data) = pages(&path, &["--max-bytes", "4096"]);
	assert_eq!(raw.len(), 200);
	for (i, node) in raw.iter().enumerate() {
		assert_eq!(node["step"], i.to_string());
		assert_eq!(node["group_step"], "0");
	}
	let (groups, grouped) = pages(&path, GROUP);
	assert_eq!(groups.len(), 1);
	assert_eq!(groups[0]["node_count"], "200");
	assert_eq!(grouped["summary"], data["summary"]);
	let out = dir.path().join("slice.json");
	let slice = api("taint", &path, &["--view", "slice", "--direction", "forward", "--step", "0",
		"--reg", "X0", "--at", "before", "--out", out.to_str().unwrap()]);
	assert_eq!(slice["data"]["summary"], data["summary"]);
	let saved: Value = serde_json::from_slice(&std::fs::read(out).unwrap()).unwrap();
	assert_eq!(saved["nodes"].as_array().unwrap().len(), 200);
	assert_eq!(saved["summary"]["dependencies"]["edges"], 200);
	assert_eq!(saved["summary"]["stop"]["complete"], true);
}

#[test]
fn a_new_group_at_a_batch_boundary_does_not_duplicate_scan_counts() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("transition.ktr");
	let first = (0..96).map(|i| (0x1000 + 4 * i, ADD));
	instructions(&path, first.chain([(0x1180, 0x94000004), (0x1190, ADD), (0x1194, RESET)]));
	let args = [FORWARD, GROUP, &["--page-size", "1"]].concat();
	let a = api("taint", &path, &args);
	assert_eq!(a["data"]["summary"]["nodes"], "96");
	assert_eq!(a["page"]["scanned"], "96");
	let cursor = a["page"]["next_cursor"].as_str().unwrap();
	let b = api("taint", &path, &[args.as_slice(), &["--cursor", cursor]].concat());
	assert_eq!(b["page"]["scanned"], "3");
	assert_eq!(b["data"]["summary"]["nodes"], "97");
	assert_eq!(b["data"]["summary"]["groups"], "2");
	assert_eq!(b["data"]["summary"]["status"], "complete");
}

#[test]
fn stop_position_is_distinct_from_dependency_range() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("marker.ktr");
	fixture(&path, &[7]);
	let result = api("taint", &path, &["--view", "forward", "--step", "2", "--reg", "X0"]);
	let data = &result["data"];
	assert_eq!(data["stop"]["step"], "2");
	assert_eq!(data["stop"]["reason"], "Origin is a recording end marker");
	assert!(data["stop"]["missing_evidence"].is_string());
	assert_eq!(data["summary"]["status"], "interrupted");
	assert!(data["summary"]["min_step"].is_null());
}

#[test]
fn boundary_is_interrupted_even_on_an_empty_final_page() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("reverse.ktr");
	instructions(&path, [(0x1000, ADD), (0x1004, ADD)]);
	for (step, moment, count) in [("1", "after", "2"), ("0", "before", "0")] {
		let result = api("taint", &path, &["--view", "backward", "--step", step, "--reg", "X0",
			"--at", moment, "--group-by", "call"]);
		let data = &result["data"];
		assert_eq!(result["page"]["complete"], true);
		assert_eq!(data["summary"]["status"], "interrupted");
		assert_eq!(data["summary"]["nodes"], count);
		assert_eq!(data["stop"]["code"], "boundary");
		assert_eq!(data["stop"]["complete"], false);
		assert!(data["stop"]["step"].is_null());
		assert!(data["stop"]["missing_evidence"].is_string());
		if count == "0" {
			assert!(data["summary"]["min_step"].is_null() && data["summary"]["max_step"].is_null());
		} else {
			assert_eq!(data["summary"]["min_step"], "0");
			assert_eq!(data["summary"]["max_step"], "1");
			assert_eq!(result["items"][0]["group_step"], "1");
		}
	}
}
