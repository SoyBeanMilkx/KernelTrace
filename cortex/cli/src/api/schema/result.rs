use super::*;

fn success(cmd: &str, view: &str) -> Result<Value> {
	let variant = shape(cmd, view)?;
	let mut scope = ty("object");
	if !view.is_empty() {
		scope = object(json!({(selector(cmd)):{"const":view}}));
	}
	if cmd == "diff" {
		let side = object(json!({"tid":ty("N"),"start":ty("U"),"end":ty("U")}));
		scope["properties"]["left"] = side.clone();
		scope["properties"]["right"] = side;
		scope["required"] = json!(["mode", "left", "right"]);
	}
	let items = if variant.list() {
		let mut list = list(items::row(cmd, view, &variant));
		list["maxItems"] = json!(4096);
		list
	} else {
		json!({"type":"array","maxItems":0})
	};
	let keys = items["items"]["x-required-fields"].as_array().cloned().unwrap_or_default();
	let mut branch = object(json!({
		"schema_version":{"const":1},"command":{"const":cmd},"id":nullable(ty("string")),"ok":{"const":true},
		"source":if cmd=="schema" {ty("null")} else {ty("Source")},
		"scope":scope,"data":data::data(cmd,view)?,"items":items,"warnings":list(ty("Warning")),
		"error":ty("null"),"page":ty("Page")
	}));
	branch["title"] = json!(if view.is_empty() { cmd.to_owned() } else { format!("{cmd}.{view}") });
	branch["x-required-fields"] = json!(keys);
	if cmd == "decode" && view == "steps" {
		branch["if"] = json!({"properties":{"scope":{"required":["steps"]}}});
		branch["then"] = json!({"properties":{"items":{"items":{"required":["request_index"]}}}});
	}
	if !variant.list() {
		branch["properties"]["page"]["properties"] = json!({
			"returned":{"const":0},"total":{"const":"0"},"scanned":{"type":"null"},"complete":{"const":true}
		});
	}
	Ok(branch)
}

pub(super) fn result(cmd: &str) -> Result<Value> {
	let mut variants = Vec::new();
	for &(name, _, _) in COMMANDS {
		if name == cmd && name != "batch" || cmd == "batch" && batch_allowed(name) {
			for view in views(name)? {
				if cmd != "batch" || !spec::writes(name, view) {
					variants.push(success(name, view)?);
				}
			}
		}
	}
	let mut failed = object(json!({
		"schema_version":{"const":1},"command":nullable(ty("string")),"id":nullable(ty("string")),
		"ok":{"const":false},"source":nullable(ty("Source")),"scope":nullable(ty("object")),
		"data":ty("null"),"items":{"type":"array","maxItems":0},"page":ty("null"),
		"warnings":list(ty("Warning")),"error":ty("Error")
	}));
	failed["title"] = json!("error");
	variants.push(failed);
	Ok(json!({"$schema":DRAFT,"type":"object","$defs":defs(),"oneOf":variants}))
}
