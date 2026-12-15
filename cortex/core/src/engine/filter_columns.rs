use super::index::Workspace;
use super::parsed::ParsedRow;
use rustc_hash::FxHashSet;

const PREFIX_DIGITS: u32 = 6;
const WORDS: usize = 32;
const HEADER_BYTES: usize = 8 + 4 + 8 + 4;
const TARGET: u8 = 0;
const SERVICE: u8 = 1;
const SERVICE_NUMBER: u8 = 2;

fn digits(value: u64) -> u32 {
	16 - (value | 1).leading_zeros() / 4
}

fn prefix_slot(value: u64, length: u32) -> (usize, u64) {
	let head = value >> ((length - PREFIX_DIGITS) * 4);
	let hash = (head as u32).wrapping_mul(0x9e3779b9) >> (32 - (WORDS * 64).ilog2());
	(hash as usize / 64, 1 << (hash % 64))
}

fn opcode_bit(insn: u32) -> u64 {
	1 << (insn.wrapping_mul(0x9e3779b9) >> 26)
}

#[derive(Clone, Copy)]
enum Number {
	None,
	Any,
	Prefix(u64, u32),
	Substring(u64, u32),
}

impl Number {
	fn parse(text: &str) -> Self {
		if matches!(text, "0" | "0x" | "x") {
			return Self::Any;
		}
		let prefix = text.strip_prefix("0x").or_else(|| text.strip_prefix('x'));
		let hex = prefix.unwrap_or(text);
		if hex.is_empty() || hex.len() > 16 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
			return Self::None;
		}
		let value = u64::from_str_radix(hex, 16).unwrap();
		if prefix.is_some() {
			Self::Prefix(value, hex.len() as u32)
		} else {
			Self::Substring(value, hex.len() as u32)
		}
	}

	fn matches(self, mut value: u64) -> bool {
		match self {
			Self::None => false,
			Self::Any => true,
			Self::Prefix(prefix, length) => {
				let n = digits(value);
				n >= length && value >> ((n - length) * 4) == prefix
			}
			Self::Substring(pattern, length) => {
				let mask = u64::MAX >> (64 - length * 4);
				for _ in length..=digits(value) {
					if value & mask == pattern {
						return true;
					}
					value >>= 4;
				}
				false
			}
		}
	}
}

pub(super) struct Query<'a> {
	text: &'a str,
	base: u64,
	number: Number,
	registers: u64,
	opcodes: FxHashSet<u32>,
	opcode_bits: u64,
	jni: FxHashSet<u64>,
	restored: FxHashSet<String>,
}

impl<'a> Query<'a> {
	pub fn new(text: &'a str, base: u64) -> Self {
		let registers = crate::arm64::REG_NAMES
			.iter()
			.enumerate()
			.filter(|(_, name)| name.to_lowercase().contains(text))
			.fold(0, |mask, (id, _)| mask | (1u64 << id));
		Self {
			text,
			base,
			number: Number::parse(text),
			registers,
			opcodes: FxHashSet::default(),
			opcode_bits: 0,
			jni: FxHashSet::default(),
			restored: FxHashSet::default(),
		}
	}

	pub fn prepare(&mut self, data: &Workspace, tid: u32, start: u64, end: u64) {
		let text = self.text;
		self.opcodes = data
			.assembly
			.iter()
			.filter(|(_, op)| op.mnemonic.contains(text) || op.operands.to_lowercase().contains(text))
			.map(|(&insn, _)| {
				self.opcode_bits |= opcode_bit(insn);
				insn
			})
			.collect();
		self.restored = data.calls.restored.iter()
			.filter(|(_, name)| name.to_lowercase().contains(text))
			.map(|(raw, _)| raw.to_lowercase())
			.collect();
		self.jni = data
			.calls
			.jni_calls_before(tid, end)
			.filter(|(step, node, alias)| *step >= start && (node.name.to_lowercase().contains(text) || alias.to_lowercase().contains(text)))
			.map(|(step, _, _)| step)
			.collect();
	}

