use super::*;

pub(super) const DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

pub(super) fn ty(name: &str) -> Value {
	match name {
		"string" | "integer" | "boolean" | "object" | "array" | "null" => json!({"type":name}),
		_ => json!({"$ref":format!("#/$defs/{name}")}),
	}
}

pub(super) fn nullable(schema: Value) -> Value {
	json!({"anyOf":[schema,ty("null")]})
}

pub(super) fn list(schema: Value) -> Value {
	json!({"type":"array","items":schema})
}

pub(super) fn choice(set: &str) -> Value {
	json!({"enum":words(set)})
}

pub(super) fn object(props: Value) -> Value {
	let keys: Vec<_> = props.as_object().unwrap().keys().collect();
	json!({"type":"object","properties":props,"required":keys})
}

pub(super) fn dictionary(schema: Value) -> Value {
	json!({"type":"object","additionalProperties":schema})
}

pub(super) fn bounds(low: u32, high: u32) -> Value {
	json!({"type":"integer","minimum":low,"maximum":high})
}

fn magnitude() -> String {
	let max = u64::MAX.to_string();
	let mut alternatives = vec!["[1-9][0-9]{0,18}".to_owned()];
	for (i, digit) in max.bytes().enumerate().skip(1) {
		if digit > b'0' {
			let tail = max.len() - i - 1;
			alternatives.push(format!("{}[0-{}][0-9]{{{tail}}}", &max[..i], (digit - 1) as char));
		}
	}
	alternatives.push(max);
	alternatives.join("|")
}

pub(super) fn defs() -> Value {
	let m = magnitude();
	json!({
		"U":{"type":"string","pattern":format!("^(0|{m})$"),"description":"Unsigned 64-bit decimal"},
		"UInput":{"anyOf":[ty("U"),{"type":"integer","minimum":0,"maximum":u64::MAX}],"description":"Decimal string or unsigned JSON integer without fraction or exponent"},
		"I":{"type":"string","pattern":format!("^(0|-?({m}))$"),"description":"Signed difference of two U values"},
		"D":{"type":"string","pattern":"^(0|[1-9][0-9]*)([.][0-9]{0,5}[1-9])?$","description":"Rounded to six decimal places"},
		"N":bounds(0,u32::MAX),
		"A":{"type":"string","pattern":"^0x[0-9a-f]{16}$"},
		"W":{"type":"string","pattern":"^0x[0-9a-f]{8}$"},
		"B":{"type":"string","pattern":"^0x[0-9a-f]{2}$"},
		"Bytes":{"type":"string","contentEncoding":"base64"},
		"Confidence":choice("observed derived inferred unknown"),
		"Integrity":choice("complete partial unknown"),
		"Clock":choice("unchecked usable invalid unavailable"),
		"Loc":object(json!({"tid":ty("N"),"step":ty("U")})),
		"CallRef":object(json!({"tid":ty("N"),"call_id":ty("N")})),
		"Site":object(json!({
			"tid":ty("N"), "step":ty("U"), "call_id":nullable(ty("N")), "pc":ty("A"),
			"module":nullable(ty("string")), "module_offset":nullable(ty("A")), "symbol":nullable(ty("string")),
			"insn":nullable(ty("W")), "mnemonic":nullable(ty("string")), "operands":nullable(ty("string"))
		})),
		"Source":object(json!({
			"kind":choice("ktr atr unknown"),"version":nullable(ty("N")),
			"source_id":ty("string"),"trace_id":nullable(ty("string")),
			"identity_basis":choice("metadata sha256"),"file_bytes":ty("U")
		})),
		"Slice":object(json!({
			"offset":ty("U"),"total_bytes":ty("U"),"bytes_base64":ty("Bytes"),"next_offset":nullable(ty("U"))
		})),
		"Warning":object(json!({
			"code":ty("string"),"message":ty("string"),"count":ty("U"),"first":nullable(ty("Loc"))
		})),
		"Page":page(),
		"Error":object(json!({
			"code":{"enum":ERRORS.iter().map(|v|v.0).collect::<Vec<_>>()},
			"message":ty("string"),"retryable":ty("boolean"),"details":ty("object")
		}))
	})
}

