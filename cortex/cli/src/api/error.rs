use super::*;

pub(super) type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, serde::Serialize)]
pub(super) struct Error {
	pub code: &'static str,
	message: String,
	retryable: bool,
	details: Value,
}

impl Error {
	pub fn details(mut self, value: Value) -> Self {
		self.details = value;
		self
	}

	pub fn exit(&self) -> i32 {
		match self.code {
			"INVALID_ARGUMENT" | "UNSUPPORTED_API" | "INVALID_REQUEST" | "ITEM_TOO_LARGE" | "RESPONSE_TOO_LARGE" => 2,
			"INVALID_CURSOR" | "STALE_CURSOR" | "SOURCE_CHANGED" => 4,
			"IO_ERROR" | "OUTPUT_EXISTS" | "RESOURCE_EXHAUSTED" => 5,
			"CANCELLED" | "TIMEOUT" => 6,
			"BATCH_PARTIAL" => 7,
			"INTERNAL_ERROR" => 8,
			_ => 3,
		}
	}
}

pub(super) fn error(code: &'static str, msg: impl ToString) -> Error {
	Error {
		code,
		message: msg.to_string().chars().take(512).collect(),
		retryable: matches!(code, "TIMEOUT" | "CANCELLED" | "RESOURCE_EXHAUSTED"),
		details: json!({}),
	}
}

pub(super) fn choice(field: &str, supplied: &str, options: &str) -> Error {
	let allowed = options.split_ascii_whitespace().collect::<Vec<_>>();
	invalid(format!("Invalid --{} '{}'. Choose {}", field.replace('_', "-"), supplied, allowed.join(", ")))
		.details(json!({"field":field,"allowed":allowed}))
}

fn distance(a: &str, b: &str) -> usize {
	let mut costs: Vec<_> = (0..=b.len()).collect();
	for (i, x) in a.bytes().enumerate() {
		let mut prev = costs[0];
		costs[0] = i + 1;
		for (j, y) in b.bytes().enumerate() {
			let next = (prev + usize::from(x != y)).min(costs[j].min(costs[j + 1]) + 1);
			prev = std::mem::replace(&mut costs[j + 1], next);
		}
	}
	costs[b.len()]
}

pub(super) fn unknown(cmd: &str, view: &str, key: &str, fields: bool, shape: &spec::Shape) -> Error {
	let set = if fields {
		format!("{} {}", shape.keys, shape.fields)
	} else {
		format!("{} {} {}", shape.options, spec::COMMON, spec::selector(cmd))
	};
	let allowed: Vec<_> = set.split_ascii_whitespace()
		.filter(|s| fields || shape.allows(cmd, view, s))
		.collect();
	let closest = allowed.iter().filter(|s| s.len().abs_diff(key.len()) <= 2)
		.map(|s| (distance(key, s), *s)).filter(|(d, _)| *d <= 2).min().map(|(_, s)| s);
	let display = |s: &str| if fields { s.to_owned() } else { format!("--{}", s.replace('_', "-")) };
	let hint = closest.map(|s| format!(" Did you mean {}?", display(s)))
		.unwrap_or_else(|| format!(" See cortex --api 1 {cmd} --help."));
	let what = if fields { "field" } else { "option" };
	invalid(format!("Unknown {what} {} for {cmd} {view}.{hint}", display(key)))
		.details(json!({"field":key,"view":view,"suggestion":closest,"allowed":allowed}))
}

pub(super) fn invalid(msg: impl ToString) -> Error {
	error("INVALID_ARGUMENT", msg)
}

impl From<std::io::Error> for Error {
	fn from(e: std::io::Error) -> Self {
		use std::io::ErrorKind::*;
		let code = match e.kind() {
			AlreadyExists => "OUTPUT_EXISTS",
			NotFound => "NOT_FOUND",
			InvalidData | UnexpectedEof => "CORRUPT_INPUT",
			OutOfMemory | StorageFull => "RESOURCE_EXHAUSTED",
			Interrupted => "CANCELLED",
			_ => "IO_ERROR",
		};
		error(code, e)
	}
}

impl From<cortex_core::CortexError> for Error {
	fn from(e: cortex_core::CortexError) -> Self {
		use cortex_core::CortexError::*;
		match e {
			Io(err) => err.into(),
			InvalidFormat(msg) => error("CORRUPT_INPUT", msg),
			UnsupportedFormat(msg) => error("UNSUPPORTED_FORMAT", msg),
			InvalidArg(msg) if msg.starts_with("Unknown") => error("NOT_FOUND", msg),
			InvalidArg(msg) => invalid(msg),
		}
	}
}

impl From<serde_json::Error> for Error {
	fn from(e: serde_json::Error) -> Self {
		error("INVALID_REQUEST", e)
	}
}