	fn pc(&self, pc: u64) -> bool {
		self.number.matches(pc) || self.number.matches(pc.saturating_sub(self.base))
	}

	pub fn matches(&self, data: &Workspace, tid: u32, row: &ParsedRow, step: u64) -> bool {
		let op = &data.assembly[&row.insn];
		op.mnemonic.contains(self.text)
			|| op.operands.to_lowercase().contains(self.text)
			|| self.pc(row.pc)
			|| row.target.as_ref().is_some_and(|s| {
				s.to_lowercase().contains(self.text)
					|| data.calls.restored.get(s).is_some_and(|name| name.to_lowercase().contains(self.text))
					|| data.calls.jni_display(tid, step).is_some_and(|name| name.to_lowercase().contains(self.text))
					|| data.calls.jni_label(tid, step).is_some_and(|alias| alias.to_lowercase().contains(self.text))
			}) || row
			.svc
			.as_ref()
			.is_some_and(|s| s.name.contains(self.text) || s.number.to_string() == self.text)
			|| row.changes.iter().any(|&(id, v)| self.registers & (1 << id) != 0 || self.number.matches(v))
			|| row
				.mem
				.iter()
				.any(|m| self.number.matches(m.addr) || m.value.is_some_and(|v| self.number.matches(v)))
	}
}

#[derive(Default)]
pub(super) struct Summary {
	prefixes: [u64; WORDS],
	opcodes: u64,
	registers: u64,
	text: bool,
	hex_text: bool,
}

impl Summary {
	fn insert(&mut self, value: u64) {
		let length = digits(value);
		if length >= PREFIX_DIGITS {
			let (slot, bit) = prefix_slot(value, length);
			self.prefixes[slot] |= bit;
		}
	}

	pub fn possible(&self, query: &Query) -> bool {
		if self.opcodes & query.opcode_bits != 0 || self.registers & query.registers != 0 {
			return true;
		}
		if let Number::Prefix(value, length) = query.number
			&& length >= PREFIX_DIGITS
		{
			let (slot, bit) = prefix_slot(value, length);
			return self.prefixes[slot] & bit != 0 || self.hex_text || (self.text && (!query.jni.is_empty() || !query.restored.is_empty()));
		}
		self.text || !matches!(query.number, Number::None)
	}
}

#[derive(Default)]
pub(super) struct Builder {
	base: u64,
	summary: Summary,
	pc: Vec<u8>,
	insn: Vec<u8>,
	registers: Vec<u8>,
	lengths: Vec<u8>,
	values: Vec<u8>,
	texts: Vec<u8>,
}

pub(super) struct Packed {
	pub summary: Summary,
	pub bytes: Vec<u8>,
	pub raw_len: usize,
}

impl Builder {
	pub fn new(base: u64, count: usize) -> Self {
		Self {
			base,
			pc: Vec::with_capacity((HEADER_BYTES + 8) * count),
			insn: Vec::with_capacity(4 * count),
			registers: Vec::with_capacity(8 * count),
			lengths: Vec::with_capacity(4 * count),
			values: Vec::with_capacity(8 * count),
			..Self::default()
		}
	}

	fn text(&mut self, index: u16, kind: u8, text: &str) {
		self.summary.text = true;
		self.summary.hex_text |= text.contains('x');
		self.texts.extend(index.to_le_bytes());
		self.texts.push(kind);
		self.texts.extend((text.len() as u32).to_le_bytes());
		self.texts.extend(text.as_bytes());
	}

	fn value(&mut self, v: u64) {
		self.summary.insert(v);
		self.values.extend(v.to_le_bytes());
	}

