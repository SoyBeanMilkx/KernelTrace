mod common;

use common::{api, fixture};
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn session_reuses_one_index_until_close_and_reports_metrics_separately() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("test.ktr");
	let atr = path.with_extension("atr");
	let second = dir.path().join("other.ktr");
	fixture(&path, &[7, 9]);
	fixture(&second, &[12]);
	assert_eq!(api("index", &path, &["--out", atr.to_str().unwrap()])["ok"], true);
	let mut child = Command::new(env!("CARGO_BIN_EXE_cortex"))
		.args(["--api", "1", "batch"]).arg(&path).args(["--prefer-atr", "--metrics", "--progress"])
		.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
	let mut input = child.stdin.take().unwrap();
	for (id, (command, args)) in [
		("session", json!({})),
		("session", json!({"view":"prepare"})),
		("calls", json!({"min_steps":"3","sort_by":"total_steps"})),
		("session", json!({"view":"close"})),
		("session", json!({"view":"prepare","input":second})),
		("info", json!({"view":"threads"})),
	].into_iter().enumerate() {
		writeln!(input, "{}", json!({"id":id.to_string(),"command":command,"args":args})).unwrap();
	}
	drop(input);
	let out = child.wait_with_output().unwrap();
	let lines = |bytes: &[u8]| String::from_utf8_lossy(bytes).lines()
		.map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
	let pages = lines(&out.stdout);
	assert!(out.status.success() && pages.len() == 6, "{pages:?}");
	assert_eq!(pages[0]["data"]["state"], "open");
	assert_eq!(pages[1]["data"]["archive_cache"], "hit");
	assert_eq!(pages[1]["data"]["backend"], "atr");
	let raw = api("calls", &path, &["--min-steps", "3", "--sort-by", "total_steps"]);
	assert_eq!(pages[2]["items"], raw["items"]);
	assert_eq!(pages[3]["data"]["state"], "closed");
	assert_eq!(pages[4]["data"]["archive_cache"], "missing");
	assert_eq!(pages[4]["data"]["backend"], "ktr");
	assert_eq!(pages[5]["items"][0]["tid"], 12);
	let events = lines(&out.stderr);
	let metrics: Vec<_> = events.iter().filter(|e| e["event"] == "metrics").collect();
	assert_eq!(metrics.len(), pages.len());
	assert_eq!(metrics[2]["index_ready_at_start"], true);
	assert_eq!(metrics[2]["index_us"], 0);
	assert_eq!(metrics[4]["index_ready_at_start"], false);
	assert!(metrics[4]["ktr_build"]["read_us"].is_number());
	assert!(metrics[5]["ktr_build"].is_null());
	for phase in ["restore", "parse"] {
		for state in ["started", "ready"] {
			assert!(events.iter().any(|e| e["phase"] == phase && e["state"] == state));
		}
	}
}

#[test]
fn archive_reuse_requires_a_matching_source() {
	let dir = tempfile::tempdir().unwrap();
	let source = dir.path().join("one.ktr");
	let path = dir.path().join("two.ktr");
	let atr = path.with_extension("atr");
	fixture(&source, &[7]);
	fixture(&path, &[9]);
	assert_eq!(api("index", &source, &["--out", atr.to_str().unwrap()])["ok"], true);
	let prepare = || api("session", &path, &["--view", "prepare", "--prefer-atr"]);
	assert_eq!(prepare()["data"]["archive_cache"], "unverified");
	assert_eq!(api("info", &path, &["--view", "threads", "--prefer-atr"])["items"][0]["tid"], 9);
	assert_eq!(api("info", &atr, &["--view", "threads"])["items"][0]["tid"], 7);
	std::fs::write(&atr, b"invalid").unwrap();
	assert_eq!(prepare()["data"]["archive_cache"], "invalid");
	assert_eq!(std::fs::read(&atr).unwrap(), b"invalid");
	assert_eq!(api("session", &path, &["--view", "close"])["error"]["code"], "INVALID_ARGUMENT");
}

