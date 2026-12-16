use super::*;
mod memory;
use spec::{Kind, Shape, in_set, kind, selector};
use std::time::{Duration, Instant};

pub(super) struct Query {
	pub cmd: String,
	pub args: Value,
	pub pos: Value,
	pub limit: usize,
	pub max_bytes: usize,
	pub key: String,
	pub shape: Shape,
	pub id: Value,
	pub scope: Value,
	pub deadline: Option<Instant>,
	pub started: Instant,
	pub metrics: bool,
	pub row_time: std::cell::Cell<Duration>,
}

pub(super) fn number(v: &Value) -> Option<u64> {
	if let Some(s) = v.as_str() {
		if let Some(hex) = s.strip_prefix("0x") {
			return u64::from_str_radix(hex, 16).ok();
		}
		return s.parse().ok();
	}
	v.as_u64()
}

pub(super) fn register(name: &str) -> Result<usize> {
	match name.to_ascii_uppercase().as_str() {
		"X29" => Ok(29),
		"X30" => Ok(30),
		name => cortex_core::arm64::REG_NAMES.iter().position(|&s| s == name)
			.ok_or_else(|| invalid("Unknown register")),
	}
}

fn decimal(s: &str) -> bool {
	(s == "0" || !s.starts_with('0')) && s.bytes().all(|v| v.is_ascii_digit()) && s.parse::<u64>().is_ok()
}

fn normalized(cmd: &str, key: &str, mut value: Value, cli: bool) -> Result<Value> {
	let bad = || invalid(format!("Invalid --{}", key.replace('_', "-"))).details(json!({"field":key}));
	match kind(cmd, key) {
		Kind::Flag if value.is_boolean() => {}
		Kind::Number(lo, hi) => {
			if cli && let Some(s) = value.as_str().filter(|s| decimal(s)) {
				value = json!(s.parse::<u64>().unwrap());
			}
			if !value.as_u64().is_some_and(|v| (lo as u64..=hi as u64).contains(&v)) {
				return Err(invalid(format!("--{} expects an integer in {lo}..={hi}", key.replace('_', "-")))
					.details(json!({"field":key,"minimum":lo,"maximum":hi})));
			}
		}
		Kind::Decimal(positive) => {
			if let Some(n) = value.as_u64() {
				value = json!(n.to_string());
			}
			if !value.as_str().is_some_and(|s| decimal(s) && (!positive || s != "0")) {
				let sign = if positive { "positive" } else { "nonnegative" };
				return Err(invalid(format!("--{} expects a {sign} decimal integer", key.replace('_', "-"))).details(json!({"field":key})));
			}
		}
		Kind::Hex(width) => {
			let hex = value.as_str().and_then(|s| s.strip_prefix("0x"));
			let decimal_value = matches!(key, "offset" | "equals") && (value.is_u64() || value.as_str().is_some_and(decimal));
			if !decimal_value && !hex.is_some_and(|s| {
				!s.is_empty() && s.len() <= width && s.bytes().all(|b| b.is_ascii_hexdigit())
			}) {
				let suffix = if matches!(key, "offset" | "equals") { " or an unsigned decimal integer" } else { "" };
				return Err(invalid(format!("--{} expects 0x followed by 1 to {width} hex digits{suffix}",key.replace('_', "-")))
					.details(json!({"field":key})));
			}
			value = json!(format!("0x{:0width$x}", number(&value).ok_or_else(bad)?));
		}
		Kind::Enum(set) if value.as_str().is_some_and(|s| in_set(set, s)) => {}
		Kind::Enum(set) => return Err(error::choice(key, value.as_str().unwrap_or(""), set)),
		Kind::Array => {
			let list = value.as_array_mut().filter(|a| !a.is_empty()).ok_or_else(bad)?;
			if key == "steps" && list.len() > 4096 {
				return Err(bad());
			}
			for v in list {
				if key == "steps"
					&& let Some(n) = v.as_u64() {
					*v = json!(n.to_string());
				}
				let s = v.as_str().filter(|s| !s.is_empty()).ok_or_else(bad)?;
				if key == "steps" && !decimal(s) || key == "event" && !in_set(spec::EVENTS, s) {
					return Err(bad());
				}
			}
		}
		Kind::Text if value.as_str().is_some_and(|s| !s.is_empty()) => {}
		_ => return Err(bad()),
	}
	Ok(value)
}

