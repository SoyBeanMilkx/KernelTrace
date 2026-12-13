use crate::model::CallNode;
use serde::Serialize;

#[derive(Serialize)]
pub struct FoldedCallPosition {
	pub count: usize,
	pub location: Option<CallLocation>,
}

#[derive(Serialize)]
pub struct CallLocation {
	pub ordinal: usize,
	pub id: u32,
	pub depth: u16,
}

#[derive(Serialize)]
pub struct FoldedBranch {
	pub parent_id: Option<u32>,
	pub depth: u16,
}

pub(super) struct FoldedCalls {
	pub ids: Vec<u32>,
	pub last_child: Vec<u32>,
	pub hidden: Vec<u32>,
	parents: Vec<u32>,
	pub depths: Vec<u16>,
}

impl FoldedCalls {
	pub fn new(nodes: &[CallNode]) -> Self {
		let mut view = Self {
			ids: Vec::new(),
			last_child: (0..nodes.len() as u32).collect(),
			hidden: vec![0; nodes.len()],
			parents: Vec::with_capacity(nodes.len()),
			depths: Vec::with_capacity(nodes.len()),
		};
		for node in nodes {
			let parent = node.parent_id.and_then(|id| {
				if nodes[id as usize].is_external { view.parent(id) } else { Some(id) }
			});
			view.parents.push(parent.unwrap_or(u32::MAX));
			view.depths.push(parent.map_or(0, |p| view.depths[p as usize].saturating_add(1)));
			if node.is_external {
				if let Some(p) = parent { view.hidden[p as usize] += 1; }
			} else {
				if let Some(p) = parent { view.last_child[p as usize] = node.id; }
				view.ids.push(node.id);
			}
		}
		view
	}

	pub fn parent(&self, id: u32) -> Option<u32> {
		self.parents.get(id as usize).copied().filter(|&p| p != u32::MAX)
	}

	pub fn locate(&self, nodes: &[CallNode], id: u32) -> Option<usize> {
		let id = if nodes.get(id as usize)?.is_external { self.parent(id)? } else { id };
		self.ids.binary_search(&id).ok()
	}
}
