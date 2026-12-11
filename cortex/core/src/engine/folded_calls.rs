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

pub(super) struct FoldedCalls {
	pub ids: Vec<u32>,
	pub last_child: Vec<u32>,
	pub hidden: Vec<u32>,
}

impl FoldedCalls {
	pub fn new(nodes: &[CallNode]) -> Self {
		let mut last_child: Vec<_> = (0..nodes.len() as u32).collect();
		let mut hidden = vec![0; nodes.len()];
		let mut ids = Vec::new();
		for node in nodes.iter().rev() {
			let i = node.id as usize;
			if let Some(parent) = node.parent_id {
				let p = parent as usize;
				if node.is_external && last_child[i] == node.id {
					hidden[p] += 1 + hidden[i];
					continue;
				}
				last_child[p] = last_child[p].max(node.id);
			}
			ids.push(node.id);
		}
		ids.reverse();
		Self {
			ids,
			last_child,
			hidden,
		}
	}

	pub fn locate(&self, nodes: &[CallNode], mut id: u32) -> Option<usize> {
		loop {
			match self.ids.binary_search(&id) {
				Ok(index) => return Some(index),
				Err(_) => id = nodes.get(id as usize)?.parent_id?,
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn folds_library_subtrees_and_keeps_callback_paths() {
		let layout = [
			(None, false),
			(Some(0), true),
			(Some(1), true),
			(Some(0), true),
			(Some(3), false),
			(Some(3), true),
			(Some(0), true),
			(None, false),
		];
		let nodes: Vec<_> = layout
			.into_iter()
			.enumerate()
			.map(|(id, (parent_id, is_external))| CallNode {
				id: id as u32,
				parent_id,
				is_external,
				tid: 1,
				invocation_id: 0,
				name: String::new(),
				module: String::new(),
				target_va: 0,
				target_offset: None,
				depth: 0,
				start_step: 0,
				end_step: 0,
				self_steps: 0,
				total_steps: 0,
				args: [0; 4],
				ret_val: None,
			})
			.collect();
		let view = FoldedCalls::new(&nodes);
		assert_eq!(view.ids, [0, 3, 4, 7]);
		assert_eq!((view.hidden[0], view.hidden[3]), (3, 1));
		assert_eq!((view.last_child[0], view.last_child[3]), (3, 4));
		assert_eq!(view.locate(&nodes, 2), Some(0));
		assert_eq!(view.locate(&nodes, 5), Some(1));
		assert_eq!(view.locate(&nodes, 4), Some(2));
		assert_eq!(view.locate(&nodes, 8), None);
	}
}
