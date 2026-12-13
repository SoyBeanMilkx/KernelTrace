use super::*;
use rustc_hash::FxHashMap;

#[derive(Default, Serialize)]
pub struct Counts {
	#[serde(skip)]
	pub name: String,
	#[serde(skip)]
	pub first_call: u32,
	pub calls: u64,
	pub self_steps: u64,
	pub child_calls: u64,
	pub first: Option<u64>,
}

#[derive(Serialize)]
pub struct FunctionDelta {
	#[serde(skip)]
	pub image: Option<String>,
	#[serde(skip)]
	pub offset: u64,
	#[serde(skip)]
	pub side: Option<usize>,
	pub confidence: Confidence,
	pub location: String,
	pub name: String,
	pub left: Counts,
	pub right: Counts,
}

impl FunctionDelta {
	pub fn status(&self) -> &'static str {
		let (a, b) = (&self.left, &self.right);
		if self.side.is_some() {
			"unmatched"
		} else if a.calls == 0 {
			"right_only"
		} else if b.calls == 0 {
			"left_only"
		} else if a.calls == b.calls && a.self_steps == b.self_steps && a.child_calls == b.child_calls {
			"unchanged"
		} else {
			"changed"
		}
	}
}

pub fn functions(
	left: &TraceIndex,
	right: &TraceIndex,
	tids: [u32; 2],
	cancelled: impl Fn() -> bool,
) -> Result<Vec<FunctionDelta>> {
	let mut rows = function_changes(left, right, tids, cancelled)?;
	rows.retain(|row| row.status() != "unchanged");
	rows.truncate(100);
	Ok(rows)
}

pub fn function_changes(
	left: &TraceIndex,
	right: &TraceIndex,
	tids: [u32; 2],
	cancelled: impl Fn() -> bool,
) -> Result<Vec<FunctionDelta>> {
	let same = std::ptr::eq(left, right);
	let mut entries = FxHashMap::default();
	for (side, index) in [left, right].into_iter().enumerate() {
		let data = index.workspace()?;
		if !data.threads.contains_key(&tids[side]) {
			return Err(CortexError::InvalidArg("Unknown comparison thread".into()));
		}
		let key = |pc| {
			let address = location(index, pc, same);
			(address, (!same && address.image.is_none()).then_some(side))
		};
		let calls = data.calls.nodes(tids[side]);
		for (i, node) in calls.iter().enumerate() {
			if i % 4096 == 0 && (cancelled() || index.cancelled.load(Ordering::Relaxed)) {
				return Err(CortexError::InvalidArg("Trace comparison cancelled".into()));
			}
			let address = key(node.target_va);
			let counts = entries.entry(address).or_insert_with(|| [Counts::default(), Counts::default()]);
			if counts[side].calls == 0 {
				counts[side].first_call = node.id;
				counts[side].name = node.name.clone();
			}
			counts[side].calls += 1;
			counts[side].self_steps += node.self_steps;
			counts[side].first.get_or_insert(node.start_step);
			if let Some(parent) = node.parent_id.and_then(|id| calls.get(id as usize)) {
				let parent_key = key(parent.target_va);
				if let Some(counts) = entries.get_mut(&parent_key) {
					counts[side].child_calls += 1;
				}
			}
		}
	}
	let mut changed = entries.into_iter().collect::<Vec<_>>();
	changed.sort_unstable_by_key(|((address, side), [a, b])| {
		let matched = side.is_none();
		(
			!matched,
			std::cmp::Reverse(if matched { a.self_steps.abs_diff(b.self_steps) } else { 0 }),
			std::cmp::Reverse(if matched { a.calls.abs_diff(b.calls) } else { 0 }),
			std::cmp::Reverse(if matched { a.child_calls.abs_diff(b.child_calls) } else { 0 }),
			*address,
			*side,
		)
	});
	Ok(changed
		.into_iter()
		.map(|((address, side), [left, right])| FunctionDelta {
			image: address.image.map(str::to_owned),
			offset: address.offset,
			side,
			confidence: if side.is_some() {
				Confidence::Unknown
			} else if same {
				Confidence::Derived
			} else {
				Confidence::Inferred
			},
			location: address.label(),
			name: if left.name.is_empty() { right.name.clone() } else { left.name.clone() },
			left,
			right,
		})
		.collect())
}
