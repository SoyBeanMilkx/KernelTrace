use super::*;
use cortex_core::engine::memory::address;
use cortex_core::engine::strings::printable_strings;
use std::collections::{HashMap, HashSet};

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	match (q.cmd.as_str(), q.view("")) {
		("info", "maps") => maps(ctx.reader()?, q),
		("info", "symbols") => symbols(ctx, q),
		("strings", view) => strings(ctx, q, view),
		("notes", view) => notes(ctx, q, view),
		_ => Err(invalid("Unknown directory view")),
	}
}

fn scan(mut page: Page, q: &Query, count: usize, mut row: impl FnMut(usize) -> Option<Value>) -> Result<Page> {
	let first = q.pos.as_u64().unwrap_or(0) as usize;
	for i in first..count {
		if i % 1024 == 0 {
			q.check()?;
		}
		page.scanned = Some((i - first + 1) as u64);
		if let Some(item) = row(i)
			&& !page.push(q, item, json!(i + 1)) {
			if i + 1 == count {
				page.next = None;
			}
			break;
		}
	}
	Ok(page)
}

fn module_matches(path: &str, module: &str) -> bool {
	let clean = path.trim_end_matches(" (deleted)");
	path == module || clean == module || context::basename(path) == module
}

fn maps(index: &TraceIndex, q: &Query) -> Result<Page> {
	let maps = index.map_regions();
	if maps.is_empty() && index.ktr().is_none_or(|f| f.trailer.maps_raw.is_none()) {
		return Err(error("CAPABILITY_UNAVAILABLE", "No memory maps recorded"));
	}
	let mut ordered: Vec<_> = maps.iter().enumerate().collect();
	ordered.sort_unstable_by_key(|&(id, m)| (m.start, m.end, id));
	let mut page = Page::new(json!({"unit":"maps"}));
	let mut requested = q.u("address");
	if let Some(va) = requested && q.s("address_mode") != Some("exact") && address::tag(va) != 0
		&& !maps.iter().any(|m| (m.start..m.end).contains(&va))
		&& maps.iter().any(|m| (m.start..m.end).contains(&address::untag(va))) {
		requested = Some(address::untag(va));
		page.warnings.push(json!({"code":"TBI_ADDRESS_MATCH","count":"1","first":null,
			"message":"The untagged address matched a recorded mapping."}));
	}
	scan(page, q, ordered.len(), |i| {
		let (id, m) = ordered[i];
		if q.s("module").is_some_and(|v| !module_matches(&m.path, v))
			|| requested.is_some_and(|v| !(m.start..m.end).contains(&v))
			|| q.s("text").is_some_and(|v| !m.path.contains(v)) {
			return None;
		}
		Some(json!({"map_id":id.to_string(),"start":hex(m.start),"end":hex(m.end),
			"perms":m.perms,"file_offset":m.file_offset.to_string(),"path":m.path}))
	})
}

struct Symbol<'a> {
	module: &'a str,
	path: Option<&'a Path>,
	source: &'static str,
	name: &'a str,
	offset: u64,
	size: u32,
}

fn symbols(ctx: &Context, q: &Query) -> Result<Page> {
	let index = ctx.reader()?;
	let mut symbols = Vec::new();
	let mut tables = Vec::new();
	let main = index.session_info();
	if let Some(store) = index.embedded_symbols() {
		let source = if index.has_bound_symbols() { "symbol_source" } else { "embedded" };
		tables.extend(store.tables().map(|t| (t, None, source)));
	}
	for (image, path) in ctx.symbol_images()? {
		let source = if path.is_some() { "attached" } else { "embedded" };
		let module = path.and_then(Path::file_name).and_then(|v| v.to_str()).unwrap_or_else(|| context::basename(&main.module_name));
		if let Some(t) = &image.functions {
			tables.push((t, path, source));
		}
		for (&offset, name) in &image.plt_stubs {
			symbols.push(Symbol { module, source, path, offset, name, size: 0 });
		}
	}
	for (table, path, source) in tables {
		symbols.extend(table.entries().iter().map(|v| Symbol {
			module: &table.so_name,
			source,
			path,
			name: &v.name,
			offset: u64::from(v.offset),
			size: v.size,
		}));
	}
	if symbols.is_empty() {
		let hint = if index.archive_version() == Some(5) {
			"No symbols available. Supply --symbol-source <original.ktr> or --so <module.so>"
		} else {
			"No symbols recorded. Supply --so <module.so>"
		};
		return Err(error("CAPABILITY_UNAVAILABLE", hint));
	}
	symbols.sort_by_key(|s| (s.module, s.offset, s.path.is_some()));
	let bases = ctx.module_bases()?;
	let requested = q.s("module");
	let mapped = requested.is_some_and(|name| {
		module_matches(&main.module_name, name) || index.map_regions().iter().any(|m| module_matches(&m.path, name))
	});
	let matches = |s: &Symbol| requested.is_none_or(|name| {
		module_matches(s.module, name) || s.path == Some(Path::new(name)) || mapped && module_matches(name, s.module)
	});
	let modules = symbols.iter().map(|s| s.module).collect::<HashSet<_>>().len();
	let count = symbols.iter().filter(|s| matches(s)).count();
	let status = requested.map(|_| if count != 0 { "available" } else if mapped { "not_recorded" } else { "not_mapped" });
	let mut page = Page::new(json!({"unit":"symbols","symbol_count":count.to_string(),
		"module_count":modules.to_string(),"module_status":status}));
	if count == 0 {
		page.warnings.push(json!({"code":"MODULE_SYMBOLS_UNAVAILABLE","count":"1","first":null,
			"message":"No symbol entries for the requested module. Check its mapped name or attach a matching --so"}));
	}
	scan(page, q, symbols.len(), |i| {
		let s = &symbols[i];
		let va = bases.get(s.module).and_then(|base| base.checked_add(s.offset));
		if !matches(s) || q.s("text").is_some_and(|v| !s.name.contains(v))
			|| q.u("address").is_some_and(|v| va.is_none_or(|start| v < start || v - start >= u64::from(s.size.max(1)))) {
			return None;
		}
		Some(json!({"symbol_id":i.to_string(),"module":s.module,"name":s.name,"module_offset":hex(s.offset),
			"va":va.map(hex),"size":(s.size != 0).then(||s.size.to_string()),
			"source":s.source}))
	})
}

