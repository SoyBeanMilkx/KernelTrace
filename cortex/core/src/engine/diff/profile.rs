use super::*;
use rustc_hash::FxHashMap;

#[derive(Default, Serialize)]
pub struct Counts {
	pub calls: u64,
	pub self_steps: u64,
	pub child_calls: u64,
	pub first: Option<u64>,
}

#[derive(Serialize)]
pub struct FunctionDelta {
	pub location: String,
	pub name: String,
	pub left: Counts,
	pub right: Counts,
}

pub fn functions(
	left: &TraceIndex,
	right: &TraceIndex,
	tids: [u32; 2],
	cancelled: impl Fn() -> bool,
) -> Result<Vec<FunctionDelta>> {
	let mut entries = FxHashMap::default();
	for (side, index) in [left, right].into_iter().enumerate() {
		let data = index.workspace()?;
		if !data.threads.contains_key(&tids[side]) {
			return Err(CortexError::InvalidArg("Unknown comparison thread".into()));
		}
		let calls = data.calls.nodes(tids[side]);
		for (i, node) in calls.iter().enumerate() {
			if i % 4096 == 0 && (cancelled() || index.cancelled.load(Ordering::Relaxed)) {
				return Err(CortexError::InvalidArg("Trace comparison cancelled".into()));
			}
			let address = index.diff_address(node.target_va);
			let (name, counts) = entries
				.entry(address)
				.or_insert_with(|| (node.name.as_str(), [Counts::default(), Counts::default()]));
			if name.is_empty() {
				*name = &node.name;
			}
			counts[side].calls += 1;
			counts[side].self_steps += node.self_steps;
			counts[side].first.get_or_insert(node.start_step);
			if let Some(parent) = node.parent_id.and_then(|id| calls.get(id as usize)) {
				let parent_key = index.diff_address(parent.target_va);
				if let Some((_, counts)) = entries.get_mut(&parent_key) {
					counts[side].child_calls += 1;
				}
			}
		}
	}
	let mut changed = entries
		.into_iter()
		.filter(|(_, (_, [a, b]))| {
			a.calls != b.calls || a.self_steps != b.self_steps || a.child_calls != b.child_calls
		})
		.collect::<Vec<_>>();
	let key = |(address, (_, [a, b])): &(Address, (&str, [Counts; 2]))| {
		(
			std::cmp::Reverse(a.self_steps.abs_diff(b.self_steps)),
			std::cmp::Reverse(a.calls.abs_diff(b.calls)),
			std::cmp::Reverse(a.child_calls.abs_diff(b.child_calls)),
			address.offset,
		)
	};
	changed.sort_unstable_by(|a, b| key(a).cmp(&key(b)).then_with(|| a.0.image.cmp(&b.0.image)));
	Ok(changed
		.into_iter()
		.take(100)
		.map(|(address, (name, [left, right]))| FunctionDelta {
			location: address.label(),
			name: name.into(),
			left,
			right,
		})
		.collect())
}
