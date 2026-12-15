mod common;

use common::{api, fixture};
use serde_json::json;

#[test]
fn dynamic_strings_keep_global_ids_across_scopes_and_pages() {
	let dir = tempfile::tempdir().unwrap();
	let ktr = dir.path().join("nested.ktr");
	let atr = dir.path().join("nested.atr");
	fixture(&ktr, &[7]);
	let saved = api("index", &ktr, &["--out", atr.to_str().unwrap()]);
	assert_eq!(saved["ok"], true, "{saved}");
	for path in [&ktr, &atr] {
		let strings = |args: &[&str]| api("strings", path, args);
		let all = strings(&[]);
		let rows = &all["items"];
		assert_eq!(rows.as_array().unwrap().len(), 5, "{all}");
		assert_eq!(strings(&["--call", "0"])["items"], *rows);
		assert_eq!(strings(&["--call", "0", "--scope", "self"])["items"], json!([rows[0], rows[4]]));
		for scope in ["subtree", "inclusive"] {
			assert_eq!(strings(&["--call", "1", "--scope", scope])["items"], json!([rows[1], rows[2], rows[3]]));
		}
		for scope in ["self", "subtree"] {
			assert_eq!(strings(&["--call", "3", "--scope", scope])["items"], json!([rows[4]]));
		}
		let args = ["--tid", "7", "--inv", "1", "--call", "1", "--scope", "self", "--page-size", "1"];
		let page = strings(&args);
		assert_eq!(page["items"], json!([rows[1]]), "{page}");
		let cursor = page["page"]["next_cursor"].as_str().unwrap();
		let next = strings(&[&args[..], &["--cursor", cursor]].concat());
		assert_eq!(next["items"], json!([rows[3]]));
		assert_eq!(next["page"]["has_more"], false);
		assert_eq!(strings(&["--call", "1", "--text", "nested", "--address", "0x8000"])["items"], json!([rows[2]]));
		assert_eq!(strings(&["--call", "1", "--scope", "self", "--text", "nested"])["items"], json!([]));
		assert_eq!(strings(&["--call", "1", "--inv", "2"])["items"], json!([]));
		assert_eq!(strings(&["--call", "99"])["error"]["code"], "NOT_FOUND");
	}
}

#[test]
fn call_selection_requires_a_unique_thread_and_dynamic_view() {
	let dir = tempfile::tempdir().unwrap();
	let ktr = dir.path().join("threads.ktr");
	fixture(&ktr, &[7, 9]);
	let strings = |args: &[&str]| api("strings", &ktr, args);
	for args in [&["--call", "0"][..], &["--scope", "self"], &["--view", "static", "--tid", "7", "--call", "1"]] {
		assert_eq!(strings(args)["error"]["code"], "INVALID_ARGUMENT");
	}
	let all = strings(&[]);
	assert_eq!(all["items"].as_array().unwrap().len(), 10);
	let selected = strings(&["--tid", "9", "--call", "2"]);
	assert_eq!(selected["items"], json!([all["items"][7]]));
}

#[test]
fn summary_groups_exact_text_without_losing_history() {
	let dir = tempfile::tempdir().unwrap();
	let path = dir.path().join("summary.ktr");
	fixture(&path, &[7, 9]);
	let strings = |args: &[&str]| api("strings", &path, args);
	let args = ["--view", "summary", "--text", "root", "--page-size", "1"];
	let first = strings(&args);
	let row = &first["items"][0];
	assert_eq!(row["text"], "root one");
	assert_eq!(row["histories"], "2");
	assert_eq!(row["occurrences"], "2");
	assert_eq!(row["thread_count"], "2");
	assert!(row["first_seen"].is_null() && row["last_seen"].is_null());
	let cursor = first["page"]["next_cursor"].as_str().unwrap();
	let next = strings(&[&args[..], &["--cursor", cursor]].concat());
	assert_eq!(next["items"][0]["text"], "root two");
	assert_eq!(next["page"]["has_more"], false);
	let one = strings(&["--view", "summary", "--tid", "9", "--call", "1", "--scope", "self"]);
	assert_eq!(one["items"].as_array().unwrap().len(), 2);
	assert_eq!(one["items"][0]["first_seen"]["step"], "1");
	assert_eq!(one["items"][1]["last_seen"]["step"], "3");
	let history = strings(&["--text", "root one", "--exact"]);
	assert_eq!(history["items"].as_array().unwrap().len(), 2);
	assert_eq!(history["items"][0]["string_id"], row["string_id"]);
	assert_eq!(strings(&["--text", "root", "--exact"])["items"], json!([]));
	assert_eq!(strings(&["--exact"])["error"]["code"], "INVALID_ARGUMENT");
}
