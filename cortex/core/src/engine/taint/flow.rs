use crate::arm64::reg_name;
use rustc_hash::FxHashMap;
use serde::Serialize;
use smallvec::{SmallVec, smallvec};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Byte {
	Reg(u8, u8),
	Mem(u64),
}

impl Byte {
	pub fn offset(self, n: u8) -> Self {
		match self {
			Self::Reg(r, i) => Self::Reg(r, i + n),
			Self::Mem(a) => Self::Mem(a.wrapping_add(u64::from(n))),
		}
	}
}

#[derive(Clone, Copy)]
pub(super) struct Span(pub Byte, pub u8);

impl Span {
	pub fn reg(r: u8, size: u8) -> Self {
		Self(Byte::Reg(r, 0), if r == 32 { 1 } else { size })
	}

	pub fn slice(self, offset: u8, size: u8) -> Self {
		Self(self.0.offset(offset), size)
	}

	fn bytes(self) -> impl Iterator<Item = Byte> {
		(0..self.1).map(move |n| self.0.offset(n))
	}

	fn label(self) -> String {
		match self.0 {
			Byte::Reg(32, _) => "NZCV".into(),
			Byte::Reg(r, 0) if self.1 == 8 => reg_name(r.into()).into(),
			Byte::Reg(r, 0) if self.1 == 4 && r < 31 => format!("W{r}"),
			Byte::Reg(r, i) => format!("{}[{}:{}]", reg_name(r.into()), i, i + self.1),
			Byte::Mem(a) => format!("[{a:#x} · {} B]", self.1),
		}
	}
}

pub(super) type Inputs = SmallVec<[Span; 3]>;

pub(super) struct Transfer {
	pub inputs: Inputs,
	pub output: Option<Span>,
	pub label: &'static str,
	lanes: bool,
	lookup: bool,
}

impl Transfer {
	pub fn copy(input: Span, output: Span) -> Self {
		Self::lanes(smallvec![input], output)
	}
	pub fn lanes(inputs: Inputs, output: Span) -> Self {
		debug_assert!(inputs.iter().all(|s| s.1 == output.1));
		Self { inputs, output: Some(output), label: "", lanes: true, lookup: false }
	}
	pub fn value(inputs: Inputs, output: Span, label: &'static str) -> Self {
		Self { inputs, output: Some(output), label, lanes: false, lookup: false }
	}
	pub fn lookup(input: Span, output: Span) -> Self {
		Self { inputs: smallvec![input], output: Some(output), label: "", lanes: false, lookup: true }
	}

	pub fn sink(inputs: Inputs, label: &'static str) -> Self {
		Self { inputs, output: None, label, lanes: false, lookup: false }
	}
}

#[derive(Serialize)]
pub struct Edge {
	pub from: String,
	pub to: String,
	pub via: Vec<Option<u64>>,
	#[serde(skip_serializing_if = "Option::is_none")]
	pub relation: Option<&'static str>,
}

type Owners = SmallVec<[Option<u64>; 1]>;

#[derive(Default)]
pub(super) struct Frontier {
	marks: FxHashMap<Byte, Owners>,
}

impl Frontier {
	pub fn seed(&mut self, byte: Byte) {
		self.marks.insert(byte, smallvec![None]);
	}
	pub fn empty(&self) -> bool {
		self.marks.is_empty()
	}
	pub fn tracks(&self, span: Span) -> bool {
		span.bytes().any(|b| self.marks.contains_key(&b))
	}

	pub fn has_memory(&self) -> bool {
		self.marks.keys().any(|b| matches!(b, Byte::Mem(_)))
	}

	pub fn memory_spans(&self, base: u64, len: u64) -> Vec<(u64, u8)> {
		let offsets: Vec<_> = if len <= self.marks.len() as u64 {
			(0..len).filter(|i| self.marks.contains_key(&Byte::Mem(base + *i))).collect()
		} else {
			let mut offsets: Vec<_> = self
				.marks
				.keys()
				.filter_map(|byte| match byte {
					Byte::Mem(addr) => addr.checked_sub(base).filter(|&offset| offset < len),
					Byte::Reg(_, _) => None,
				})
				.collect();
			offsets.sort_unstable();
			offsets
		};
		let mut spans = Vec::<(u64, u8)>::new();
		for offset in offsets {
			if let Some((start, size)) = spans.last_mut()
				&& *size < u8::MAX
				&& offset - *start == u64::from(*size)
			{
				*size += 1;
			} else {
				spans.push((offset, 1));
			}
		}
		spans
	}

	pub fn apply(&mut self, step: u64, transfers: &[Transfer], forward: bool) -> Vec<Edge> {
		let mut add = SmallVec::<[Byte; 16]>::new();
		let mut edges = Vec::new();
		for t in transfers {
			let mut via = BTreeSet::new();
			if t.lanes {
				let out = t.output.unwrap();
				for &input in &t.inputs {
					let (from, to) = if forward { (input, out) } else { (out, input) };
					for (src, dst) in from.bytes().zip(to.bytes()) {
						if let Some(parents) = self.marks.get(&src) {
							via.extend(parents.iter().copied());
							add.push(dst);
						}
					}
				}
			} else {
				let inspected = if forward { t.inputs.as_slice() } else { t.output.as_slice() };
				for byte in inspected.iter().flat_map(|span| span.bytes()) {
					if let Some(parents) = self.marks.get(&byte) {
						via.extend(parents.iter().copied());
					}
				}
				if !via.is_empty() {
					let propagated = if forward { t.output.as_slice() } else { t.inputs.as_slice() };
					add.extend(propagated.iter().flat_map(|span| span.bytes()));
				}
			}
			if !via.is_empty() {
				edges.push(Edge {
					from: if t.inputs.is_empty() {
						t.label.into()
					} else {
						t.inputs.iter().map(|s| s.label()).collect::<Vec<_>>().join(" + ")
					},
					to: t.output.map_or_else(|| t.label.into(), |s| s.label()),
					via: via.into_iter().collect(),
					relation: t.lookup.then_some("Lookup input"),
				});
			}
		}
		// All reads see the same pre-instruction state, including aliased operands and writeback.
		for byte in transfers.iter().filter_map(|t| t.output).flat_map(|s| s.bytes()) {
			self.marks.remove(&byte);
		}
		for byte in add {
			let marks = self.marks.entry(byte).or_default();
			if marks.last() != Some(&Some(step)) {
				marks.push(Some(step));
			}
		}
		edges
	}
}
