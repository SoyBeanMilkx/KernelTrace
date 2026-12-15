use super::*;

fn subtree_end(nodes: &[CallNode], node: &CallNode) -> usize {
	nodes.partition_point(|n| n.start_step <= node.end_step)
}

fn selected(node: &CallNode, r: Window) -> u64 {
	(node.end_step + 1).min(r.end).saturating_sub(node.body_start().max(r.start))
}

fn render(index: &TraceIndex, q: &Query, nodes: &[CallNode], call: &CallNode, r: Window) -> Result<Value> {
	let total = selected(call, r);
	let clipped = total != call.total_steps;
	let mut own = if clipped { total } else { call.self_steps };
	let mut children = 0u64;
	if q.wants("child_count") || clipped && q.wants("selected_self_steps") {
		let mut i = call.id as usize + 1;
		while let Some(child) = nodes.get(i).filter(|n| n.parent_id == Some(call.id)) {
			if children.is_multiple_of(4096) {
				q.check()?;
			}
			children += 1;
			if clipped {
				own = own.saturating_sub(selected(child, r));
			}
			i = subtree_end(nodes, child).max(i + 1);
		}
	}
	let status = if call.is_external {
		"external"
	} else if call.return_step.is_some() {
		"confirmed"
	} else if call.total_steps == 0 && call.ret_val.is_none() {
		"unknown"
	} else {
		"unconfirmed"
	};
	Ok(json!({
		"tid":call.tid,"call_id":call.id,"parent_id":call.parent_id,"invocation_id":call.invocation_id,
		"depth":call.depth,"external":call.is_external,"child_count":children.to_string(),
		"target_va":hex(call.target_va),"module":call.module,"target_offset":call.target_offset.map(hex),
		"name":call.name,"alias":index.alias(call),
		"callsite_step":call.parent_id.map(|_| call.start_step.to_string()),
		"body_start":call.body_start().to_string(),"body_end":(call.end_step + 1).to_string(),
		"return_step":call.return_step.map(|s| s.to_string()),"self_steps":call.self_steps.to_string(),
		"total_steps":call.total_steps.to_string(),"selected_self_steps":own.to_string(),
		"selected_total_steps":total.to_string(),"clipped":clipped,
		"args":q.wants("args").then(|| index.call_arguments(call)).transpose()?.map(|regs| regs.map(hex)),
		"ret_val":call.ret_val.map(hex),"return_status":status,
		"body_confidence":call.body_confidence()
	}))
}

