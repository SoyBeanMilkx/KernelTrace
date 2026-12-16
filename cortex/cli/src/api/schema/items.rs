use super::*;

fn delta_field(key: &str) -> Value {
	match key {
		"key" => object(json!({
			"module":nullable(ty("string")),"offset":nullable(ty("A")),"va":nullable(ty("A")),
			"side":nullable(choice("left right"))
		})),
		"left" | "right" => nullable(object(json!({
			"name":ty("string"),"first":ty("CallRef"),"calls":ty("U"),"self_steps":ty("U"),"child_calls":ty("U")
		}))),
		"delta" => nullable(object(
			json!({"calls":ty("I"),"self_steps":ty("I"),"child_calls":ty("I")}),
		)),
		"status" => choice("changed unchanged unmatched left_only right_only"),
		"match_basis" => choice("va image_offset unknown"),
		_ => ty("Confidence"),
	}
}

fn field(cmd: &str, view: &str, key: &str) -> Value {
	match (cmd, view, key) {
		("diff", _, _) => return delta_field(key),
		("check", _, "tid" | "call_id") => return nullable(ty("N")),
		("check", _, "step" | "raw_index" | "byte_offset") => return nullable(ty("U")),
		("check", _, "expected" | "actual") => return nullable(ty("string")),
		("check", _, "kind") => return choice(spec::ISSUES),
		("info", "maps", "start" | "end") => return ty("A"),
		("info", "symbols", "display_name") => return ty("string"),
		("info", "symbols", "size") => return nullable(ty("U")),
		("info", "symbols", "source") => return choice("embedded attached symbol_source"),
		("info", "symbols", "name")
		| ("info", "maps", "path")
		| ("notes", _, "name" | "note")
		| ("strings", _, "text") => return json!({"anyOf":[ty("string"),ty("Slice")]}),
		("strings", "summary", "first_seen" | "last_seen") => return nullable(object(json!({
			"tid":ty("N"), "invocation_id":ty("N"), "step":ty("U"), "string_id":ty("U")
		}))),
		("memory", _, "evidence") => return choice("access modeled lifetime conflicting none"),
		("memory", _, "validity") => return choice("known stale boundary unknown"),
		("memory", _, "source" | "stale_since") => return nullable(ty("Loc")),
		("memory", _, "observed_address") => return nullable(ty("A")),
		("memory", _, "access_index" | "stale_call_id") => return nullable(ty("N")),
		("memory", _, "stale") => return ty("boolean"),
		("memory", _, "stale_function") => return nullable(ty("string")),
		("memory", _, "bytes_hex") => return nullable(json!({"type":"string","pattern":"^([0-9a-f]{2}|[?]{2})*$"})),
		("memory", _, "validity_map") => return json!({"type":"string","pattern":"^[KSCB?]+$"}),
		("search", "steps", "numeric_matches") => return list(json!({"oneOf":[
			object(json!({"source":choice("register change"),"register":ty("string")})),
			object(json!({"source":{"const":"memory"},"access_index":ty("N"),"kind":choice("read write snapshot")})),
			object(json!({"source":{"const":"immediate"},"operand_index":ty("N")}))
		]})),
		("memory", _, "bytes_ascii") => return nullable(json!({"type":"string","pattern":"^[ -~]*$"})),
		("memory", _, "bytes_base64") => return nullable(ty("Bytes")),
		("memory", _, "kind") => return choice("read write snapshot static unknown"),
		("search", "accesses", "kind") => return choice("read write snapshot external_write"),
		("search", "accesses", "access_index" | "size") => return nullable(ty("N")),
		("search", _, "external_write" | "external_writes") => {
			let boundary = object(json!({"call_id":ty("N"),"function":ty("string"),"address":ty("A"),"byte_len":ty("U")}));
			return if key == "external_write" { nullable(boundary) } else { list(boundary) };
		}
		("decode", "steps", "kind") => return choice("instruction control unknown"),
		("decode", "steps", "call_id") => return nullable(ty("N")),
		("decode", "steps", "raw_index" | "byte_offset") => return nullable(ty("U")),
		("decode", "raw", "kind") => return choice("instruction control snapshot vector unknown"),
		("references", _, "kind") => return choice("Definition Use"),
		("taint", _, "kind") => return choice("node group"),
		("taint", _, "edges") => return list(object(json!({
			"from":ty("string"),"to":ty("string"),"relation":nullable(ty("string")),"via":list(nullable(ty("U")))
		}))),
		("cfg", "dependencies", "block_id" | "join_block" | "block_step") => return nullable(ty("U")),
		("cfg", "dependencies", "kind") => return choice("taken fall-through indirect"),
		("cfg", "edges", "kind") => return choice("fallthrough branch call return resume unknown"),
		("stats", "pc", "key") => return object(json!({"pc":ty("A"),"insn":ty("W")})),
		("stats", "thread", "key") => return ty("N"),
		("stats", "function", "key") => return ty("A"),
		("stats", _, "key") => return ty("string"),
		("stats", "pc" | "mnemonic", "first" | "last") => return ty("Loc"),
		(_, _, _) => {}
	}
	match key {
		"tid" | "request_index" | "flags" | "raw_flags" | "reg_count" | "call_id" | "size" | "access_index"
		| "bin_index" | "max_depth" => ty("N"),
		"invocation_id" | "parent_id" | "depth" | "cpu" | "tlv_type" => nullable(ty("N")),
		"pc" | "address" | "pc_raw" | "reg_mask" | "target_va" => ty("A"),
		"va" | "module_offset" | "symbol_offset" | "target_offset" | "value" | "ret_val" => nullable(ty("A")),
		"words" => list(ty("A")),
		"args" => json!({"type":"array","minItems":8,"maxItems":8,"items":ty("A")}),
		"insn_raw" => ty("W"),
		"insn" => nullable(ty("W")),
		"bytes_base64" | "record_base64" => ty("Bytes"),
		"instruction" | "function" | "source" | "name" | "kind" | "status" | "message" | "perms" => ty("string"),
		"module" | "alias" | "original_name" | "mnemonic" | "operands" | "symbol" | "reason" => nullable(ty("string")),
		"severity" => choice("info warning error"),
		"clock_status" => ty("Clock"),
		"first_tick" | "last_tick" | "timestamp" | "ticks" | "until" | "parent_frame_id" | "callsite_step"
		| "return_step" => nullable(ty("U")),
		"first" => ty("CallRef"),
		"known" | "external" | "clipped" | "resumed" | "bookmark" | "relative" => ty("boolean"),
		"high" | "gap" => nullable(ty("boolean")),
		"confidence" | "body_confidence" => ty("Confidence"),
		"ratio" | "self_ratio" | "median_self" | "mean_self" => nullable(ty("D")),
		"events" => list(choice(spec::EVENTS)),
		"matched_fields" => list(ty("string")),
		"access_indices" | "byte_offsets" => list(ty("N")),
		"link" => nullable(ty("Loc")),
		"link_status" => choice("direct attached unattached unknown"),
		"return_status" => choice("confirmed unconfirmed external unknown"),
		"after_status" => choice("known partial unknown"),
		"snapshot" => nullable(object(json!({"address":ty("A"),"byte_len":ty("U")}))),
		"regs_before" => dictionary(nullable(ty("A"))),
		"vectors_before" => nullable(dictionary(nullable(json!({"type":"string","pattern":"^0x[0-9a-f]{32}$"})))),
		"unavailable" => dictionary(ty("string")),
		"deltas" => nullable(list(object(json!({
			"name":ty("string"),"before":nullable(ty("A")),"after":nullable(ty("A")),"confidence":ty("Confidence")
		})))),
		"mem" => list(object(json!({
			"access_index":ty("N"),"kind":choice("read write snapshot"),"address":ty("A"),
			"size":ty("N"),"value":nullable(ty("A")),"confidence":ty("Confidence"),"raw_index":nullable(ty("U"))
		}))),
		"call_target" => nullable(object(json!({
			"call_id":nullable(ty("N")),"va":nullable(ty("A")),"module":nullable(ty("string")),
			"name":ty("string"),"external":ty("boolean")
		}))),
		"svc" => nullable(object(json!({
			"number":ty("N"),"name":ty("string"),"args":list(nullable(ty("A"))),"ret":nullable(ty("A"))
		}))),
		_ => ty("U"),
	}
}

pub(super) fn row(cmd: &str, view: &str, shape: &spec::Shape) -> Value {
	let mut properties = json!({});
	for key in words(shape.keys).into_iter().chain(words(shape.fields)) {
		properties[key] = field(cmd, view, key);
	}
	let mut keys = words(shape.keys);
	keys.retain(|&key| key != "request_index");
	let mut row = json!({"type":"object","properties":properties,"required":keys,"x-required-fields":keys});
	if cmd == "decode" && view == "steps" {
		row["x-discrete-required-fields"] = json!(words(shape.keys));
	}
	row
}
