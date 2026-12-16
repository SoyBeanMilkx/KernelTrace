use super::*;
mod history;
pub(in crate::api) use history::Group;
use super::content::{module_matches, scan};
use cortex_core::engine::memory::address;
use cortex_core::engine::strings::{TraceString, printable_strings};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Default)]
pub(in crate::api) struct Summary {
	first: usize,
	last: usize,
	histories: usize,
	threads: usize,
	occurrences: u64,
}

fn summary(
	ctx: &Context,
	q: &Query,
	mut page: Page,
	rows: &[TraceString],
	window: Range<usize>,
	matches: impl Fn(&TraceString) -> bool,
) -> Result<Page> {
	let groups = ctx.summaries.rows(q, || {
		let mut ids = HashMap::new();
		let mut groups = Vec::new();
		for i in window {
			if i.is_multiple_of(1024) {
				q.check()?;
			}
			let s = &rows[i];
			if !matches(s) {
				continue;
			}
			let id = *ids.entry(&*s.text).or_insert_with(|| {
				groups.push(Summary { first:i, last:i, threads:1, ..Default::default() });
				groups.len() - 1
			});
			let group = &mut groups[id];
			let last = &rows[group.last];
			if s.tid != last.tid {
				group.threads += 1;
				group.last = i;
			} else if s.history.last_step > last.history.last_step {
				group.last = i;
			}
			group.histories += 1;
			group.occurrences += s.history.occurrences;
		}
		Ok(groups)
	})?;
	page.data["granularity"] = json!("text");
	page.list(q, groups.len(), |i| {
		let group = &groups[i];
		let s = &rows[group.first];
		let location = |id: usize, step: u64| (group.threads == 1).then(|| json!({
			"string_id":id.to_string(),"tid":s.tid,"step":step.to_string(),"invocation_id":rows[id].invocation_id
		}));
		Ok(json!({
			"string_id":group.first.to_string(),"text":s.text,"byte_len":s.text.len().to_string(),
			"occurrences":group.occurrences.to_string(),"histories":group.histories.to_string(),
			"thread_count":group.threads.to_string(),"first_seen":location(group.first,s.step),
			"last_seen":location(group.last,rows[group.last].history.last_step)
		}))
	})?;
	Ok(page)
}

fn history<'a>(index: &'a TraceIndex, q: &Query) -> Result<&'a [TraceString]> {
	let rows = index.trace_strings_checked(|| q.check().is_err());
	q.check()?;
	Ok(rows?)
}

fn observed_strings(ctx: &Context, q: &Query, mut page: Page, keep: impl Fn(&str) -> bool) -> Result<Page> {
	let index = ctx.index()?;
	let mut maps = index.map_regions().iter().filter(|m| {
		m.perms.starts_with("r-") && m.path.starts_with('/')
			&& q.s("module").is_none_or(|name| module_matches(&m.path, name))
	}).collect::<Vec<_>>();
	if maps.is_empty() {
		return Err(error("CAPABILITY_UNAVAILABLE", "No matching read-only file mappings"));
	}
	maps.sort_by_key(|m| m.start);
	let rows = history(index, q)?;
	page.data["granularity"] = json!("observed_readonly");
	page.warnings.push(json!({"code":"OBSERVED_STRINGS","count":"1","first":null,
		"message":"Only observed strings in read-only file mappings are shown. This is not a static image."}));
	scan(page, q, 0..rows.len(), |i| {
		let s = &rows[i];
		let va = address::untag(s.address);
		let map = maps[..maps.partition_point(|m| m.start <= va)].last()?;
		if va.checked_add(s.text.len() as u64)? > map.end || !keep(&s.text) {
			return None;
		}
		let offset = va.checked_sub(map.start)?.checked_add(map.file_offset)?;
		Some(json!({"string_id":i.to_string(),"module":map.path,"module_offset":hex(offset),"text":s.text,
			"byte_len":s.text.len().to_string(),"tid":s.tid,"address":hex(s.address),"first_step":s.step.to_string(),
			"last_step":s.history.last_step.to_string(),"confidence":s.history.confidence}))
	})
}

