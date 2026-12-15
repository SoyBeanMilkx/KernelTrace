mod args;
mod data;
mod examples;
mod items;
mod result;
mod types;

use super::*;
use spec::{COMMANDS, batch_allowed, selector, shape, writable};
use types::*;

fn words(s: &str) -> Vec<&str> {
	s.split_ascii_whitespace().collect()
}

fn views(cmd: &str) -> Result<Vec<&'static str>> {
	let set = spec::views(cmd)?;
	Ok(if set.is_empty() { vec![""] } else { words(set) })
}

fn directory() -> Result<Value> {
	let mut commands = Vec::new();
	for &(name, summary, set) in COMMANDS {
		let kinds: &[&str] = match name {
			"schema" => &[],
			"split" => &["ktr"],
			"notes" => &["atr"],
			"decode" => &["ktr", "atr", "unknown"],
			_ => &["ktr", "atr"],
		};
		let mut paged = false;
		for view in views(name)? {
			paged |= shape(name, view)?.list();
		}
		commands.push(json!({
			"name":name, "summary":summary, "input_kinds":kinds, "views":words(set),
			"selector":(!set.is_empty()).then_some(selector(name)), "batch":batch_allowed(name),
			"writes":writable(name) || !spec::write_views(name).is_empty(), "write_views":words(spec::write_views(name)), "paged":paged
		}));
	}
	let mut exits = json!({"0":["OK"]});
	for &(code, _) in ERRORS {
		let key = error(code, "").exit().to_string();
		if exits[&key].is_null() {
			exits[&key] = json!([]);
		}
		exits[&key].as_array_mut().unwrap().push(json!(code));
	}
	Ok(json!({
		"api_version":1, "program_version":env!("CARGO_PKG_VERSION"),
		"default_format":"json", "commands":commands, "limits":limits(), "exit_codes":exits,
		"types":{
			"$schema":DRAFT,"$defs":defs(),
			"coordinates":{
				"bytes":["source_id","byte_offset"], "records":["source_id","raw_index"],
				"steps":["trace_id","tid","step"], "calls":["trace_id","tid","call_id"],
				"origin":0, "interval":"[start,end)", "thread_order":"tid,step"
			},
			"missing":{"unknown":null,"absent":"not projected","empty":[],"reasons":words(
				"not_recorded not_indexed not_scanned not_applicable unmapped boundary corrupt conflicting unknown_write external_write ambiguous_tag freed new_allocation resized file_mapping"
			)}
		}
	}))
}

pub(super) fn run(q: &Query) -> Result<Page> {
	let Some(cmd) = q.s("command") else { return Ok(Page::new(directory()?)) };
	spec::views(cmd)?;
	let part = q.s("part");
	let mut data = json!({"api_version":1,"command":cmd});
	for section in ["args", "result", "errors", "examples"] {
		if part.is_some_and(|name| name != section) {
			continue;
		}
		q.check()?;
		data[section] = match section {
			"args" => args::args(cmd)?,
			"result" => result::result(cmd)?,
			"errors" => errors(),
			_ => examples::examples(cmd)?,
		};
	}
	Ok(Page::new(data))
}
