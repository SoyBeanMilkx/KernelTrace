use super::*;
use cortex_core::engine::memory::address;
use std::collections::HashSet;
use std::ops::Range;

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	match (q.cmd.as_str(), q.view("")) {
		("info", "maps") => maps(ctx.reader()?, q),
		("info", "symbols") => symbols(ctx, q),
		_ => Err(invalid("Unknown directory view")),
	}
}

pub(super) fn scan(mut page: Page, q: &Query, range: Range<usize>, mut row: impl FnMut(usize) -> Option<Value>) -> Result<Page> {
	let first = range.start.max(q.pos.as_u64().unwrap_or(0) as usize);
	for i in first..range.end {
		if i % 1024 == 0 {
			q.check()?;
		}
		page.scanned = Some((i - first + 1) as u64);
		if let Some(item) = row(i)
			&& !page.push(q, item, json!(i + 1)) {
			if i + 1 == range.end {
				page.next = None;
			}
			break;
		}
	}
	Ok(page)
}

pub(super) fn module_matches(path: &str, module: &str) -> bool {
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
	scan(page, q, 0..ordered.len(), |i| {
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
	display_name: &'a str,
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
		tables.extend(store.tables().filter(|t| index.supplemental_symbols().get(&t.so_name).is_none()).map(|t| (t, None, source)));
	}
	tables.extend(index.supplemental_symbols().tables()
		.filter(|t| ctx.main_image(&t.so_name).is_none()).map(|t| (t, None, "embedded")));
	for (image, path) in ctx.symbol_images()? {
		let source = if path.is_some() { "attached" } else { "embedded" };
		let module = path.and_then(Path::file_name).and_then(|v| v.to_str()).unwrap_or_else(|| context::basename(&main.module_name));
		if let Some(t) = &image.functions {
			tables.push((t, path, source));
		}
		for (&offset, name) in &image.plt_stubs {
			symbols.push(Symbol { module, source, path, offset, name, display_name: name, size: 0 });
		}
	}
	for (table, path, source) in tables {
		symbols.extend(table.entries().iter().map(|v| Symbol {
			module: &table.so_name,
			source,
			path,
			name: &v.name,
			display_name: table.display_name(v),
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
	scan(page, q, 0..symbols.len(), |i| {
		let s = &symbols[i];
		let va = bases.get(s.module).and_then(|base| base.checked_add(s.offset));
		if !matches(s) || q.s("text").is_some_and(|v| !s.name.contains(v) && !s.display_name.contains(v))
			|| q.u("address").is_some_and(|v| va.is_none_or(|start| v < start || v - start >= u64::from(s.size.max(1)))) {
			return None;
		}
		Some(json!({"symbol_id":i.to_string(),"module":s.module,"name":s.name,"display_name":s.display_name,"module_offset":hex(s.offset),
			"va":va.map(hex),"size":(s.size != 0).then(||s.size.to_string()),
			"source":s.source}))
	})
}
