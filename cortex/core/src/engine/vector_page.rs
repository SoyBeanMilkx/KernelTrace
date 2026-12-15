use super::parsed::ParsedRow;
use crate::error::{CortexError, Result};
use crate::format::vectors::VectorState;
use bincode::Options;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAGIC: &[u8] = b"QV01";

#[derive(Default)]
pub(super) struct VectorPage {
	last: Option<Arc<VectorState>>,
	changes: Vec<Change>,
}

#[derive(Serialize, Deserialize)]
struct Change {
	row: u16,
	valid: u32,
	mask: u64,
	values: Vec<u64>,
}

impl VectorPage {
	pub fn push(&mut self, row: usize, state: Option<&Arc<VectorState>>) {
		let Some(state) = state else {
			return;
		};
		if self.last.as_ref().is_some_and(|prev| Arc::ptr_eq(prev, state)) {
			return;
		}
		let mut change = Change { row: row as u16, valid: state.valid, mask: 0, values: Vec::new() };
		for (i, &word) in state.words.as_flattened().iter().enumerate() {
			if word != self.last.as_ref().map_or(0, |prev| prev.words.as_flattened()[i]) {
				change.mask |= 1 << i;
				change.values.push(word);
			}
		}
		self.changes.push(change);
		self.last = Some(state.clone());
	}

	pub fn write(self, bytes: &mut Vec<u8>) -> Result<()> {
		if !self.changes.is_empty() {
			bytes.extend_from_slice(MAGIC);
			bincode::DefaultOptions::new().serialize_into(bytes, &self.changes)
				.map_err(|e| CortexError::InvalidFormat(e.to_string()))?;
		}
		Ok(())
	}

	pub fn read(bytes: &[u8], rows: &mut [ParsedRow], expand: bool) -> Result<()> {
		if bytes.is_empty() {
			return Ok(());
		}
		let invalid = || CortexError::InvalidFormat("Invalid Q/V data in trace block".into());
		let bytes = bytes.strip_prefix(MAGIC).ok_or_else(invalid)?;
		let changes: Vec<Change> = bincode::DefaultOptions::new().with_limit(bytes.len() as u64)
			.deserialize(bytes).map_err(|_| invalid())?;
		if changes.is_empty() || changes.len() > rows.len() {
			return Err(invalid());
		}
		let mut state = VectorState::default();
		let mut changes = changes.into_iter().peekable();
		while let Some(mut change) = changes.next() {
			let first = usize::from(change.row);
			let end = changes.peek().map_or(rows.len(), |c| usize::from(c.row));
			if first >= end || end > rows.len() || change.values.len() != change.mask.count_ones() as usize {
				return Err(invalid());
			}
			if !expand {
				continue;
			}
			state.valid = change.valid;
			for value in change.values {
				state.words.as_flattened_mut()[change.mask.trailing_zeros() as usize] = value;
				change.mask &= change.mask - 1;
			}
			let snapshot = Arc::new(state.clone());
			for row in &mut rows[first..end] {
				row.vectors = Some(snapshot.clone());
			}
		}
		Ok(())
	}
}
