mod accelerator;
mod analysis;
mod cancel;
mod catalog;
mod check;
mod context;
mod error;
mod help;
mod logical;
mod page;
mod physical;
mod query;
mod schema;
mod session;
mod spec;

use context::Context;
use cortex_core::KtrFile;
use cortex_core::engine::index::TraceIndex;
use error::{Error, Result, error, invalid};
use page::Page;
use query::Query;
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

fn hex(v: u64) -> String {
	format!("0x{v:016x}")
}
fn word(v: u32) -> String {
	format!("0x{v:08x}")
}

fn execute(ctx: Option<&Context>, q: &Query) -> Result<Page> {
	q.check()?;
	if q.cmd == "schema" {
		return schema::run(q);
	}
	let ctx = ctx.ok_or_else(|| invalid("Input file required"))?;
	if !ctx.so.is_empty() {
		ctx.images()?;
	}
	if q.cmd == "decode" && q.view("") == "bytes" {
		if !ctx.is_ktr() && ctx.path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("atr")) {
			let _ = ctx.reader();
		}
		return physical::run(ctx, q);
	}
	if q.cmd == "session" {
		return session::run(ctx, q);
	}
	if q.cmd == "check" {
		return check::run(ctx, q);
	}
	ctx.reader()?;
	if let Some(page) = accelerator::lookup(ctx, q)? {
		return Ok(page);
	}
	match (q.cmd.as_str(), q.view("")) {
		("index", _) if q.flag("accelerate") => accelerator::build(ctx, q),
		("info", "sections") | ("decode", "raw") | ("index" | "split", _) => physical::run(ctx, q),
		("info" | "strings" | "notes", _) => catalog::run(ctx, q),
		("cfg" | "stats" | "diff" | "taint" | "references", _) | ("decode", "branch") => analysis::run(ctx, q),
		_ => logical::run(ctx, q),
	}
}

fn stream(ctx: Option<&Context>, q: &mut Query, out: &mut dyn Write) -> Result<()> {
	let ctx = ctx.filter(|_| q.cmd != "schema");
	for input in ctx.into_iter().chain(ctx.and_then(|c| c.other.as_deref())) {
		input.deadline.set(q.deadline);
		input.progress.replace(q.flag("progress").then(|| q.id.clone()));
		input.load_time.set(std::time::Duration::ZERO);
	}
	let mut timing = q.metrics.then(|| session::Timing::begin(ctx, q));
	let closing = q.cmd == "session" && q.view("") == "close";
	if let Some(ctx) = ctx.filter(|_| !closing) {
		ctx.check()?;
		if q.cmd == "diff" {
			ctx.right(q)?;
		}
		q.select_threads(ctx)?;
	}
	if let Some(ctx) = ctx
		&& q.s("cursor").is_some() {
		if q.view("") != "bytes" {
			ctx.reader()?;
			if q.flag("use_other")
				&& let Some(other) = &ctx.other {
				other.reader()?;
			}
		}
		q.restore(&ctx.signature(q))?;
	}
	loop {
		let page = execute(ctx, q)?;
		if !closing && !spec::writes(&q.cmd, q.view("")) {
			q.check()?;
			if let Some(ctx) = ctx {
				ctx.check()?;
			}
		}
		let started = q.metrics.then(std::time::Instant::now);
		let (buf, next) = page.finish(q, ctx)?;
		let encoded = started.map(|start| start.elapsed());
		out.write_all(&buf)?;
		out.flush()?;
		if let (Some(timer), Some(start), Some(encode)) = (&mut timing, started, encoded) {
			timer.report(ctx, q, buf.len(), encode, start.elapsed().saturating_sub(encode));
		}
		let Some(pos) = next.filter(|_| q.s("format") == Some("jsonl")) else {
			return Ok(());
		};
		if q.pos == pos {
			return Err(error("INTERNAL_ERROR", "Page did not advance"));
		}
		q.pos = pos;
	}
}

fn failure(
	out: &mut dyn Write,
	cmd: Option<&str>,
	id: &Value,
	ctx: Option<&Context>,
	q: Option<&Query>,
	err: Error,
) -> i32 {
	let mut response = json!({
		"schema_version":1, "command":cmd, "id":id, "ok":false,
		"source":ctx.map(Context::source), "scope":q.map(|q|&q.scope), "data":null, "items":[],
		"page":null, "warnings":[], "error":err
	});
	let budget = q.map_or(1048576, |q| q.max_bytes);
	for (part, key) in [("scope", ""), ("error", "details"), ("command", "")] {
		if response.to_string().len() < budget {
			break;
		}
		if key.is_empty() {
			response[part] = Value::Null;
		} else {
			response[part][key] = json!({});
		}
	}
	if writeln!(out, "{response}").and_then(|_| out.flush()).is_err() {
		return 5;
	}
	err.exit()
}

fn open_input(path: PathBuf, q: &Query) -> Result<Context> {
	let so = q.args["so"]
		.as_array()
		.into_iter()
		.flatten()
		.filter_map(Value::as_str)
		.map(PathBuf::from)
		.collect();
	let ctx = Context::open(
		path,
		so,
		q.s("other").map(PathBuf::from),
		q.s("symbol_source").map(PathBuf::from),
		q.s("symbol_map").map(PathBuf::from),
	)?;
	if q.flag("prefer_atr") {
		ctx.prefer_archive();
	}
	if q.cmd == "batch" {
		ctx.reader()?;
		ctx.images()?;
		if let Some(other) = &ctx.other {
			other.reader()?;
		}
	}
	Ok(ctx)
}

