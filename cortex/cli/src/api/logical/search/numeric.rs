use super::*;
use cortex_core::arm64::{integer_operands, reg_name};

pub(super) struct Numeric {
	value: u64,
	before: bool,
	change: bool,
	memory: bool,
	immediate: bool,
	operands: HashMap<u32, u8>,
}

#[derive(Default)]
pub(super) struct Hits {
	pub unknown: bool,
	pub confidence: Option<Confidence>,
	pub items: Vec<Value>,
}

impl Numeric {
	pub fn new(q: &Query) -> Option<Self> {
		if q.s("reg").is_some() {
			return None;
		}
		let source = q.s("numeric_source").unwrap_or("any");
		let include = |s| source == "any" || source == s;
		Some(Self {
			value: q.u("equals")?,
			before: include("register"),
			change: include("change"),
			memory: include("memory"),
			immediate: include("immediate"),
			operands: HashMap::new(),
		})
	}

	pub fn registers(&self) -> bool {
		self.before || self.change
	}

	fn operands(&mut self, insn: u32) -> u8 {
		if self.operands.len() >= 16384 {
			self.operands.clear();
		}
		*self.operands.entry(insn).or_insert_with(|| {
			let mut bits = 0;
			for (i, v) in integer_operands(insn).into_iter().enumerate() {
				if v == Some(self.value) {
					bits |= 1 << i;
				}
			}
			bits
		})
	}

	pub fn matches(&mut self, step: &Step, details: bool) -> Hits {
		let row = step.row;
		let mut hits = Hits { unknown: self.change && !step.after, ..Hits::default() };
		if self.before {
			for (i, &value) in row.regs.iter().enumerate() {
				if value == self.value {
					hits.confidence = Some(Confidence::Derived);
					if details {
						hits.items.push(json!({"source":"register","register":reg_name(i)}));
					}
				}
			}
		}
		if self.change && step.after {
			for delta in &row.deltas {
				if delta.after == self.value && delta.before != delta.after {
					hits.confidence = Some(Confidence::Derived);
					if details {
						hits.items.push(json!({"source":"change","register":delta.name}));
					}
				}
			}
		}
		if self.memory {
			for (i, access) in row.mem.iter().enumerate() {
				if access.value == Some(self.value) {
					if hits.confidence != Some(Confidence::Derived) {
						hits.confidence = Some(access.confidence());
					}
					if details {
						hits.items.push(json!({"source":"memory","access_index":i,"kind":access.kind}));
					}
				}
				hits.unknown |= access.value.is_none();
			}
		}
		if self.immediate && physical::kind(row.insn, row.flags) != "control" {
			let mut bits = self.operands(row.insn);
			while bits != 0 {
				hits.confidence.get_or_insert(Confidence::Observed);
				if details {
					hits.items.push(json!({"source":"immediate","operand_index":bits.trailing_zeros()}));
				}
				bits &= bits - 1;
			}
		}
		hits
	}
}
