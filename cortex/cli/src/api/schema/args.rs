use super::*;
use spec::{COMMON, Kind, Shape, in_set, kind};

fn option(cmd: &str, key: &str, view: &str, shape: &Shape) -> Value {
	let mut schema = match kind(cmd, key) {
		Kind::Flag => ty("boolean"),
		Kind::Number(_, _) if key == "width" => json!({"enum":[4,8]}),
		Kind::Number(lo, hi) => bounds(lo, hi),
		Kind::Decimal(false) => ty("UInput"),
		Kind::Decimal(true) => json!({"$ref":"#/$defs/UInput","not":{"enum":["0",0]}}),
		Kind::Hex(n) => {
			let hex = json!({"type":"string","pattern":format!("^0x[0-9a-fA-F]{{1,{n}}}$")});
			if matches!(key, "offset" | "equals") { json!({"anyOf":[hex,ty("UInput")]}) } else { hex }
		}
		Kind::Text if key == "command" => json!({"enum":COMMANDS.iter().map(|item|item.0).collect::<Vec<_>>()}),
		Kind::Text if key == "reg" => {
			json!({"type":"string","pattern":"^([xX]([0-9]|[12][0-9]|30)|[fF][pP]|[lL][rR]|[sS][pP]|[nN][zZ][cC][vV])$"})
		}
		Kind::Text if cmd == "notes" && spec::writes(cmd, view) && matches!(key, "text" | "name") => {
			json!({"type":"string","pattern":r"\S","x-max-utf8-bytes":if key == "text" {65536} else {256}})
		}
		Kind::Text => json!({"type":"string","minLength":1}),
		Kind::Enum(_) if key == selector(cmd) => json!({"const":view}),
		Kind::Enum(_) if key == "format" && spec::writes(cmd, view) => choice("json"),
		Kind::Enum(set) => choice(set),
		Kind::Array => {
			let mut array = list(match key {
				"fields" => choice(&format!("{} {}", shape.keys, shape.fields)),
				"event" => choice(spec::EVENTS),
				"steps" => ty("UInput"),
				_ => json!({"type":"string","minLength":1}),
			});
			array["minItems"] = json!(1);
			if key == "steps" {
				array["maxItems"] = json!(4096);
			}
			array
		}
	};
	let default = match key {
		"page_size" => json!(100),
		"output" => json!("full"),
		"range_mode" => json!("overlap"),
		"numeric_source" => json!("any"),
		"max_bytes" => json!(1048576),
		"format" => json!("json"),
		"chunk_size" | "text_length" => json!(4096),
		"start" | "left_start" | "right_start" | "byte_offset" | "text_offset" => json!("0"),
		"before" | "after" => json!(0),
		"min_chars" => json!(4),
		"bins" => json!(128),
		"axis" => json!("step"),
		"scan_steps" if cmd == "search" => json!("1000000"),
		"encoding" => json!("base64"),
		"address_mode" => json!("auto"),
		"stdin" => json!(true),
		"length" if cmd == "search" => json!("1"),
		"sort_by" if cmd == "calls" => json!("start"),
		"sort_by" if view == "instances" => json!("total_steps"),
		"sort_by" => json!("self_steps"),
		"direction" if cmd == "stats" => json!("desc"),
		"direction" if cmd != "taint" && cmd != "calls" => json!("asc"),
		"width" => json!(8),
		"detail" => json!("compact"),
		"scope" if cmd == "strings" => json!("subtree"),
		"scope" => json!("inclusive"),
		"at" if view == "definitions" => json!("before"),
		"at" => json!("after"),
		"level" => json!("quick"),
		_ if key != "use_other" && matches!(kind(cmd, key), Kind::Flag) => json!(false),
		_ => Value::Null,
	};
	if !default.is_null() {
		schema["default"] = default;
	}
	if (cmd, view, key) == ("calls", "list", "direction") {
		schema["description"] = json!("Defaults to asc for start, desc for step counts.");
	}
	if (cmd, view, key) == ("decode", "steps", "max_bytes") {
		schema["description"] = json!("If omitted, one step with mem may exceed the default page budget up to the maximum. An explicit limit is always enforced.");
	}
	schema
}

fn any(set: &str) -> Value {
	let rules: Vec<_> = words(set).iter().map(|key| json!({"required":[key]})).collect();
	json!({"anyOf":rules})
}

