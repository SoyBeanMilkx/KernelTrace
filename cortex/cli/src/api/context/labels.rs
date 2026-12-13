use super::*;
use std::collections::BTreeMap;

fn address(s: &str) -> Option<u64> {
	let digits = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
	((1..=16).contains(&digits.len()) && digits.bytes().all(|v| v.is_ascii_hexdigit()))
		.then(|| u64::from_str_radix(digits, 16).ok())?
}

fn numeric(v: &Value) -> Option<u64> {
	v.as_u64().or_else(|| address(v.as_str()?))
}

pub(super) fn load(path: &Path, bases: &HashMap<String, u64>) -> Result<Vec<(u64, String)>> {
	const MAX: u64 = 64 << 20;
	let mut text = String::new();
	File::open(path)?.take(MAX + 1).read_to_string(&mut text)?;
	if text.len() as u64 > MAX {
		return Err(invalid("Symbol map exceeds 64 MiB"));
	}
	let text = text.trim_start_matches('\u{feff}').trim();
	let mut entries = BTreeMap::new();
	let mut add = |line: usize, module: Option<&str>, at: Option<u64>, name: &str| -> Result<()> {
		let bad = |msg| invalid(msg).details(json!({"path":path,"entry":line}));
		let mut va = at.ok_or_else(|| bad("Invalid symbol address"))?;
		if let Some(module) = module {
			let base = bases.get(module).ok_or_else(|| bad("Unknown symbol module"))?;
			va = base.checked_add(va).ok_or_else(|| bad("Symbol address overflow"))?;
		}
		let name = name.trim();
		if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
			return Err(bad("Invalid symbol name"));
		}
		if entries.insert(va, name.to_owned()).is_some() {
			return Err(bad("Duplicate symbol address"));
		}
		Ok(())
	};
	if text.starts_with(['[', '{']) {
		let rows = serde_json::from_str::<Value>(text).map_err(|e| invalid(format!("Invalid symbol map: {e}")))?;
		let rows = rows.as_array().ok_or_else(|| invalid("Expected an array of symbol mappings"))?;
		for (i, row) in rows.iter().enumerate() {
			let name = row["name"].as_str().unwrap_or_default();
			match (row.get("address"), row.get("offset"), row.get("module")) {
				(Some(va), None, None) => add(i + 1, None, numeric(va), name)?,
				(None, Some(offset), Some(Value::String(module))) => add(i + 1, Some(module), numeric(offset), name)?,
				_ => return Err(invalid("Specify address or module and offset").details(json!({"entry":i + 1}))),
			}
		}
	} else {
		for (i, line) in text.lines().enumerate() {
			let line = line.trim();
			if line.is_empty() || line.starts_with('#') {
				continue;
			}
			let (key, name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
			if let Some((module, offset)) = key.rsplit_once('+') {
				add(i + 1, Some(module), address(offset), name)?;
			} else {
				add(i + 1, None, address(key), name)?;
			}
		}
	}
	if entries.is_empty() {
		return Err(invalid("Empty symbol map"));
	}
	Ok(entries.into_iter().collect())
}
