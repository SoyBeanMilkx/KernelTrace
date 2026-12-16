use super::*;

#[derive(Default)]
pub(in crate::api) struct Group {
	owner: usize,
	first: usize,
	last: usize,
	versions: usize,
}

fn extends(previous: &TraceString, next: &TraceString) -> bool {
	previous.history.last_step < next.step && previous.history.until.is_none_or(|end| end >= next.step)
		&& next.text.len() > previous.text.len() && next.text.starts_with(previous.text.as_ref())
}

pub(super) fn grouped(
	ctx: &Context, q: &Query, mut page: Page, rows: &[TraceString], window: Range<usize>,
	matches: impl Fn(&TraceString) -> bool,
) -> Result<Page> {
	let expand = q.u("expand").map(|v| v as usize);
	let groups = ctx.histories.rows(q, || {
		let mut groups: Vec<Group> = Vec::new();
		let mut active = HashMap::new();
		let mut found = false;
		for i in window {
			if i.is_multiple_of(1024) {
				q.check()?;
			}
			let s = &rows[i];
			let key = (s.tid, s.invocation_id, s.address);
			if !matches(s) {
				active.remove(&key);
				continue;
			}
			if let Some(&index) = active.get(&key) {
				let group: &mut Group = &mut groups[index];
				if extends(&rows[group.last], s) {
					group.last = i;
					group.versions += 1;
					if expand == Some(group.first) {
						groups.push(Group { owner: index, first: i, last: i, versions: 1 });
					}
					continue;
				}
			}
			found |= expand == Some(i);
			active.insert(key, groups.len());
			groups.push(Group { owner: groups.len(), first: i, last: i, versions: 1 });
		}
		if expand.is_some() && !found {
			return Err(invalid("--expand expects a group_id from the same string selection"));
		}
		Ok(groups)
	})?;
	page.data["granularity"] = json!("history_group");
	page.list(q, groups.len(), |i| {
		let entry = &groups[i];
		let group = &groups[entry.owner];
		let id = if expand == Some(group.first) { entry.first } else { group.last };
		let mut row = item(id, &rows[id]);
		row["group_id"] = json!(group.first.to_string());
		row["versions"] = json!(group.versions.to_string());
		row["group_start"] = json!(rows[group.first].step.to_string());
		row["group_end"] = json!(rows[group.last].history.last_step.to_string());
		Ok(row)
	})?;
	Ok(page)
}
