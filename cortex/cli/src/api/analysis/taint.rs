use super::*;
use cortex_core::engine::taint::{Batch, Counts, Node, Request, Scan, Seed, Stop};

const SCAN_BUDGET: u64 = 262144;

pub(in crate::api) struct TaintScan {
	key: String,
	scan: Scan,
	batch: Batch,
	before: Counts,
	start: u64,
}

impl TaintScan {
	fn advance(&mut self, index: &TraceIndex, q: &Query) -> Result<()> {
		self.before = self.batch.summary;
		self.start += self.batch.scanned;
		self.batch = checked(q, self.scan.advance(index))?;
		Ok(())
	}
}

fn summary(counts: Counts, end: Option<&Stop>) -> Value {
	let status = match end {
		None => "partial",
		Some(stop) if stop.complete => "complete",
		Some(_) => "interrupted",
	};
	json!({
		"nodes":counts.nodes.to_string(), "edges":counts.edges.to_string(), "groups":counts.groups.to_string(),
		"min_step":counts.min_step.map(|n| n.to_string()), "max_step":counts.max_step.map(|n| n.to_string()),
		"status":status
	})
}

fn export(ctx: &Context, q: &Query, request: Request) -> Result<Page> {
	let (path, _) = physical::target(q, "out")?;
	let (file, result) = checked(q, ctx.index()?.stage_slice(path, request, || q.check().is_err(), |_| {}))?;
	let page = Page::new(json!({
		"out":path, "format":"cortex.dynamic-data-slice", "version":1,
		"nodes":result.progress.nodes.to_string(), "scanned":result.progress.scanned.to_string(),
		"stop":stop(result.stop.step, result.stop.reason), "summary":summary(result.dependencies, Some(&result.stop))
	}));
	q.preflight(ctx, &page)?;
	file.persist_noclobber(path).map_err(|e| e.error)?;
	Ok(page)
}

fn request(index: &TraceIndex, q: &Query) -> Result<Request> {
	let (tid, step) = anchor(index, q)?;
	let seed = if let Some(name) = q.s("reg") {
		Seed::Register { register: query::register(name)? as u8, width: q.n("width").unwrap_or(8) as u8 }
	} else {
		Seed::Memory { address: q.s("address").unwrap().into(), length: q.n("length").unwrap() }
	};
	let forward = q.s("direction").unwrap_or(q.view("")) == "forward";
	Ok(Request { tid, step, forward, after: q.s("at") == Some("after"), seed })
}

fn item(q: &Query, tid: u32, node: &Node) -> Result<Value> {
	let mut row = json!({
		"tid":tid, "step":node.step.to_string(), "pc":pc(&node.pc)?, "instruction":node.instruction,
		"function":node.function, "call_id":node.call_id, "kind":"node", "group_step":node.group_step.to_string()
	});
	if q.wants("edges") {
		let edges = node.edges.iter().map(|edge| {
			let via = edge.via.iter().map(|v| v.map(|s| s.to_string())).collect::<Vec<_>>();
			json!({"from":edge.from, "to":edge.to, "relation":edge.relation, "via":via})
		});
		row["edges"] = Value::Array(edges.collect());
	}
	Ok(row)
}

struct Group {
	step: u64,
	group_step: u64,
	call_id: u32,
	function: String,
	counts: Counts,
}

impl Group {
	fn new(node: &Node) -> Self {
		Self {
			step: node.step,
			group_step: node.group_step,
			call_id: node.call_id,
			function: node.function.clone(),
			counts: Counts::default(),
		}
	}

	fn row(self, tid: u32) -> Value {
		json!({
			"tid":tid, "kind":"group", "step":self.step.to_string(), "group_step":self.group_step.to_string(),
			"call_id":self.call_id, "function":self.function, "node_count":self.counts.nodes.to_string(),
			"edge_count":self.counts.edges.to_string(), "min_step":self.counts.min_step.map(|n| n.to_string()),
			"max_step":self.counts.max_step.map(|n| n.to_string())
		})
	}
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.index()?;
	let request = request(index, q)?;
	let tid = request.tid;
	if q.view("") == "slice" {
		return export(ctx, q, request);
	}
	let bad = || error("INVALID_CURSOR", "Invalid taint scan position");
	let (start, mut offset) = if q.pos.is_null() {
		(0, 0)
	} else {
		serde_json::from_value::<(u64, usize)>(q.pos.clone()).map_err(|_| bad())?
	};
	let mut state = match ctx.taint.take() {
		Some(state) if state.key == q.key && state.start <= start => state,
		_ => {
			let mut scan = Scan::new(index, request)?;
			let batch = checked(q, scan.advance(index))?;
			TaintScan { key: q.key.clone(), scan, batch, start: 0, before: Counts::default() }
		}
	};
	while state.start < start && state.batch.stop.is_none() {
		state.advance(index, q)?;
	}
	if state.start != start || offset > state.batch.nodes.len() {
		return Err(bad());
	}
	let counted = if offset == 0 { start } else { start + state.batch.scanned };
	let grouped = q.s("group_by") == Some("call");
	let expand = q.u("expand");
	let mut pending: Option<Group> = None;
	let mut totals = state.before;
	for node in &state.batch.nodes[..offset] {
		totals.add(node);
	}
	let unit = if grouped { "groups" } else { "nodes" };
	let mut page = Page::new(json!({"unit":unit, "stop":null, "summary":summary(totals, None)}));
	loop {
		let batch = &state.batch;
		page.scanned = Some(state.start + batch.scanned - counted);
		for (i, node) in batch.nodes.iter().enumerate().skip(offset) {
			if let Some(group) = pending.take_if(|g| g.group_step != node.group_step) {
				if i == 0 {
					page.scanned = Some(state.start - counted);
				}
				page.data["summary"] = summary(totals, None);
				if !page.push(q, group.row(tid), json!([state.start, i])) {
					ctx.taint.replace(Some(state));
					return Ok(page);
				}
				page.scanned = Some(state.start + batch.scanned - counted);
			}
			totals.add(node);
			if grouped && expand != Some(node.group_step) {
				pending.get_or_insert_with(|| Group::new(node)).counts.add(node);
				continue;
			}
			page.data["summary"] = summary(totals, None);
			if !page.push(q, item(q, tid, node)?, json!([state.start, i + 1])) {
				if i + 1 < batch.nodes.len() || batch.stop.is_none() {
					ctx.taint.replace(Some(state));
					return Ok(page);
				}
				page.next = None;
			}
		}
		if batch.stop.is_some() || state.start + batch.scanned - start >= SCAN_BUDGET {
			let next = json!([state.start + batch.scanned, 0]);
			if let Some(group) = pending {
				page.data["summary"] = summary(totals, None);
				page.push(q, group.row(tid), next.clone());
			}
			if let Some(end) = &batch.stop {
				page.data["summary"] = summary(totals, Some(end));
				page.data["stop"] = stop(end.step, end.reason);
				page.next = None;
			} else {
				page.next = Some(next);
				page.reason = "scan_budget";
				ctx.taint.replace(Some(state));
			}
			return Ok(page);
		}
		offset = 0;
		state.advance(index, q)?;
	}
}
