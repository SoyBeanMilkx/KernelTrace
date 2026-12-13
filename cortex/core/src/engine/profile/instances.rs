use super::*;

#[derive(Serialize, Clone)]
pub struct Instance {
	pub at: Location,
	pub start: u64,
	pub own: u64,
	pub total: u64,
	pub children: u32,
	pub full: bool,
}

#[derive(Serialize)]
pub struct Edge {
	#[serde(skip)]
	pub target_va: u64,
	pub first: Location,
	pub name: String,
	pub calls: usize,
	pub steps: u64,
}

#[derive(Serialize)]
pub struct Comparison {
	pub count: usize,
	pub rows: Vec<Instance>,
	pub histogram: Vec<(u64, usize)>,
	pub outlier_above: Option<u64>,
	#[serde(skip)]
	pub eligible_count: usize,
	pub callers: Vec<Edge>,
	pub callees: Vec<Edge>,
}

pub(in crate::engine) struct InstanceCache {
	scope: Scope,
	target: u64,
	ordered: bool,
	histogram: Vec<(u64, usize)>,
	outlier_above: Option<u64>,
	eligible_count: usize,
	rows: Vec<Instance>,
	callers: FxHashMap<u64, (Location, Coverage)>,
	callees: FxHashMap<u64, (Location, Coverage)>,
}

impl TraceIndex {
	pub fn instances(
		&self,
		scope: Scope,
		focus: Location,
		ordered: bool,
		offset: usize,
	) -> Result<Comparison> {
		let data = self.workspace()?;
		let target = data.calls.nodes(focus.tid).get(focus.id as usize)
			.ok_or_else(|| CortexError::InvalidArg("Unknown function".into()))?
			.target_va;
		self.target_profile(scope, target, ordered, offset, 100)
	}

	pub fn target_profile(
		&self,
		scope: Scope,
		target: u64,
		ordered: bool,
		offset: usize,
		count: usize,
	) -> Result<Comparison> {
		let data = self.workspace()?;
		let get = |at: Location| data.calls.nodes(at.tid).get(at.id as usize);
		let mut cache = self.instances.lock().unwrap();
		if cache
			.as_ref()
			.is_none_or(|c| c.scope != scope || c.target != target || c.ordered != ordered)
		{
			let mut rows = Vec::<Instance>::new();
			let mut histogram = std::collections::BTreeMap::new();
			let mut callers = FxHashMap::default();
			let mut callees = FxHashMap::default();
			let mut ancestors = Vec::<(Location, usize)>::new();
			self.visit_calls(scope, |nodes, n, own, total| {
				let parent = n.parent_id.map(|id| &nodes[id as usize]);
				while ancestors.last().is_some_and(|(at, _)| {
					at.tid != n.tid || nodes[at.id as usize].end_step < n.start_step
				}) {
					ancestors.pop();
				}
				if let Some(p) = parent.filter(|p| p.target_va == target) {
					callees
						.entry(n.target_va)
						.or_insert_with(|| (n.into(), Coverage::default()))
						.1
						.add(n, total);
					if let Some((_, idx)) = ancestors.last().filter(|(at, _)| at.id == p.id) {
						rows[*idx].children += 1;
					}
				}
				if n.target_va == target {
					if let Some(p) = parent {
						callers
							.entry(p.target_va)
							.or_insert_with(|| (p.into(), Coverage::default()))
							.1
							.add(n, total);
					}
					let lower = if total == 0 { 0 } else { 1u64 << total.ilog2() };
					*histogram.entry(lower).or_insert(0) += 1;
					ancestors.push((n.into(), rows.len()));
					rows.push(Instance {
						at: n.into(),
						start: n.start_step,
						own,
						total,
						children: 0,
						full: total == n.total_steps,
					});
				}
			})?;
			if ordered {
				rows.sort_unstable_by_key(|r| (std::cmp::Reverse(r.total), r.at.tid, r.at.id));
			}
			let mut lengths: Vec<_> = rows
				.iter()
				.filter(|r| r.full && r.total > 0)
				.map(|r| r.total)
				.collect();
			let outlier_above = (lengths.len() >= 4).then(|| {
				let n = lengths.len();
				let q1 = *lengths.select_nth_unstable(n / 4).1;
				let q3 = *lengths.select_nth_unstable(3 * n / 4).1;
				q3.saturating_add(((q3 - q1) as u128 * 3 / 2).min(u64::MAX as u128) as u64)
			});
			*cache = Some(InstanceCache {
				histogram: histogram.into_iter().collect(),
				outlier_above,
				eligible_count: lengths.len(),
				scope,
				target,
				ordered,
				rows,
				callers,
				callees,
			});
		}
		let c = cache.as_ref().unwrap();
		let names = self.names.read().unwrap();
		let edges = |map: &FxHashMap<u64, (Location, Coverage)>| {
			let mut edges: Vec<_> = map
				.values()
				.filter_map(|(at, v)| {
					let n = get(*at)?;
					Some(Edge {
						target_va: n.target_va,
						first: *at,
						name: names.name(n).into(),
						calls: v.count,
						steps: v.total,
					})
				})
				.collect();
			edges.sort_unstable_by_key(|e| (std::cmp::Reverse(e.steps), e.target_va, e.first.tid, e.first.id));
			edges
		};
		let rows = c.rows.iter().skip(offset).take(count).cloned().collect();
		Ok(Comparison {
			count: c.rows.len(),
			rows,
			histogram: c.histogram.clone(),
			outlier_above: c.outlier_above,
			eligible_count: c.eligible_count,
			callers: edges(&c.callers),
			callees: edges(&c.callees),
		})
	}
}
