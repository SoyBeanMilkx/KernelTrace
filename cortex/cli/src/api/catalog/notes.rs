use super::*;
use cortex_core::engine::annotations::{Edit, Notebook};
use std::collections::HashMap;

pub(super) fn run(ctx: &Context, q: &Query, view: &str) -> Result<Page> {
	let reader = ctx.reader()?;
	if !supports_notes(reader) {
		return Err(error("CAPABILITY_UNAVAILABLE", "Annotations require an archive"));
	}
	let mut book = reader.notebook()?;
	if spec::writes("notes", view) {
		return edit(ctx, q, book);
	}
	let mut page = Page::new(json!({"unit":view,"revision":book.revision.to_string()}));
	let text = q.s("text").unwrap_or("");
	if view == "marks" {
		let tid = q.n("tid");
		let start = q.u("start").unwrap_or(0);
		let mut end = q.u("end").unwrap_or(u64::MAX);
		if let Some(id) = tid {
			let count = logical::length(ctx.index()?, id)?;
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

fn edit(ctx: &Context, q: &Query, book: Notebook) -> Result<Page> {
	let index = ctx.index()?;
	let changed = || error("SOURCE_CHANGED", "Annotations changed. Read the latest revision before retrying");
	if q.u("revision").is_some_and(|rev| rev != book.revision) {
		return Err(changed().details(json!({"revision":book.revision.to_string()})));
	}
	let edit = if let Some(call) = q.n("call") {
		let tid = q.n("tid").unwrap();
		logical::node(index, tid, call)?;
		let name = q.s("name").unwrap_or("").trim();
		if name.len() > 256 || name.chars().any(char::is_control) {
			return Err(invalid("Use a single-line name of at most 256 bytes"));
		}
		Edit::Rename { tid, call, name: name.into() }
	} else {
		let (tid, step) = logical::anchor(index, q)?;
		let old = book.marks.into_iter().find(|m| m.tid == tid && m.step == step);
		let (bookmark, note) = if q.view("") == "bookmark" {
			(!q.flag("clear"), old.map(|m| m.note).unwrap_or_default())
		} else {
			(old.is_some_and(|m| m.bookmark), q.s("text").unwrap_or("").to_owned())
		};
		if note.len() > 65536 {
			return Err(invalid("Note exceeds 64 KiB"));
		}
		Edit::Mark { tid, step, bookmark, note }
	};
	let revision = book.revision.checked_add(1).ok_or_else(|| invalid("Annotation revision overflow"))?;
	let page = Page::new(json!({"unit":q.view(""),"revision":revision.to_string()}));
	q.preflight(ctx, &page)?;
	index.edit_notebook(book.revision, edit).map_err(|err| match err {
		cortex_core::CortexError::Io(e) if e.kind() == io::ErrorKind::WouldBlock => changed(),
		other => other.into(),
	})?;
	Ok(page)
}
