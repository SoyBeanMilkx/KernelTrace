pub(crate) mod registers;
pub mod branch;
pub mod flow;
pub mod mem;
pub mod syscall;

use yaxpeax_arch::{Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::InstDecoder;

pub const REG_NAMES: [&str; 33] = [
	"X0", "X1", "X2", "X3", "X4", "X5", "X6", "X7",
	"X8", "X9", "X10", "X11", "X12", "X13", "X14", "X15",
	"X16", "X17", "X18", "X19", "X20", "X21", "X22", "X23",
	"X24", "X25", "X26", "X27", "X28", "FP", "LR", "SP", "NZCV",
];

pub fn reg_name(idx: usize) -> &'static str {
	REG_NAMES.get(idx).copied().unwrap_or("?")
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Disasm {
	pub mnemonic: String,
	pub operands: String,
}

pub fn disassemble(insn: u32) -> Disasm {
	let decoder = InstDecoder::default();
	let bytes = insn.to_le_bytes();
	let mut reader = U8Reader::new(&bytes);
	match decoder.decode(&mut reader) {
		Ok(inst) => {
			let full = inst.to_string();
			if let Some((m, ops)) = full.split_once(' ') {
				Disasm {
					mnemonic: m.to_string(),
					operands: ops.trim().to_string(),
				}
			} else {
				Disasm {
					mnemonic: full,
					operands: String::new(),
				}
			}
		}
		Err(_) => Disasm {
			mnemonic: ".word".to_string(),
			operands: format!("0x{insn:08x}"),
		},
	}
}