	pub fn push(&mut self, row: &ParsedRow) {
		let index = (self.pc.len() / 8) as u16;
		self.pc.extend(row.pc.to_le_bytes());
		self.insn.extend(row.insn.to_le_bytes());
		self.summary.insert(row.pc);
		self.summary.insert(row.pc.saturating_sub(self.base));
		self.summary.opcodes |= opcode_bit(row.insn);
		let start = self.values.len();
		let mut mask = 0u64;
		for &(id, v) in &row.changes {
			mask |= 1 << id;
			self.value(v);
		}
		self.summary.registers |= mask;
		self.registers.extend(mask.to_le_bytes());
		for access in &row.mem {
			self.value(access.addr);
			if let Some(v) = access.value {
				self.value(v);
			}
		}
		self.lengths.extend(((self.values.len() - start) as u32).to_le_bytes());
		if let Some(name) = &row.target {
			self.text(index, TARGET, &name.to_lowercase());
		}
		if let Some(svc) = &row.svc {
			self.text(index, SERVICE, &svc.name);
			self.text(index, SERVICE_NUMBER, &svc.number.to_string());
		}
	}

	pub fn pack(self) -> Packed {
		let mut raw = self.pc;
		raw.reserve(
			self.insn.len()
				+ self.registers.len()
				+ self.lengths.len()
				+ self.values.len()
				+ self.texts.len(),
		);
		for column in [self.insn, self.registers, self.lengths, self.values, self.texts] {
			raw.extend(column);
		}
		Packed { summary: self.summary, bytes: lz4_flex::block::compress(&raw), raw_len: raw.len() }
	}
}

pub(super) fn scan(raw: &[u8], count: usize, base: u64, query: &Query, bits: &mut [u64]) -> Option<()> {
	let (headers, mut values) = raw.split_at_checked(count * HEADER_BYTES)?;
	let (pcs, headers) = headers.split_at(count * 8);
	let (ops, headers) = headers.split_at(count * 4);
	let (registers, lengths) = headers.split_at(count * 8);
	let pcs = pcs.as_chunks::<8>().0;
	let ops = ops.as_chunks::<4>().0;
	let registers = registers.as_chunks::<8>().0;
	let lengths = lengths.as_chunks::<4>().0;
	let mut found = [0u64; super::index::TRACE_PAGE_SIZE / 64];
	for i in 0..count {
		let size = u32::from_le_bytes(lengths[i]) as usize;
		let (numbers, rest) = values.split_at_checked(size)?;
		values = rest;
		if bits.get(i / 64).is_none_or(|w| w & (1 << (i % 64)) == 0) {
			continue;
		}
		if (query.registers != 0 && query.registers & u64::from_le_bytes(registers[i]) != 0)
			|| (!query.opcodes.is_empty() && query.opcodes.contains(&u32::from_le_bytes(ops[i])))
			|| (!matches!(query.number, Number::None)
				&& (query.pc(u64::from_le_bytes(pcs[i]))
					|| numbers
						.as_chunks::<8>()
						.0
						.iter()
						.any(|&n| query.number.matches(u64::from_le_bytes(n)))))
		{
			found[i / 64] |= 1 << (i % 64);
		}
	}
	let mut texts = values;
	while !texts.is_empty() {
		let (header, tail) = texts.split_at_checked(7)?;
		let i = u16::from_le_bytes(header[..2].try_into().ok()?) as usize;
		let size = u32::from_le_bytes(header[3..].try_into().ok()?) as usize;
		let (name, rest) = tail.split_at_checked(size)?;
		texts = rest;
		let name = std::str::from_utf8(name).ok()?;
		let matched = match header[2] {
			TARGET => name.contains(query.text) || query.restored.contains(name) || query.jni.contains(&(base + i as u64)),
			SERVICE => name.contains(query.text),
			SERVICE_NUMBER => name == query.text,
			_ => return None,
		};
		if i >= count {
			return None;
		}
		if matched {
			found[i / 64] |= 1 << (i % 64);
		}
	}
	for (word, matched) in bits.iter_mut().zip(found) {
		*word &= matched;
	}
	Some(())
}