fn dynamic_strings(ctx: &Context, q: &Query, page: Page, keep: impl Fn(&str) -> bool) -> Result<Page> {
	let index = ctx.index()?;
	let tid = q.n("tid");
	let call = match (tid, q.n("call")) {
		(Some(tid), Some(id)) => Some(logical::node(index, tid, id)?),
		(Some(tid), None) => {
			index.segments(tid)?;
			None
		}
		_ => None,
	};
	let mut range = call.map(|node| {
		if node.total_steps == 0 {
			[node.start_step, node.start_step + 1]
		} else {
			[node.body_start(), node.end_step.saturating_add(1)]
		}
	});
	if let Some(tid) = tid && (q.u("start").is_some() || q.u("end").is_some()) {
		let [start, end] = logical::step_range(q, tid, logical::length(index, tid)?)?;
		let [lo, hi] = range.unwrap_or([start, end]);
		range = Some([lo.max(start), hi.min(end)]);
	}
	let self_call = call.filter(|n| n.total_steps > 0 && q.s("scope") == Some("self")).map(|n| n.id);
	let rows = history(index, q)?;
	let (window, includes) = index.string_window(rows, tid.map(|t| (t, range)), self_call)?;
	let requested = q.u("address");
	let fold = q.fold_address();
	let inv = q.n("inv");
	let matches = |s: &TraceString| {
		inv.is_none_or(|v| s.invocation_id == v)
			&& requested.is_none_or(|v| (if fold { address::untag(s.address) } else { s.address }) == v)
			&& keep(&s.text) && includes(s.step)
	};
	if q.view("") == "summary" {
		return summary(ctx, q, page, rows, window, matches);
	}
	if q.s("group_by") == Some("history") {
		return history::grouped(ctx, q, page, rows, window, matches);
	}
	scan(page, q, window, |id| matches(&rows[id]).then(|| item(id, &rows[id])))
}

fn item(id: usize, s: &TraceString) -> Value {
	json!({"string_id":id.to_string(),"tid":s.tid,"invocation_id":s.invocation_id,"address":hex(s.address),"text":s.text,
			"byte_len":s.text.len().to_string(),"first_step":s.step.to_string(),
			"last_step":s.history.last_step.to_string(),"occurrences":s.history.occurrences.to_string(),
			"until":s.history.until.map(|v|v.to_string()),"confidence":s.history.confidence})
}

pub(super) fn run(ctx: &Context, q: &Query, view: &str) -> Result<Page> {
	let dynamic = view != "static";
	let mut page = Page::new(json!({
		"unit":"string","view":view,"encoding":"utf-8","granularity":if dynamic { "history" } else { "static" }
	}));
	let min = q.n("min_chars").unwrap_or(4) as usize;
	let query = q.s("text");
	let exact = q.flag("exact");
	let keep = |text: &str| text.chars().nth(min - 1).is_some()
		&& query.is_none_or(|v| if exact { text == v } else { text.contains(v) });
	if dynamic {
		return dynamic_strings(ctx, q, page, keep);
	}
	if q.s("fallback") == Some("observed") {
		let module = q.s("module");
		let main = &ctx.reader()?.session_info().module_name;
		let attached = ctx.so.iter().any(|p| module.is_none_or(|m| context::basename(m) == context::module_name(p) || p == Path::new(m)));
		if !attached && (!ctx.so.is_empty() || ctx.is_ktr()
			|| module.is_some_and(|m| !module_matches(main, m))
			|| !ctx.has_static_image()?) {
			return observed_strings(ctx, q, page, keep);
		}
	}
	let render = |id: usize, module: &str, offset: u64, text: &str| {
		json!({
			"string_id":id.to_string(),"module":module,"module_offset":hex(offset),
			"text":text,"byte_len":text.len().to_string()
		})
	};
	if !ctx.so.is_empty() {
		let names: Vec<_> = ctx.so.iter().map(|p| context::module_name(p)).collect();
		let mut rows = Vec::new();
		for (id, image) in ctx.images()?.iter().enumerate() {
			for seg in image.static_segments.segments() {
				q.check()?;
				for (off, text) in printable_strings(&seg.bytes) {
					if let Some(offset) = seg.offset.checked_add(off as u64) {
						rows.push((id, offset, text));
					}
				}
			}
		}
		rows.sort_by_key(|&(id, off, _)| (&names[id], off));
		return scan(page, q, 0..rows.len(), |i| {
			let (id, offset, text) = rows[i];
			(q.s("module").is_none_or(|m| context::basename(m) == names[id] || ctx.so[id] == Path::new(m)) && keep(text))
				.then(|| render(i, &names[id], offset, text))
		});
	}
	if ctx.is_ktr() || !ctx.has_static_image()? {
		return Err(error("CAPABILITY_UNAVAILABLE", "Static strings require a saved image or --so"));
	}
	let index = ctx.index()?;
	let module = &index.session_info().module_name;
	if q.s("module").is_some_and(|m| !module_matches(module, m)) {
		return Ok(page);
	}
	let mut i = q.pos.as_u64().unwrap_or(0) as usize;
	while let Some((total, rows)) = index.so_string_page("", i, q.limit)? {
		q.check()?;
		for row in rows {
			let id = i;
			i += 1;
			if keep(&row.text) && !page.push(q, render(id, module, row.offset, &row.text), json!(i)) {
				if i == total {
					page.next = None;
				}
				return Ok(page);
			}
		}
		if i >= total {
			break;
		}
	}
	Ok(page)
}
