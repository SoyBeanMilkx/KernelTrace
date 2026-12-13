mod memory;
mod registers;

use super::index::{TraceIndex, Workspace};
use super::parsed::ParsedRow;
use crate::error::{CortexError, Result};
use serde::{Deserialize, Serialize};

const PAGE_HITS: usize = 100;
const BLOCK_BUDGET: usize = 32;

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
	All,
	Read,
	Write,
	Snapshot,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Query {
	Register { step: u64, register: u8, source: bool, after: bool },
	Memory { address: String, length: u64, access: Access },
}

#[derive(Serialize)]
pub struct Hit {
	pub step: u64,
	pub pc: String,
	pub instruction: String,
	pub function: String,
	pub kind: &'static str,
	pub access: Option<AccessDetail>,
}

#[derive(Serialize)]
pub struct AccessDetail {
	pub address: String,
	pub size: u8,
	pub value: Option<String>,
	pub confidence: crate::model::Confidence,
}

#[derive(Default, Serialize)]
pub struct Page {
	pub hits: Vec<Hit>,
	pub next: Option<u64>,
	pub reason: Option<&'static str>,
	pub stop: Option<u64>,
}

impl Page {
	fn finish(mut self, reason: &'static str) -> Self {
		self.reason = Some(reason);
		self
	}
}

fn hit(data: &Workspace, tid: u32, step: u64, row: &ParsedRow, kind: &'static str) -> Hit {
	let op = &data.assembly[&row.insn];
	Hit {
		step,
		pc: format!("{:#x}", row.pc),
		kind,
		instruction: format!("{} {}", op.mnemonic, op.operands).trim_end().to_owned(),
		function: data.calls.name(tid, row.call).unwrap_or("").to_owned(),
		access: None,
	}
}

impl TraceIndex {
	pub fn references(&self, tid: u32, query: Query, cursor: Option<u64>) -> Result<Page> {
		let data = self.workspace()?;
		let thread =
			data.threads.get(&tid).ok_or_else(|| CortexError::InvalidArg("Unknown thread".into()))?;
		match query {
			Query::Register { step, register, source, after } => {
				if register > 32 || step >= thread.count {
					return Err(CortexError::InvalidArg("Invalid register or origin step".into()));
				}
				registers::search(data, tid, step, register, source, after, cursor)
			}
			Query::Memory { address, length, access } => {
				let start = u64::from_str_radix(address.trim_start_matches("0x"), 16)
					.map_err(|_| CortexError::InvalidArg("Invalid address".into()))?;
				let last = length
					.checked_sub(1)
					.and_then(|n| start.checked_add(n))
					.ok_or_else(|| CortexError::InvalidArg("Invalid address range".into()))?;
				memory::search(data, tid, start, last, access, cursor.unwrap_or(0))
			}
		}
	}
}
