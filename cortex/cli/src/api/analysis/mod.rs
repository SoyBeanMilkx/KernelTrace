mod branch;
mod cfg;
mod diff;
mod references;
mod stats;
mod taint;

use super::*;
use logical::{anchor, length, node};
pub(super) use taint::TaintScan;

type Render = dyn Fn(&TraceIndex, usize) -> Result<Value>;

pub(super) struct Cache {
	key: String,
	data: Value,
	scope: Value,
	warnings: Vec<Value>,
	count: usize,
	render: Box<Render>,
}

impl Cache {
	fn new(
		q: &Query,
		data: Value,
		count: usize,
		render: impl Fn(&TraceIndex, usize) -> Result<Value> + 'static,
	) -> Self {
		Self { key: q.key.clone(), data, scope: json!({}), warnings: Vec::new(), count, render: Box::new(render) }
	}
}

fn interval(tid: u32, steps: u64, start: Option<u64>, end: Option<u64>, nonempty: bool) -> Result<[u64; 2]> {
	let start = start.unwrap_or(0);
	let end = end.unwrap_or(steps);
	if start > end || end > steps || nonempty && start == end {
		return Err(error("OUT_OF_RANGE", "Invalid step range").details(json!({
			"tid":tid, "start":start.to_string(), "end":end.to_string(), "steps":steps.to_string()
		})));
	}
	Ok([start, end])
}

fn checked<T>(q: &Query, result: std::result::Result<T, cortex_core::CortexError>) -> Result<T> {
	q.check()?;
	Ok(result?)
}

fn pc(address: &str) -> Result<String> {
	u64::from_str_radix(address.trim_start_matches("0x"), 16).map(hex)
		.map_err(|_| error("CORRUPT_INPUT", "Invalid instruction address"))
}

pub(super) use cortex_core::engine::taint::STOP_CODES;

pub(super) fn stop(step: Option<u64>, reason: &'static str) -> Value {
	let mut value = json!(cortex_core::engine::taint::Stop::new(step, reason));
	value["step"] = json!(step.map(|n| n.to_string()));
	value
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	match q.cmd.as_str() {
		"taint" => return taint::run(ctx, q),
		"references" => return references::run(ctx.index()?, q),
		"decode" => return branch::run(ctx.index()?, q),
		"diff" if q.s("mode") == Some("path") => return diff::path(ctx, q),
		_ => {}
	}
	let mut cache = ctx.analysis_cache.borrow_mut();
	if cache.as_ref().is_none_or(|c| c.key != q.key) {
		*cache = None;
		let result = match q.cmd.as_str() {
			"cfg" => cfg::build(ctx.index()?, q)?,
			"stats" => stats::build(ctx.index()?, q)?,
			"diff" => diff::profile(ctx, q)?,
			_ => return Err(invalid("Unknown analysis command")),
		};
		q.check()?;
		*cache = Some(result);
	}
	let result = cache.as_ref().unwrap();
	let mut page = Page::new(result.data.clone());
	page.scope = result.scope.clone();
	page.warnings = result.warnings.clone();
	let index = ctx.index()?;
	page.list(q, result.count, |i| (result.render)(index, i))?;
	Ok(page)
}