fn relation(index: &TraceIndex, q: &Query, r: Window, mut page: Page) -> Result<Page> {
	let id = match (q.n("call"), q.u("step")) {
		(Some(id), None) => id,
		(None, Some(step)) => {
			check_step(r.tid, step, r.count, None)?;
			let rows = index.step_block(r.tid, step as usize / TRACE_PAGE_SIZE, false, false)?;
			rows.get(step as usize % TRACE_PAGE_SIZE)
				.ok_or_else(|| error("CORRUPT_INPUT", "Missing indexed step"))?
				.call_id
		}
		_ => return Err(invalid("Select exactly one of --call or --step")),
	};
	let nodes = index.nodes(r.tid)?;
	let call = node(index, r.tid, id)?;
	let view = q.view("node");
	if view == "children" {
		let mut i = q.pos.as_u64().map_or(id as usize + 1, |v| v as usize);
		while let Some(child) = nodes.get(i).filter(|c| c.parent_id == Some(id)) {
			q.check()?;
			let next = subtree_end(nodes, child).max(i + 1);
			if !page.push(q, render(index, q, nodes, child, r)?, json!(next)) {
				if nodes.get(next).is_none_or(|c| c.parent_id != Some(id)) {
					page.next = None;
				}
				break;
			}
			i = next;
		}
	} else if view == "subtree" {
		let first = id as usize;
		page.list(q, subtree_end(nodes, call).saturating_sub(first), |i| {
			render(index, q, nodes, &nodes[first + i], r)
		})?;
	} else {
		let mut path = vec![call];
		if view == "ancestors" {
			let mut current = call;
			while let Some(parent) = current.parent_id {
				current = node(index, r.tid, parent)?;
				path.push(current);
			}
			path.reverse();
		}
		page.list(q, path.len(), |i| render(index, q, nodes, path[i], r))?;
	}
	Ok(page)
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.index()?;
	let mut ranges = windows(index, q)?;
	let mut page = Page::new(json!({"unit":"call"}));
	if q.view("list") != "list" {
		thread_id(q)?;
		return relation(index, q, ranges[0], page);
	}
	scope(&mut page, q, &ranges);
	let target = q.u("target");
	let module = q.s("module");
	let inv = q.n("inv");
	let external = q.s("external").map(|v| v == "yes");
	let depth = q.n("max_depth");
	let name = q.s("name");
	let work = query::Workload::new(q, "total_steps");
	let matches = |n: &CallNode, r: Window| {
		n.end_step >= r.start && work.keep(n.total_steps, n.self_steps)
			&& inv.is_none_or(|v| n.invocation_id == v)
			&& target.is_none_or(|v| n.target_va == v)
			&& module.is_none_or(|v| n.module == v)
			&& depth.is_none_or(|v| u32::from(n.depth) <= v)
			&& external.is_none_or(|v| n.is_external == v)
			&& name.is_none_or(|v| n.name.contains(v) || index.alias(n).is_some_and(|alias| alias.contains(v)))
	};
	if q.s("sort_by").is_some_and(|v| v != "start") {
		ranges.sort_unstable_by_key(|r| r.tid);
		let rows = ctx.ranked_calls.rows(q, || {
			let mut ranked = Vec::new();
			for (w, &r) in ranges.iter().enumerate() {
				if r.start == r.end {
					continue;
				}
				for n in index.nodes(r.tid)?.iter().take_while(|n| n.start_step < r.end) {
					if n.id.is_multiple_of(4096) {
						q.check()?;
					}
					if matches(n, r) {
						ranked.push((work.rank(n.total_steps, n.self_steps), w as u32, n.id));
					}
				}
			}
			ranked.sort_unstable();
			Ok(ranked.into_iter().map(|(_, w, id)| (w, id)).collect())
		})?;
		page.list(q, rows.len(), |i| {
			let (w, id) = rows[i];
			let r = ranges[w as usize];
			let nodes = index.nodes(r.tid)?;
			render(index, q, nodes, &nodes[id as usize], r)
		})?;
		return Ok(page);
	}
	if ["target", "module", "inv", "external", "max_depth", "name", "start", "end", "min_steps", "min_self_steps"]
		.iter()
		.all(|&key| q.args.get(key).is_none()) {
		let mut count = 0;
		for r in &ranges {
			count += index.nodes(r.tid)?.len() as u64;
		}
		page.total = Some(count);
	}
	let first = q.pos.get(0).and_then(Value::as_u64).unwrap_or(0) as usize;
	let mut offset = q.pos.get(1).and_then(Value::as_u64).unwrap_or(0) as usize;
	let mut scanned = 0u64;
	for (w, &r) in ranges.iter().enumerate().skip(first) {
		let nodes = index.nodes(r.tid)?;
		let end = if r.start == r.end { 0 } else { nodes.partition_point(|n| n.start_step < r.end) };
		for i in std::mem::take(&mut offset)..end {
			if scanned.is_multiple_of(4096) {
				q.check()?;
			}
			scanned += 1;
			let n = &nodes[if q.desc() { end - i - 1 } else { i }];
			if !matches(n, r) {
				continue;
			}
			page.scanned = Some(scanned);
			if !page.push(q, render(index, q, nodes, n, r)?, json!([w, i + 1])) {
				if i + 1 == end && w + 1 == ranges.len() {
					page.next = None;
				}
				return Ok(page);
			}
		}
	}
	page.scanned = Some(scanned);
	Ok(page)
}
