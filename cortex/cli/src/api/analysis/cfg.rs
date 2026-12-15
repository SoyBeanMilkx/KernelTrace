use super::*;

pub(super) fn build(index: &TraceIndex, q: &Query) -> Result<Cache> {
	let tid = q.n("tid").ok_or_else(|| invalid("cfg requires --tid"))?;
	let call = q.n("call").ok_or_else(|| invalid("cfg requires --call"))?;
	let scope = q.s("scope").unwrap_or("inclusive");
	let view = q.view("blocks");
	let body = node(index, tid, call)?;
	let inclusive = scope == "inclusive";
	let total_steps = if inclusive { body.total_steps } else { body.self_steps };
	let cancelled = || q.check().is_err();
	let obs = checked(q, index.control_flow_prefix(tid, call, inclusive, q.u("scan_steps"), cancelled))?;
	let graph = checked(q, obs.graph(cancelled))?;
	let data = json!({
		"unit":view, "tid":tid, "call_id":call, "scope":scope,
		"scanned_steps":obs.scanned_steps.to_string(), "total_steps":total_steps.to_string(),
		"truncated":obs.first_omitted.is_some(),
		"site_count":obs.sites.len().to_string(), "block_count":graph.blocks.len().to_string(),
		"edge_count":obs.edges.len().to_string(), "loop_count":graph.loops.len().to_string(),
		"excluded_boundaries":obs.excluded_boundaries.to_string()
	});
	let mut cache = match view {
		"sites" => {
			let subset = q.u("block").map(|block| {
				graph
					.owner
					.iter()
					.enumerate()
					.filter_map(|(i, &b)| (b as u64 == block).then_some(i))
					.collect::<Vec<_>>()
			});
			let count = subset.as_ref().map_or(obs.sites.len(), Vec::len);
			Cache::new(q, data, count, move |_, i| {
				let id = subset.as_ref().map_or(i, |list| list[i]);
				let site = &obs.sites[id];
				Ok(json!({
					"site_id":id.to_string(), "block_id":graph.owner[id].to_string(),
					"pc":hex(site.pc), "insn":word(site.insn), "mnemonic":site.mnemonic, "operands":site.operands,
					"first_step":site.first.to_string(), "last_step":site.last.to_string(), "hits":site.hits.to_string()
				}))
			})
		}
		"blocks" => {
			let subset =
				q.u("loop").map(|id| graph.loops.get(id as usize).map(|item| graph.members(item)).unwrap_or_default());
			let count = subset.as_ref().map_or(graph.blocks.len(), Vec::len);
			Cache::new(q, data, count, move |_, i| {
				let id = subset.as_ref().map_or(i, |list| list[i]);
				let b = &graph.blocks[id];
				let entry = &obs.sites[b.entry];
				Ok(json!({
					"block_id":id.to_string(), "entry_site":b.entry.to_string(), "exit_site":b.exit.to_string(),
					"site_count":b.site_count.to_string(), "entry_hits":entry.hits.to_string(),
					"first_step":entry.first.to_string(), "last_step":obs.sites[b.exit].last.to_string(),
					"in_degree":b.in_degree.to_string(), "out_degree":b.out_degree.to_string()
				}))
			})
		}
		"edges" => Cache::new(q, data, obs.edges.len(), move |_, i| {
			let edge = &obs.edges[i];
			let mut row = json!({
				"edge_id":i.to_string(), "from_site":edge.from.to_string(), "to_site":edge.to.to_string(),
				"from_block":graph.owner[edge.from].to_string(), "to_block":graph.owner[edge.to].to_string(),
				"kind":edge.kind(&obs.sites), "resumed":edge.resumed, "hits":edge.hits.to_string(),
				"first_from_step":edge.first_from.to_string(), "first_to_step":edge.first_to.to_string(),
				"timed_hits":edge.timed.to_string(), "ticks":(edge.timed != 0).then(|| edge.ticks.to_string())
			});
			if edge.timed == 0 {
				row["unavailable"] = json!({"ticks":if edge.resumed {"not_applicable"} else {"not_recorded"}});
			}
			Ok(row)
		}),
		"dependencies" => {
			let control = checked(q, obs.dependencies(&graph, cancelled))?;
			let detail = if let Some(edge) = q.u("edge") {
				let id = control.arms.iter().position(|a| a.edge as u64 == edge)
					.ok_or_else(|| error("NOT_FOUND", "No observed control dependence for this edge"))?;
				Some((id, control.members(&control.arms[id])))
			} else {
				None
			};
			let count = detail.as_ref().map_or(control.arms.len(), |(_, members)| members.len());
			Cache::new(q, data, count, move |_, i| {
				let (id, block) = detail.as_ref().map_or((i, None), |(arm, members)| (*arm, Some(members[i])));
				let arm = &control.arms[id];
				let edge = &obs.edges[arm.edge];
				let from = graph.owner[edge.from];
				let join = control.postdom[from] as usize;
				Ok(json!({
					"edge_id":arm.edge.to_string(), "block_id":block.map(|b|b.to_string()),
					"from_block":from.to_string(), "to_block":graph.owner[edge.to].to_string(),
					"kind":arm.kind, "hits":edge.hits.to_string(), "dependent_count":arm.count.to_string(),
					"join_block":(join < graph.blocks.len()).then(||join.to_string()),
					"first_step":edge.first_from.to_string(),
					"block_step":block.map(|b|obs.sites[graph.blocks[b].entry].first.to_string())
				}))
			})
		}
		"loops" => Cache::new(q, data, graph.loops.len(), move |_, i| {
			let item = &graph.loops[i];
			let edge = &obs.edges[item.edge];
			Ok(json!({
				"loop_id":i.to_string(), "header_block":item.header.to_string(), "latch_block":item.latch.to_string(),
				"block_count":item.block_count.to_string(), "back_edge_hits":edge.hits.to_string(),
				"first_step":edge.first_from.to_string(), "last_step":edge.last_to.to_string(), "confidence":"derived"
			}))
		}),
		_ => return Err(invalid("Unknown cfg view")),
	};
	cache.scope = json!({"view":view, "tid":tid, "call":call, "scope":scope});
	if let Some(step) = obs.first_omitted {
		cache.warnings.push(json!({
			"code":"CFG_TRUNCATED", "message":"Only the selected prefix was scanned. Increase or omit --scan-steps for more coverage.",
			"count":(total_steps - obs.scanned_steps).to_string(), "first":{"tid":tid,"step":step.to_string()}
		}));
	} else if total_steps == 0 {
		cache.warnings.push(json!({
			"code":"EMPTY_BODY", "message":"This call has no recorded body steps", "count":"1",
			"first":{"tid":tid,"step":body.start_step.to_string()}
		}));
	}
	Ok(cache)
}
