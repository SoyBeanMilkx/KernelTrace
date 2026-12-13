mod cfg;
mod diff;
mod stats;

use super::*;
use cortex_core::model::CallNode;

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

fn node(index: &TraceIndex, tid: u32, id: u32) -> Result<&CallNode> {
	index
		.nodes(tid)?
		.get(id as usize)
		.ok_or_else(|| error("NOT_FOUND", "Unknown call").details(json!({"tid":tid,"call_id":id})))
}

fn length(index: &TraceIndex, tid: u32) -> Result<u64> {
	index
		.status()
		.threads
		.into_iter()
		.find(|t| t.tid == tid)
		.map(|t| t.step_count)
		.ok_or_else(|| error("NOT_FOUND", "Unknown thread").details(json!({"tid":tid})))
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

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	if q.cmd == "diff" && q.s("mode").unwrap_or("path") == "path" {
		return diff::path(ctx, q);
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
