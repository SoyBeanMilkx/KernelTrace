use super::callgraph::CallGraphBuilder;
use super::folded_calls::CallLocation;
use crate::model::CallNode;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallSort {
	#[default]
	Call,
	Name,
	Steps,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallSearchRequest {
	pub tid: u32,
	pub query: String,
	pub fold_libraries: bool,
	#[serde(default)]
	pub sort: CallSort,
	pub start: usize,
	pub count: usize,
	#[serde(default)]
	pub stride: usize,
	pub call_id: Option<u32>,
	pub range: Option<[u64; 2]>,
}

#[derive(Default)]
pub(super) struct CallSearch {
	revision: u64,
	tid: u32,
	folded: bool,
	query: Option<String>,
	range: Option<[u64; 2]>,
	sort: CallSort,
	ordinals: Vec<u32>,
	ids: Vec<u32>,
}

#[derive(Serialize)]
pub struct CallSearchPage<T = CallNode> {
	pub count: usize,
	pub location: Option<CallLocation>,
	pub rows: Vec<T>,
}

impl CallSearch {
	pub fn update(
		&mut self,
		calls: &CallGraphBuilder,
		request: &CallSearchRequest,
		names: &super::annotations::Names,
	) {
		let (tid, folded, sort, range) = (
			request.tid,
			request.fold_libraries,
			request.sort,
			request.range,
		);
		let query = request.query.trim().to_lowercase();
		if self.range == range
			&& self.revision == names.revision
			&& self.tid == tid
			&& self.folded == folded
			&& self.sort == sort
			&& self.query.as_ref() == Some(&query)
		{
			return;
		}
		let nodes = calls.nodes(tid);
		let mut symbols = FxHashMap::default();
		let mut ids = Vec::new();
		let visit = |id: u32| {
			let node = &nodes[id as usize];
			if range.is_some_and(|[start, end]| node.start_step >= end || node.end_step < start) {
				return;
			}
			if query.is_empty() {
				ids.push(id);
				return;
			}
			let module = node.module.as_str();
			let name = names.name(node);
			let matches = symbols.entry((module, name)).or_insert_with(|| {
				if module.is_empty()
					|| name
						.strip_prefix(module)
						.is_some_and(|s| s.starts_with('!'))
				{
					name.to_lowercase().contains(&query)
				} else {
					format!("{module}!{name}").to_lowercase().contains(&query)
				}
			});
			if *matches {
				ids.push(id);
			}
		};
		if folded {
			if let Some(view) = calls.folded(tid) {
				view.ids.iter().copied().for_each(visit);
			}
		} else {
			(0..nodes.len() as u32).for_each(visit);
		}
		match sort {
			CallSort::Call => {}
			CallSort::Name => {
				let mut ranks = FxHashMap::default();
				for &id in &ids {
					ranks.entry(names.name(&nodes[id as usize])).or_insert(0u32);
				}
				let mut ordered: Vec<_> = ranks
					.keys()
					.map(|&name| (name.to_lowercase(), name))
					.collect();
				ordered.sort_unstable();
				for (rank, (_, name)) in ordered.into_iter().enumerate() {
					ranks.insert(name, rank as u32);
				}
				ids.sort_by_cached_key(|&id| ranks[names.name(&nodes[id as usize])]);
			}
			CallSort::Steps => {
				ids.sort_by_cached_key(|&id| Reverse(nodes[id as usize].total_steps));
			}
		}
		let mut ordinals = Vec::new();
		if sort != CallSort::Call && ids.len() > 4096 {
			ordinals.resize(nodes.len(), u32::MAX);
			for (ordinal, &id) in ids.iter().enumerate() {
				ordinals[id as usize] = ordinal as u32;
			}
		}
		*self = Self {
			revision: names.revision,
			tid,
			folded,
			query: Some(query),
			range,
			sort,
			ordinals,
			ids,
		};
	}

	pub fn page<T>(
		&self,
		calls: &CallGraphBuilder,
		start: usize,
		count: usize,
		stride: usize,
		call_id: Option<u32>,
		row: impl FnMut(CallNode) -> T,
	) -> CallSearchPage<T> {
		let location = call_id.and_then(|id| {
			let id = if self.folded && self.query.as_deref() == Some("") {
				calls.folded_position(self.tid, Some(id)).location?.id
			} else {
				id
			};
			let ordinal = if self.sort == CallSort::Call {
				self.ids.binary_search(&id).ok()?
			} else if self.ordinals.is_empty() {
				self.ids.iter().position(|&candidate| candidate == id)?
			} else {
				let &ordinal = self.ordinals.get(id as usize).filter(|&&i| i != u32::MAX)?;
				ordinal as usize
			};
			Some(CallLocation {
				ordinal,
				id,
				depth: if self.folded {
					calls.folded(self.tid)?.depths[id as usize]
				} else {
					calls.nodes(self.tid)[id as usize].depth
				},
			})
		});
		let rows = self
			.ids
			.get(start..)
			.unwrap_or_default()
			.iter()
			.step_by(stride.max(1))
			.take(count)
			.filter_map(|&id| calls.node(self.tid, id))
			.map(row)
			.collect();
		CallSearchPage {
			count: self.ids.len(),
			location,
			rows,
		}
	}
}