pub(super) fn parse(cmd: &str, args: &[String]) -> Result<(Option<PathBuf>, Value)> {
	spec::views(cmd)?;
	let mut path = None;
	let mut options = json!({});
	let mut iter = args.iter();
	while let Some(token) = iter.next() {
		if !token.starts_with('-') {
			if cmd == "schema" || path.is_some() {
				return Err(invalid("Unexpected positional argument"));
			}
			path = Some(PathBuf::from(token));
			continue;
		}
		let flag = token
			.strip_prefix("--")
			.ok_or_else(|| invalid(token))?;
		if flag.contains('_') {
			return Err(invalid(format!("CLI options use hyphens. Use --{}", flag.replace('_', "-"))));
		}
		let key = &flag.replace('-', "_");
		if key == "use_other" || options.get(key).is_some() && !matches!(key.as_str(), "so" | "event") {
			return Err(invalid(format!("Unexpected or repeated {token}")));
		}
		if matches!(kind(cmd, key), Kind::Flag) {
			options[key] = json!(true);
			continue;
		}
		let raw = iter
			.next()
			.filter(|s| !s.starts_with("--"))
			.ok_or_else(|| invalid(format!("Missing value for {token}")))?;
		match key.as_str() {
			"so" | "event" => {
				if options[key].is_null() {
					options[key] = json!([]);
				}
				options[key].as_array_mut().unwrap().push(json!(raw));
			}
			"steps" | "fields" => options[key] = json!(raw.split(',').collect::<Vec<_>>()),
			_ => options[key] = json!(raw),
		}
	}
	if path.is_none() && !matches!(cmd, "schema" | "batch") {
		return Err(invalid("Input file required"));
	}
	Ok((path, options))
}

pub(super) struct Workload {
	min: u64,
	min_self: u64,
	own: bool,
	desc: bool,
}

impl Workload {
	pub fn new(q: &Query, default: &str) -> Self {
		Self {
			min: q.u("min_steps").unwrap_or(0),
			min_self: q.u("min_self_steps").unwrap_or(0),
			own: q.s("sort_by").unwrap_or(default) == "self_steps",
			desc: q.s("direction") != Some("asc"),
		}
	}

	pub fn keep(&self, total: u64, own: u64) -> bool {
		total >= self.min && own >= self.min_self
	}

	pub fn rank(&self, total: u64, own: u64) -> u64 {
		let value = if self.own { own } else { total };
		if self.desc { !value } else { value }
	}
}

impl Query {
	pub fn new(cmd: &str, mut args: Value, id: Value) -> Result<Self> {
		let batch = !id.is_null();
		let views = spec::views(cmd)?;
		let obj = args
			.as_object_mut()
			.ok_or_else(|| error("INVALID_REQUEST", "args must be an object"))?;
		if cmd == "calls"
			&& let Some(limit) = obj.remove("limit")
			&& obj.insert("page_size".into(), limit).is_some() {
			return Err(invalid("Use either --page-size or --limit"));
		}
		if cmd == "memory" && obj.get("format").and_then(Value::as_str).is_some_and(|f| in_set("base64 hex ascii coverage", f)) {
			let encoding = obj.remove("format").unwrap();
			if obj.get("encoding").is_some_and(|v| *v != encoding) {
				return Err(invalid("Conflicting --format and --encoding values"));
			}
			obj.insert("encoding".into(), encoding);
		}
		if batch && obj.get("format").is_some_and(|v| v != "json") {
			return Err(invalid("Batch returns one JSON page per request. Use format=json and pass cursor to continue"));
		}
		let select = selector(cmd);
		if !views.is_empty() && !obj.contains_key(select) {
			let default = if cmd == "calls" && (obj.contains_key("call") || obj.contains_key("step")) {
				"node"
			} else if cmd == "diff" {
				return Err(invalid("--mode is required"));
			} else {
				views.split_ascii_whitespace().next().unwrap()
			};
			obj.insert(select.into(), json!(default));
		}
		let view = obj.get(select).and_then(Value::as_str).unwrap_or("").to_owned();
		let shape = spec::shape(cmd, &view)?;
		let writes = spec::writes(cmd, &view);
		if batch && (cmd == "batch" || writes) {
			return Err(invalid("Batch requests must be read-only"));
		}
		if writes && obj.get("format").is_some_and(|v| v != "json") {
			return Err(invalid("Write operations require JSON format"));
		}
		if matches!(cmd, "references" | "taint") {
			let before = view == "definitions";
			obj.entry("at").or_insert(json!(if before { "before" } else { "after" }));
		}
		for (key, v) in obj.iter_mut() {
			let input = batch && cmd != "schema" && key == "input";
			if (!input && !shape.allows(cmd, &view, key)) || batch && in_set("symbol_source symbol_map so prefer_atr", key) {
				return Err(error::unknown(cmd, &view, key, false, &shape));
			}
			*v = normalized(cmd, key, v.take(), !batch)?;
		}
		if let Some(fields) = obj.get("fields").and_then(Value::as_array) {
			for field in fields.iter().filter_map(Value::as_str) {
				if !in_set(shape.keys, field) && !in_set(shape.fields, field) {
					return Err(error::unknown(cmd, &view, field, true, &shape));
				}
			}
		}
		if cmd == "memory" {
			memory::normalize(obj)?;
		}
		if cmd == "diff" && obj.contains_key("other") {
			if obj.contains_key("use_other") {
				return Err(invalid("Specify either other or use_other"));
			}
			obj.insert("use_other".into(), json!(true));
		}
		if obj.contains_key("address") && in_set(shape.options, "address_mode") {
			obj.entry("address_mode").or_insert(json!("auto"));
		}
		if cmd == "strings" && obj.contains_key("call") {
			obj.entry("scope").or_insert(json!("subtree"));
		}
		if cmd == "calls" && obj.get("sort_by").is_some_and(|s| s != "start") {
			obj.entry("direction").or_insert(json!("desc"));
		}
		let mut scope = args.clone();
		scope.as_object_mut().unwrap().retain(|k, _| {
			!(in_set("format page_size max_bytes cursor timeout_ms input so other symbol_source symbol_map metrics progress prefer_atr", k)
				|| cmd == "notes" && writes && in_set("text name", k)
				|| cmd == "search" && k == "scan_steps")
		});
		let key = Self::filter_key(cmd, &scope)?;
		let limit = args["page_size"].as_u64().unwrap_or(100) as usize;
		let max_bytes = args["max_bytes"].as_u64().unwrap_or(1048576) as usize;
		let deadline = args["timeout_ms"]
			.as_u64()
			.map(|ms| Instant::now() + Duration::from_millis(ms));
		let q = Self {
			started: Instant::now(),
			metrics: args["metrics"] == true,
			row_time: Default::default(),
			cmd: cmd.into(),
			args,
			id,
			scope,
			shape,
			deadline,
			pos: Value::Null,
			limit,
			max_bytes,
			key,
		};
		q.validate()?;
		Ok(q)
	}

