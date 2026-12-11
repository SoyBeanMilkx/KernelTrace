use crate::error::{CortexError, Result};
use capstone::{RegId, prelude::*};
use rustc_hash::FxHashMap;

#[derive(Clone, Copy)]
pub(crate) struct Effects {
	pub reads: u64,
	pub writes: u64,
	pub narrow_reads: u64,
	pub narrow_writes: u64,
}

pub(crate) struct RegisterAccess {
	decoder: Capstone,
	cache: FxHashMap<u32, Option<Effects>>,
}

impl RegisterAccess {
	pub fn new() -> Result<Self> {
		let decoder = Capstone::new()
			.arm64()
			.mode(arch::arm64::ArchMode::Arm)
			.detail(true)
			.build()
			.map_err(|e| CortexError::InvalidArg(e.to_string()))?;
		Ok(Self { decoder, cache: FxHashMap::default() })
	}

	pub fn masks(&mut self, word: u32) -> Option<(u64, u64)> {
		self.effects(word).map(|e| (e.reads, e.writes))
	}

	pub fn effects(&mut self, word: u32) -> Option<Effects> {
		*self.cache.entry(word).or_insert_with(|| effects(&self.decoder, word))
	}
}

fn mask(cs: &Capstone, registers: &[RegId]) -> (u64, u64) {
	let (mut all, mut wide) = (0, 0);
	for &r in registers {
		let Some(name) = cs.reg_name(r) else { continue };
		let index = match name.as_str() {
			"fp" => 29,
			"lr" => 30,
			"sp" | "wsp" => 31,
			"nzcv" => 32,
			s => match s.strip_prefix(['x', 'w']).and_then(|n| n.parse::<u8>().ok()).filter(|&n| n <= 30) {
				Some(n) => n,
				None => continue,
			},
		};
		all |= 1 << index;
		if !name.starts_with('w') {
			wide |= 1 << index;
		}
	}
	(all, all & !wide)
}

fn effects(cs: &Capstone, word: u32) -> Option<Effects> {
	let instructions = cs.disasm_count(&word.to_le_bytes(), 0, 1).ok()?;
	let insn = instructions.first()?;
	let detail = cs.insn_detail(insn).ok()?;
	let (mut reads, mut narrow_reads) = mask(cs, detail.regs_read());
	let (mut writes, narrow_writes) = mask(cs, detail.regs_write());
	const NZCV: u64 = 1 << 32;
	// Capstone reports the underlying destination as a write on compare aliases
	// and omits several implicit/system and atomic register operands.
	match insn.mnemonic()? {
		"cmp" | "cmn" | "tst" => {
			reads |= writes & !NZCV;
			narrow_reads |= narrow_writes;
			writes = NZCV;
		}
		"cbz" | "cbnz" => reads &= !NZCV,
		"ret" => reads |= 1 << ((word >> 5) & 31),
		"mrs" if word & !31 == 0xd53b4200 => reads |= NZCV,
		"msr" if word & !31 == 0xd51b4200 => writes |= NZCV,
		name if name.starts_with("cas") => {
			let expected = (word >> 16) & 31;
			let desired = word & 31;
			let gp = |r: u32| if r < 31 { 1u64 << r } else { 0 };
			let pair = name.starts_with("casp");
			let registers = |r| gp(r) | if pair { gp(r + 1) } else { 0 };
			reads |= registers(expected) | registers(desired);
			writes |= registers(expected);
		}
		_ if word & 0x3f20_0c00 == 0x3820_0000 => {
			let src = (word >> 16) & 31;
			let dst = word & 31;
			if src != 31 {
				reads |= 1 << src;
			}
			if dst != 31 {
				writes |= 1 << dst;
			}
		}
		_ => {}
	}
	Some(Effects { reads, writes, narrow_reads, narrow_writes })
}
