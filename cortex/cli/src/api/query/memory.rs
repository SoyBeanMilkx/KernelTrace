use super::*;

pub(super) fn normalize(args: &mut serde_json::Map<String, Value>) -> Result<()> {
	let fields = args.get("fields").and_then(Value::as_array);
	let has = |key: &str| fields.is_some_and(|list| list.iter().any(|v| v == key));
	let encoding = args.get("encoding").and_then(Value::as_str);
	let hex = has("bytes_hex");
	let ascii = has("bytes_ascii");
	let base64 = has("bytes_base64");
	if encoding == Some("coverage") && (hex || ascii || base64) {
		return Err(invalid("Coverage excludes byte fields. Use --encoding hex or omit --fields"));
	}
	let evidence = fields.is_some_and(|list| list.iter().filter_map(Value::as_str)
		.any(|s| !in_set(spec::BUFFER_FIELDS, s)));
	let contiguous = match args.get("layout").and_then(Value::as_str) {
		Some(layout) => layout == "contiguous",
		None => has("validity_map") || args.get("output").is_some_and(|v| v == "compact")
			&& !evidence && encoding != Some("base64"),
	};
	if contiguous && (evidence || encoding == Some("base64")) {
		return Err(invalid("Use --layout spans for per-source evidence or Base64. Contiguous supports hex, ascii and coverage"));
	}
	if !contiguous && has("validity_map") {
		return Err(invalid("--fields validity_map requires --layout contiguous"));
	}
	let display = if ascii { "ascii" } else { "hex" };
	if hex && ascii || (hex || ascii) && encoding.is_some_and(|e| e != display) {
		return Err(invalid("Use one display encoding matching --fields"));
	}
	if contiguous {
		args.insert("layout".into(), json!("contiguous"));
	}
	if contiguous || hex || ascii {
		args.entry("encoding").or_insert(json!(display));
	}
	Ok(())
}