	fn validate(&self) -> Result<()> {
		let has = |fields: &str| {
			fields
				.split_ascii_whitespace()
				.any(|name| self.args.get(name).is_some())
		};
		let cmd = self.cmd.as_str();
		let view = self.s(selector(cmd)).unwrap_or("");
		for name in spec::required(cmd, view).split_ascii_whitespace() {
			if !has(name) {
				return Err(invalid(format!("Missing --{}", name.replace('_', "-"))).details(json!({"field":name})));
			}
		}
		if has("address_mode") && !has("address") {
			return Err(invalid("--address-mode requires --address"));
		}
		if has("expand") && !has("group_by") {
			return Err(invalid("--expand requires --group-by"));
		}
		if cmd == "search" {
			if has("numeric_source") && (!has("equals") || has("reg")) {
				return Err(invalid("--numeric-source requires --equals without --reg"));
			}
			if !has("reg") && (has("changed changed_to") || view == "accesses" && has("equals")) {
				return Err(invalid("Use --reg for this condition or --view steps --equals for a global number"));
			}
		}
		if let (Some(min), Some(max)) = (self.n("min_depth"), self.n("max_depth")) && min > max {
			return Err(invalid("--min-depth must not exceed --max-depth"));
		}
		if cmd == "taint" {
			if has("reg") == has("address") || has("address") != has("length") || has("address") && has("width") {
				return Err(invalid("Select --reg [--width 4|8] or --address with --length"));
			}
			if !matches!(self.n("width"), None | Some(4 | 8)) {
				return Err(invalid("Register width must be 4 or 8 bytes"));
			}
			if let (Some(addr), Some(len)) = (self.u("address"), self.u("length"))
				&& (len > 65536 || addr.checked_add(len - 1).is_none()) {
				return Err(error("OUT_OF_RANGE", "Expected a valid range of 1 to 65536 bytes"));
			}
		}
		if cmd == "notes" && matches!(view, "annotate" | "rename") {
			let key = if view == "rename" { "name" } else { "text" };
			if self.flag("clear") == has(key) || self.s(key).is_some_and(|s| s.trim().is_empty()) {
				return Err(invalid(format!("Specify --{key} with a nonblank value or --clear")));
			}
		}
		if has("address_mode") && self.fold_address() && let (Some(start), Some(length)) = (self.u("address"), self.u("length"))
			&& length - 1 > cortex_core::engine::memory::address::MASK - start {
			return Err(error("OUT_OF_RANGE", "Address range crosses a top-byte boundary. Use --address-mode exact for raw addresses"));
		}
		if has("exact") && !has("text") {
			return Err(invalid("--exact requires --text"));
		}
		if cmd == "session" && view == "close" && self.id.is_null() {
			return Err(invalid("Closing a session requires batch"));
		}
		if has("scope") && !has("call left_call right_call") {
			return Err(invalid("--scope requires a call selection"));
		}
		if has("text_offset text_length")
			&& !self.args["fields"]
				.as_array()
				.is_some_and(|a| a.contains(&json!(self.text_field()))) {
			return Err(invalid("A text slice requires --fields with its text field"));
		}
		if cmd == "schema" && has("part") && !has("command") {
			return Err(invalid("--part requires --command"));
		}
		if cmd == "split" && has("start end") && has("max_input_steps") {
			return Err(invalid("A step range conflicts with --max-input-steps"));
		}
		if cmd == "index" && (self.flag("accelerate") == has("out") || self.flag("accelerate") && has("so")) {
			return Err(invalid("Use --out PATH [--so PATH] or --accelerate alone"));
		}
		if cmd == "calls" && matches!(view, "node" | "ancestors") && has("call") == has("step") {
			return Err(invalid("Select exactly one of --call and --step"));
		}
		if cmd == "diff"
			&& (has("left_call") && has("left_start left_end") || has("right_call") && has("right_start right_end")) {
			return Err(invalid("A comparison side accepts either a call or a step range"));
		}
		if cmd == "decode"
			&& (has("before after") && !has("step")
				|| has("step") && has("steps")
				|| has("step steps") && has("direction inv call start end")) {
			return Err(invalid("Invalid step window or conflicting step selections"));
		}
		if has("start") && has("end") && self.u("start") > self.u("end") {
			return Err(error("OUT_OF_RANGE", "--start must not exceed the exclusive --end")
				.details(json!({"start":self.args["start"],"end":self.args["end"]})));
		}
		Ok(())
	}