fn history<'a>(index: &'a TraceIndex, q: &Query) -> Result<&'a [cortex_core::engine::strings::TraceString]> {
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
	scan(page, q, rows.len(), |i| {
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

fn strings(ctx: &Context, q: &Query, view: &str) -> Result<Page> {
	let dynamic = view == "dynamic";
	let mut page = Page::new(json!({
		"unit":"string","view":view,"encoding":"utf-8","granularity":if dynamic { "history" } else { "static" }
	}));
	let min = q.n("min_chars").unwrap_or(4) as usize;
	let keep = |text: &str| text.chars().nth(min - 1).is_some() && q.s("text").is_none_or(|v| text.contains(v));
	if dynamic {
		let index = ctx.index()?;
		if let Some(tid) = q.n("tid") {
			index.segments(tid)?;
		}
		let rows = history(index, q)?;
		let order = context::cached(&ctx.strings, || {
			let mut ids: Vec<_> = (0..rows.len()).collect();
			ids.sort_unstable_by_key(|&i| (rows[i].tid, rows[i].step, rows[i].address, i));
			Ok(ids)
		})?;
		let requested = q.u("address");
		let fold = q.fold_address();
		return scan(page, q, rows.len(), |i| {
			let id = order[i];
			let s = &rows[id];
			if q.n("tid").is_some_and(|v| s.tid != v)
				|| requested.is_some_and(|v| (if fold { address::untag(s.address) } else { s.address }) != v)
				|| !keep(&s.text) {
				return None;
			}
			Some(json!({"string_id":id.to_string(),"tid":s.tid,"address":hex(s.address),"text":s.text,
				"byte_len":s.text.len().to_string(),"first_step":s.step.to_string(),
				"last_step":s.history.last_step.to_string(),"occurrences":s.history.occurrences.to_string(),
				"until":s.history.until.map(|v|v.to_string()),"confidence":s.history.confidence}))
		});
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
		return scan(page, q, rows.len(), |i| {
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

fn notes(ctx: &Context, q: &Query, view: &str) -> Result<Page> {
	let reader = ctx.reader()?;
	if !supports_notes(reader) {
		return Err(error("CAPABILITY_UNAVAILABLE", "Annotations require an archive"));
	}
	let mut book = reader.notebook()?;
	let mut page = Page::new(json!({"unit":view,"revision":book.revision.to_string()}));
	let text = q.s("text").unwrap_or("");
	if view == "marks" {
		let tid = q.n("tid");
		let start = q.u("start").unwrap_or(0);
		let mut end = q.u("end").unwrap_or(u64::MAX);
		if let Some(id) = tid {
			let count = ctx
				.index()?
				.status()
				.threads
				.into_iter()
				.find(|t| t.tid == id)
				.ok_or_else(|| error("NOT_FOUND", "Unknown thread"))?
				.step_count;
			end = q.u("end").unwrap_or(count);
			if end > count || start > end {
				return Err(error("OUT_OF_RANGE", "Invalid mark range"));
			}
		}
		book.marks.retain(|m| {
			tid.is_none_or(|v| m.tid == v)
				&& (start..end).contains(&m.step)
				&& (!q.flag("bookmarked") || m.bookmark)
				&& m.note.contains(text)
		});
		book.marks.sort_by_key(|m| (m.tid, m.step));
		page.list(q, book.marks.len(), |i| {
			let m = &book.marks[i];
			Ok(json!({"tid":m.tid,"step":m.step.to_string(),"call_id":m.call,"bookmark":m.bookmark,"note":m.note}))
		})?;
	} else {
		let mut aliases = Vec::new();
		let mut original = HashMap::new();
		for a in &book.aliases {
			if q.s("module").is_some_and(|m| a.module != m) || !a.name.contains(text) {
				continue;
			}
			let addr = u64::from_str_radix(a.address.trim_start_matches("0x"), 16)
				.map_err(|_| error("CORRUPT_INPUT", "Invalid alias address"))?;
			let key = (a.module.as_str(), a.relative, addr);
			original.insert(key, None);
			aliases.push((key, &a.name));
		}
		aliases.sort_by_key(|&(key, _)| key);
		if q.wants("original_name") && !aliases.is_empty() {
			let index = ctx.index()?;
			for t in index.status().threads {
				for n in index.nodes(t.tid)? {
					if n.id % 4096 == 0 {
						q.check()?;
					}
					let key = (n.module.as_str(), n.target_offset.is_some(), n.target_offset.unwrap_or(n.target_va));
					if let Some(slot) = original.get_mut(&key) {
						slot.get_or_insert(n.name.as_str());
					}
				}
			}
		}
		page.list(q, aliases.len(), |i| {
			let (key, name) = aliases[i];
			Ok(json!({"module":key.0,"relative":key.1,"address":hex(key.2),"name":name,"original_name":original[&key]}))
		})?;
	}
	Ok(page)
}