fn batch_request(ctx: &mut Context, recent: &mut Option<Box<Context>>, q: &mut Query, out: &mut dyn Write) -> Result<()> {
	if let Some(path) = q.s("input").map(Path::new)
		&& path != ctx.path && !same_file::is_same_file(path, &ctx.path).unwrap_or(false) {
		return Err(error("SOURCE_MISMATCH", "args.input differs from the bound batch input"));
	}
	let Some(path) = q.s("other").map(Path::new) else {
		return stream(Some(ctx), q, out);
	};
	if let Some(bound) = &ctx.other {
		if !same_file::is_same_file(path, &bound.path)? {
			return Err(error("SOURCE_MISMATCH", "The diff path differs from the session --other"));
		}
		return stream(Some(ctx), q, out);
	}
	if recent.as_ref().is_none_or(|v| v.path != path && !same_file::is_same_file(&v.path, path).unwrap_or(false)) {
		let right = Context::open(path.to_owned(), Vec::new(), None, None, None)?;
		right.reader()?;
		*recent = Some(Box::new(right));
		ctx.analysis_cache.get_mut().take();
	}
	ctx.other = recent.take();
	let result = stream(Some(ctx), q, out);
	*recent = ctx.other.take();
	result
}

fn batch(context: &mut Option<Context>, options: &Query, out: &mut dyn Write) -> Result<i32> {
	const MAX: usize = 1 << 20;
	const BOM: &[u8] = b"\xef\xbb\xbf";
	let mut input = io::stdin().lock();
	let mut line = Vec::new();
	let mut status = 0;
	let mut recent = None;
	loop {
		cancel::reset();
		line.clear();
		let cap = MAX + BOM.len() + 2;
		if input.by_ref().take(cap as u64).read_until(b'\n', &mut line)? == 0 {
			break;
		}
		let overflow = line.len() == cap && !line.ends_with(b"\n");
		if overflow {
			input.skip_until(b'\n')?;
		}
		if line.ends_with(b"\n") {
			line.pop();
		}
		if line.ends_with(b"\r") {
			line.pop();
		}
		let trimmed = line.trim_ascii_start();
		let body = trimmed.strip_prefix(BOM).unwrap_or(trimmed);
		let size = line.len() - (trimmed.len() - body.len());
		if !overflow && size <= MAX && body.trim_ascii().is_empty() {
			continue;
		}
		let value = if !overflow && size <= MAX {
			serde_json::from_slice::<Value>(body).ok()
		} else {
			None
		};
		let req = value.as_ref().unwrap_or(&Value::Null);
		let id = req["id"].as_str().filter(|s| (1..=128).contains(&s.len()));
		let cmd = req["command"].as_str().filter(|s| s.len() <= 64);
		let mut query = None;
		let result = (|| {
			let bad = || error("INVALID_REQUEST", "Expected one JSON object with id, command and args");
			if req.as_object().is_none_or(|o| o.len() != 3) || !req["args"].is_object() {
				return Err(bad());
			}
			let q = query.insert(Query::new(cmd.ok_or_else(bad)?, req["args"].clone(), json!(id.ok_or_else(bad)?))?);
			if q.cmd == "schema" {
				return stream(None, q, out);
			}
			q.metrics |= options.flag("metrics");
			if options.flag("progress") {
				q.args["progress"] = json!(true);
			}
			if q.cmd == "session" && q.view("") == "close" {
				let ctx = context.as_mut().ok_or_else(|| error("SOURCE_REQUIRED", "No open session"))?;
				batch_request(ctx, &mut recent, q, out)?;
				*context = None;
				recent = None;
				return Ok(());
			}
			if let Some(ctx) = context {
				return batch_request(ctx, &mut recent, q, out);
			}
			let path = q.s("input").ok_or_else(|| error("SOURCE_REQUIRED", "Provide the batch input on startup or in args.input"))?;
			let mut ctx = open_input(PathBuf::from(path), options)?;
			batch_request(&mut ctx, &mut recent, q, out)?;
			*context = Some(ctx);
			Ok(())
		})();
		if let Err(e) = result {
			if failure(out, cmd, &json!(id), context.as_ref(), query.as_ref(), e) == 5 && out.flush().is_err() {
				return Ok(5);
			}
			status = 7;
		}
	}
	Ok(status)
}

pub(super) fn run(args: &[String]) -> i32 {
	cancel::install();
	let mut out = io::stdout().lock();
	let cmd = args.get(1).map(String::as_str);
	let mut query = None;
	let mut context = None;
	let result = (|| {
		if args.first().map(String::as_str) != Some("1") {
			return Err(error("UNSUPPORTED_API", "Expected --api 1"));
		}
		let cmd = cmd.ok_or_else(|| invalid("Expected a command. Use cortex --api 1 schema"))?;
		if matches!(cmd, "--help" | "-h") {
			return help::run(None, &mut out);
		}
		if args[2..].iter().any(|s| s == "--help") || args.get(2).is_some_and(|s| s == "-h") {
			return help::run(Some(cmd), &mut out);
		}
		let (path, options) = query::parse(cmd, &args[2..])?;
		let q = query.insert(Query::new(cmd, options, Value::Null)?);
		if let Some(path) = path {
			context = Some(open_input(path, q)?);
		}
		if cmd == "batch" {
			return batch(&mut context, q, &mut out);
		}
		stream(context.as_ref(), q, &mut out)?;
		Ok(0)
	})();
	result.unwrap_or_else(|e| failure(&mut out, cmd, &Value::Null, context.as_ref(), query.as_ref(), e))
}