	fn filter_key(cmd: &str, scope: &Value) -> Result<String> {
		let mut filter = scope.clone();
		filter.as_object_mut().unwrap().retain(|k, _| !in_set("fields detail text_offset text_length encoding output", k));
		Ok(context::digest(&serde_json::to_vec(&(cmd, filter))?))
	}

	pub fn select_threads(&mut self, ctx: &Context) -> Result<()> {
		let view = self.s(selector(&self.cmd)).unwrap_or("");
		let fields = spec::selection(&self.cmd, view);
		let conditional = in_set(self.shape.options, "tid")
			&& ["inv", "call", "descendant_of", "step", "steps", "start", "end"].iter().any(|k| self.args.get(k).is_some());
		let fields = if fields.is_empty() && conditional { "tid" } else { fields };
		if self.cmd == "notes" && ctx.is_ktr() {
			return Ok(());
		}
		let mut changed = false;
		for field in fields.split_ascii_whitespace() {
			if self.n(field).is_some() {
				continue;
			}
			let input = if field == "right_tid" { ctx.right(self)? } else { ctx };
			let tids = if self.cmd == "split" {
				physical::thread_choices(input.ktr()?, self)?
			} else {
				input.index()?.status().threads.into_iter().map(|t| t.tid).collect()
			};
			self.check()?;
			let [tid] = tids.as_slice() else {
				return Err(invalid(format!("Specify --{} unless the input has exactly one logical thread", field.replace('_', "-")))
					.details(json!({"field":field,"thread_ids":&tids[..tids.len().min(32)]})));
			};
			self.args[field] = json!(tid);
			self.scope[field] = json!(tid);
			changed = true;
		}
		if changed {
			self.key = Self::filter_key(&self.cmd, &self.scope)?;
		}
		Ok(())
	}

	pub fn fold_address(&self) -> bool {
		self.s("address_mode") != Some("exact")
			&& self.u("address").is_some_and(|addr| cortex_core::engine::memory::address::tag(addr) == 0)
	}

	pub fn text_field(&self) -> &'static str {
		match self.view("") {
			"maps" => "path",
			"marks" => "note",
			"dynamic" | "summary" | "static" => "text",
			_ => "name",
		}
	}

	pub fn s(&self, key: &str) -> Option<&str> {
		self.args[key].as_str()
	}
	pub fn u(&self, key: &str) -> Option<u64> {
		number(&self.args[key])
	}
	pub fn n(&self, key: &str) -> Option<u32> {
		u32::try_from(self.u(key)?).ok()
	}
	pub fn flag(&self, key: &str) -> bool {
		self.args[key] == true
	}
	pub fn view<'a>(&'a self, default: &'a str) -> &'a str {
		self.s("view").unwrap_or(default)
	}
	pub fn output(&self) -> &str {
		self.s("output").unwrap_or("full")
	}
	pub fn desc(&self) -> bool {
		self.s("direction") == Some("desc")
	}
	pub fn wants(&self, key: &str) -> bool {
		self.args["fields"]
			.as_array()
			.is_none_or(|fields| fields.iter().any(|v| v == key))
	}

	pub fn prepare_memory(&self, index: &TraceIndex, tid: u32) -> Result<()> {
		let result = index.prepare_memory_index(tid, || self.check().is_err());
		self.check()?;
		Ok(result?)
	}

	pub fn check(&self) -> Result<()> {
		cancel::check(self.deadline)
	}
}