fn constraints(cmd: &str, view: &str, shape: &Shape) -> Vec<Value> {
	let mut rules = Vec::new();
	if cmd == "calls" {
		rules.push(json!({"not":{"required":["limit","page_size"]}}));
	}
	if cmd == "diff" {
		rules.push(json!({"not":{"required":["other","use_other"]}}));
	}
	if in_set(shape.options, "address_mode") {
		rules.push(json!({"dependentRequired":{"address_mode":["address"]}}));
	}
	if in_set(shape.options, "exact") {
		rules.push(json!({"dependentRequired":{"exact":["text"]}}));
	}
	if in_set(shape.options, "scope") {
		let calls = if cmd == "diff" { "left_call right_call" } else { "call" };
		rules.push(json!({"if":{"required":["scope"]},"then":any(calls)}));
	}
	if shape.allows(cmd, view, "text_offset") {
		let field = match view {
			"dynamic" | "static" | "summary" => "text",
			"marks" => "note",
			"maps" => "path",
			_ => "name",
		};
		rules.push(json!({"if":any("text_offset text_length"),"then":{
			"required":["fields"],"properties":{"fields":{"contains":{"const":field}}}
		}}));
	}
	match (cmd, view) {
		("taint", _) => rules.push(json!({"dependentRequired":{"expand":["group_by"]},"oneOf":[
			{"required":["reg"],"not":any("address length")},
			{"required":["address","length"],"not":any("reg width")}
		]})),
		("notes", "annotate" | "rename") => {
			let key = if view == "annotate" { "text" } else { "name" };
			rules.push(json!({"oneOf":[
				{"required":[key],"properties":{"clear":{"const":false}}},
				{"required":["clear"],"properties":{"clear":{"const":true}},"not":{"required":[key]}}
			]}));
		}
		("strings", "dynamic") => rules.push(json!({"dependentRequired":{"expand":["group_by"]}})),
		("memory", _) => {
			let spans: Vec<_> = words(shape.fields).into_iter().filter(|k| {
				!in_set(spec::BUFFER_FIELDS, k)
			}).collect();
			rules.push(json!({"if":{"required":["layout"],"properties":{"layout":{"const":"contiguous"}}},
				"then":{"properties":{"format":{"not":{"const":"base64"}},"encoding":{"not":{"const":"base64"}},
					"fields":{"not":{"contains":{"enum":spans}}}}}}));
			rules.push(json!({"if":{"required":["fields"],"properties":{"fields":{"contains":{"const":"validity_map"}}}},
				"then":{"properties":{"layout":{"const":"contiguous"}}}}));
			rules.push(json!({"if":{"required":["fields"],"properties":{"fields":{"contains":{"const":"bytes_base64"}}}},
				"then":{"properties":{"encoding":{"not":{"const":"coverage"}},"format":{"not":{"const":"coverage"}}}}}));
			for encoding in ["hex", "ascii", "base64", "coverage"] {
				rules.push(json!({"if":{"required":["format"],"properties":{"format":{"const":encoding}}},
					"then":{"properties":{"encoding":{"const":encoding}}}}));
			}
			for (encoding, other) in [("hex", "bytes_ascii"), ("ascii", "bytes_hex")] {
				rules.push(
					json!({"if":{"required":["fields"],"properties":{"fields":{"contains":{"const":format!("bytes_{encoding}")}}}},
					"then":{"properties":{"encoding":{"const":encoding},"format":{"enum":["json","jsonl",encoding]},
						"fields":{"not":{"contains":{"const":other}}}}}}),
				);
			}
		}
		("split", _) => rules.push(json!({"if":any("start end"),"then":{"not":{"required":["max_input_steps"]}}})),
		("index", _) => rules.push(json!({"oneOf":[
			{"required":["out"],"properties":{"accelerate":{"const":false}}},
			{"required":["accelerate"],"properties":{"accelerate":{"const":true}},"not":any("out so")}
		]})),
		("decode", "steps") => {
			rules.push(
				json!({"dependentRequired":{"before":["step"],"after":["step"]},"not":{"required":["step","steps"]}}),
			);
			rules.push(json!({"if":any("step steps"),"then":{"not":any("direction start end inv call scope")}}));
		}
		("calls", "node" | "ancestors") => {
			rules.push(json!({"oneOf":[{"required":["step"]},{"required":["call"]}]}));
		}
		("diff", "path") => {
			for side in ["left", "right"] {
				rules.push(json!({"if":{"required":[format!("{side}_call")]},
					"then":{"not":any(&format!("{side}_start {side}_end"))}}));
			}
		}
		("search", _) => {
			if view == "steps" {
				rules.push(any(
					"pc insn module offset symbol target mnemonic text event svc reg equals address access value byte",
				));
				rules.push(json!({"dependentRequired":{"numeric_source":["equals"]},"not":{"required":["numeric_source","reg"]}}));
			} else {
				rules.push(json!({"dependentRequired":{"equals":["reg"]}}));
			}
			rules.push(json!({"not":{"required":["byte","value"]},"dependentRequired":{
				"offset":["module"],"pc_end":["pc"],"ignore_case":["text"],"length":["address"],
				"changed":["reg"],"changed_to":["reg"]
			}}));
			rules.push(json!({"if":{"required":["reg"]},"then":{"oneOf":[
				{"required":["equals"]},{"required":["changed_to"]},
				{"required":["changed"],"properties":{"changed":{"const":true}}}
			]}}));
		}
		("schema", _) => rules.push(json!({"dependentRequired":{"part":["command"]}})),
		_ => {}
	}
	rules
}