fn page() -> Value {
	let mut page = object(json!({
		"returned":bounds(0,4096),"total":nullable(ty("U")),"scanned":nullable(ty("U")),
		"complete":ty("boolean"),"has_more":ty("boolean"),"next_cursor":nullable(ty("string")),
		"stop_reason":choice("end page_size byte_budget scan_budget error_pending")
	}));
	page["oneOf"] = json!([
		{"properties":{"complete":{"const":true},"has_more":{"const":false},"next_cursor":{"type":"null"},"stop_reason":{"const":"end"}}},
		{"properties":{"complete":{"const":false},"has_more":{"const":true},"next_cursor":{"type":"string","minLength":1},"stop_reason":{"not":{"const":"end"}}}}
	]);
	page
}

pub(super) const ERRORS: &[(&str, &str)] = &[
	("INVALID_ARGUMENT", "Unknown or incompatible option, missing argument or invalid value"),
	("UNSUPPORTED_API", "Unsupported protocol version"),
	("INVALID_REQUEST", "Malformed or oversized JSONL request"),
	("ITEM_TOO_LARGE", "The first projected item exceeds the byte budget"),
	("RESPONSE_TOO_LARGE", "Response metadata or a single value exceeds the byte budget"),
	("UNSUPPORTED_FORMAT", "Unrecognized input format or unsupported file version"),
	("CORRUPT_INPUT", "Input structure or index data cannot be decoded"),
	("SOURCE_REQUIRED", "Required primary, original or comparison trace is missing"),
	("SOURCE_MISMATCH", "Trace differs from the bound input or archive source"),
	("CAPABILITY_UNAVAILABLE", "Input does not contain the requested evidence"),
	("NOT_FOUND", "Requested file, thread, call or object was not found"),
	("OUT_OF_RANGE", "Invalid, reversed or overflowing interval or position"),
	("INVALID_CLOCK", "Timestamps missing, reversed or span no time"),
	("INVALID_CURSOR", "Malformed cursor or incompatible query"),
	("STALE_CURSOR", "The source snapshot or indexing rules changed"),
	("SOURCE_CHANGED", "A bound input changed during the session"),
	("IO_ERROR", "Reading, writing or committing failed"),
	("OUTPUT_EXISTS", "The output path is already occupied"),
	("RESOURCE_EXHAUSTED", "Insufficient storage or memory"),
	("CANCELLED", "Operation cancelled"),
	("TIMEOUT", "Request deadline exceeded"),
	("BATCH_PARTIAL", "One or more requests failed before EOF"),
	("INTERNAL_ERROR", "Unexpected internal failure"),
];

pub(super) fn errors() -> Value {
	Value::Array(
		ERRORS
			.iter()
			.map(|&(code, condition)| {
				let err = error(code, condition);
				json!({"code":code,"exit_code":err.exit(),"condition":condition,"retryable":json!(err)["retryable"]})
			})
			.collect(),
	)
}

pub(super) fn limits() -> Value {
	let mut limits = json!({});
	for (key, default, unit) in [
		("page_size", 100, "items"),
		("max_bytes", 1048576, "bytes"),
		("bins", 128, "bins"),
		("chunk_size", 4096, "bytes"),
		("text_length", 4096, "bytes"),
		("min_chars", 4, "characters"),
		("timeout_ms", 0, "ms"),
	] {
		if let spec::Kind::Number(min, max) = spec::kind("", key) {
			limits[key] = json!({"minimum":min,"maximum":max,"unit":unit,"default":(default != 0).then_some(default)});
		}
	}
	limits["scan_steps"] = json!({"minimum":"1","maximum":u64::MAX.to_string(),"default":"1000000","unit":"steps"});
	limits["cfg_scan_steps"] = json!({"minimum":"1","maximum":u64::MAX.to_string(),"default":null,"unit":"steps"});
	limits["steps"] = json!({"minimum":1,"maximum":4096,"unit":"indices"});
	limits["batch_id"] = json!({"minimum":1,"maximum":128,"unit":"UTF-8 bytes"});
	limits["batch_line"] = json!({"maximum":1048576,"unit":"UTF-8 bytes"});
	limits["memory_span"] = json!({"maximum":4096,"unit":"bytes"});
	limits
}