#[test]
fn workloads_filter_before_paging_with_stable_ties() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("calls.ktr");
	fixture(&path, &[7, 9]);
	let args = ["--sort-by", "total_steps", "--min-steps", "2", "--page-size", "1"];
	let mut page = api("calls", &path, &args);
	for (tid, id, steps) in [(7, 0, "5"), (9, 0, "5"), (7, 1, "3"), (9, 1, "3")] {
		let row = &page["items"][0];
		assert_eq!(row["tid"], tid, "{page}");
		assert_eq!(row["call_id"], id);
		assert_eq!(row["total_steps"], steps);
		if let Some(cursor) = page["page"]["next_cursor"].as_str() {
			page = api("calls", &path, &[&args[..], &["--cursor", cursor]].concat());
		}
	}
	assert_eq!(page["page"]["has_more"], false);
	let asc = api("calls", &path, &["--tid", "7", "--sort-by", "total_steps", "--direction", "asc", "--min-self-steps", "2"]);
	assert_eq!(asc["items"][0]["total_steps"], "3");
	assert_eq!(asc["items"].as_array().unwrap().len(), 2);
	let stats = api("stats", &path, &["--group", "function", "--min-steps", "5", "--sort-by", "total_steps"]);
	assert_eq!(stats["items"][0]["inclusive_steps"], "10");
	assert_eq!(stats["items"].as_array().unwrap().len(), 2);
	let rows = api("stats", &path, &["--group", "instances", "--target", "0x1010", "--min-self-steps", "3"]);
	assert_eq!(rows["items"], json!([]));
	assert_eq!(rows["data"]["selected_steps"], "10");
}

#[test]
fn metrics_follow_jsonl_pages_without_changing_results() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("pages.ktr");
	fixture(&path, &[7, 9]);
	let pages = |flags: &[&str]| Command::new(env!("CARGO_BIN_EXE_cortex"))
		.args(["--api", "1", "strings"]).arg(&path)
		.args(["--view", "summary", "--format", "jsonl", "--page-size", "2"])
		.args(flags).output().unwrap();
	let plain = pages(&[]);
	let measured = pages(&["--metrics"]);
	assert!(plain.status.success() && measured.status.success());
	assert!(plain.stderr.is_empty());
	assert_eq!(plain.stdout, measured.stdout);
	let events = String::from_utf8(measured.stderr).unwrap();
	assert_eq!(events.lines().count(), 3);
	for (i, line) in events.lines().enumerate() {
		let event: Value = serde_json::from_str(line).unwrap();
		assert_eq!(event["event"], "metrics");
		assert_eq!(event["continued"], i > 0);
		assert_eq!(event["index_ready_at_start"], i > 0);
	}
}

#[test]
fn help_and_schema_advertise_the_same_query_options() {
	let query = |args: &[&str]| {
		let out = Command::new(env!("CARGO_BIN_EXE_cortex")).args(["--api", "1"]).args(args).output().unwrap();
		assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
		serde_json::from_slice::<Value>(&out.stdout).unwrap()["data"].take()
	};
	for (cmd, view, key) in [
		("session", "prepare", "prefer_atr"), ("strings", "summary", "exact"),
		("calls", "list", "min_steps"), ("stats", "instances", "sort_by"), ("memory", "trace", "progress"),
	] {
		let help = query(&[cmd, "--help"]);
		let args = query(&["schema", "--command", cmd, "--part", "args"]);
		let option = &args["args"]["x-cli"]["views"][view]["options"][key];
		let flag = option["flag"].as_str().unwrap();
		assert!(help["options"].get(flag).is_some(), "{cmd} {key}");
	}
	let examples = query(&["schema", "--command", "strings", "--part", "examples"]);
	assert_eq!(examples["examples"][0]["input"]["view"], "summary");
	assert!(examples.get("args").is_none());
}

#[test]
fn observation_status_and_analysis_termination_are_explicit() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("memory.ktr");
	fixture(&path, &[7]);
	let memory = api("memory", &path, &["--step", "0", "--address", "0x8000", "--length", "9"]);
	let spans = &memory["items"];
	assert_eq!(spans[0]["evidence"], "access");
	assert_eq!(spans[0]["validity"], "known");
	assert_eq!(spans[0]["kind"], "snapshot");
	assert_eq!(spans[0]["source"]["step"], "0");
	assert_eq!(spans[1]["evidence"], "none");
	assert_eq!(spans[1]["validity"], "unknown");
	assert!(spans[1]["source"].is_null());
	for command in ["references", "taint"] {
		let page = api(command, &path, &["--step", "0", "--reg", "X0", "--at", "before"]);
		assert_eq!(page["page"]["has_more"], false, "{page}");
		assert_eq!(page["data"]["stop"]["code"], "boundary", "{page}");
		assert_eq!(page["data"]["stop"]["complete"], false);
	}
}