fn alternatives(cmd: &str, batch_only: bool) -> Result<Value> {
	let variants = views(cmd)?;
	let mut branches = Vec::new();
	let mut cli = json!({});
	for &view in &variants {
		let writes = spec::writes(cmd, view);
		let batch = batch_allowed(cmd) && !writes;
		if batch_only && !batch {
			continue;
		}
		let shape = shape(cmd, view)?;
		let mut props = json!({});
		if batch && cmd != "schema" {
			props["input"] = json!({"type":"string","minLength":1,
				"description":"Batch only. Supply the input until bound, then omit or repeat the same file."});
		}
		let mut cli_options = json!({});
		let mut keys = words(shape.options);
		keys.extend(words(COMMON));
		let select = selector(cmd);
		if !view.is_empty() {
			keys.push(select);
		}
		let mut needs = words(spec::required(cmd, view));
		if cmd == "diff" || view != variants[0] && !(cmd == "calls" && view == "node") {
			needs.push(select);
		}
		for key in keys {
			if !shape.allows(cmd, view, key) {
				continue;
			}
			let mut param = option(cmd, key, view, &shape);
			if key == select && !needs.contains(&select) {
				param["default"] = json!(view);
			}
			if key != "use_other" {
				let mut description = param.clone();
				description["flag"] = json!(format!("--{}", key.replace('_', "-")));
				description["syntax"] = json!(match key {
					"event" | "so" => "repeat",
					"steps" | "fields" => "comma_list",
					_ if matches!(kind(cmd, key), Kind::Flag) => "switch",
					"offset" | "equals" => "hex_or_unsigned_decimal",
					_ if matches!(kind(cmd, key), Kind::Hex(_)) => "hex_short_or_padded",
					_ => "value",
				});
				cli_options[key] = description;
			}
			if batch && key == "format" {
				param["enum"].as_array_mut().unwrap().retain(|v| v != "jsonl");
			}
			if !batch || !in_set("symbol_map symbol_source so prefer_atr", key) {
				props[key] = param;
			}
		}
		let rules = constraints(cmd, view, &shape);
		let label = if view.is_empty() { cmd } else { view };
		cli[label] = json!({"writes":writes,"batch":batch,"options":cli_options,"required":needs,"constraints":rules});
		if (cmd, view) == ("session", "close") {
			cli[label]["batch_only"] = json!(true);
		}
		let keys: Vec<_> = words(shape.keys)
			.into_iter()
			.filter(|&k| k != "request_index")
			.collect();
		let mut branch = json!({
			"type":"object","title":label,"properties":props,"required":needs,
			"additionalProperties":false,"x-required-fields":keys
		});
		if in_set(shape.options, "tid") || cmd == "diff" {
			let fields = words(spec::selection(cmd, view));
			let triggers: Vec<_> = words("start end step steps inv call descendant_of").into_iter()
				.filter(|k| in_set(shape.options, k)).collect();
			let selection = json!({"required_when_ambiguous":fields,"require_tid_for":triggers,"infer":"single_thread"});
			cli[label]["thread_selection"] = selection.clone();
			branch["x-thread-selection"] = selection;
		}
		if !rules.is_empty() {
			branch["allOf"] = json!(rules);
		}
		branches.push(branch);
	}
	Ok(json!({
		"type":"object","oneOf":branches,
		"x-cli":{
			"command":cmd, "prefix":["cortex","--api","1",cmd],
			"positionals":if cmd == "schema" {json!([])} else {json!(["input"])},
			"selector":(!variants[0].is_empty()).then_some(selector(cmd)), "views":cli,
			"batch":batch_allowed(cmd),"mapping":"Remove -- and replace hyphens with underscores"
		}
	}))
}

pub(super) fn args(cmd: &str) -> Result<Value> {
	let mut schema = alternatives(cmd, false)?;
	schema["$schema"] = json!(DRAFT);
	schema["$defs"] = defs();
	if cmd == "batch" {
		let mut entries = Vec::new();
		for &(name, _, _) in COMMANDS.iter().filter(|v| batch_allowed(v.0)) {
			let mut options = alternatives(name, true)?;
			options.as_object_mut().unwrap().remove("x-cli");
			let mut entry = object(json!({
				"id":{"type":"string","minLength":1,"maxLength":128,"x-max-utf8-bytes":128},
				"command":{"const":name},"args":options
			}));
			entry["additionalProperties"] = json!(false);
			entries.push(entry);
		}
		schema["$defs"]["Request"] = json!({"oneOf":entries,"x-max-utf8-bytes":1048576});
		schema["x-cli"]["optional_positionals"] = json!(["input"]);
		schema["x-cli"]["stdin"] = json!({
			"format":"jsonl","item":ty("Request"),"utf8_bom":"optional_per_line","blank_lines":"ignore",
			"input_binding":"Use the positional input or args.input on the first successful non-schema request. Bind another file after session close.",
			"pages_per_request":1,
			"result_file":"Startup only. A new JSONL file receives responses. Receipts use byte offsets and lengths including the newline."
		});
	}
	Ok(schema)
}
