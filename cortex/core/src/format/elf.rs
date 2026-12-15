use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::error::{CortexError, Result};
use crate::format::ksym::{KsymTable, SymbolEntry};
use crate::format::{read_cstr, read_u16_le, read_u32_le, read_u64_le};

const ELF_EM_AARCH64: u16 = 183;
const PT_LOAD: u32 = 1;
const PF_W: u32 = 2;
const SHT_SYMTAB: u32 = 2;
const SHT_RELA: u32 = 4;
const SHT_DYNSYM: u32 = 11;
const STT_FUNC: u8 = 2;
const STT_GNU_IFUNC: u8 = 10;
const R_AARCH64_JUMP_SLOT: u32 = 1026;

#[derive(Debug, Clone)]
struct SectionHeader {
	name_off: u32,
	sh_type: u32,
	sh_addr: u64,
	sh_offset: u64,
	sh_size: u64,
	sh_link: u32,
	sh_entsize: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct StaticSegment {
	pub offset: u64,
	pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct StaticImage {
	pub read_only: Vec<StaticSegment>,
	pub writable: Vec<StaticSegment>,
}

impl StaticImage {
	pub fn load(path: &Path) -> Result<Self> {
		let data = fs::read(path)?;
		Ok(Self::parse(&data)?.1)
	}

	fn parse(data: &[u8]) -> Result<(u64, Self)> {
		if data.len() < 64 || &data[0..4] != b"\x7fELF" || data[4] != 2 || data[5] != 1 {
			return Err(CortexError::InvalidFormat("not an ELF64 LE file".into()));
		}
		let e_machine = read_u16_le(data, 18);
		if e_machine != ELF_EM_AARCH64 {
			return Err(CortexError::InvalidFormat(format!(
				"unsupported ELF machine: {e_machine}"
			)));
		}
		let e_phoff = read_u64_le(data, 32) as usize;
		let e_phentsize = read_u16_le(data, 54) as usize;
		let e_phnum = read_u16_le(data, 56) as usize;
		let min_vaddr = parse_min_load_vaddr(data, e_phoff, e_phentsize, e_phnum);
		Ok((min_vaddr, parse_static_segments(data, e_phoff, e_phentsize, e_phnum, min_vaddr)))
	}

	pub fn segments(&self) -> impl Iterator<Item = &StaticSegment> {
		self.read_only.iter().chain(&self.writable)
	}
}

#[derive(Debug, Clone, Default)]
pub struct MainSoSymbols {
	pub functions: Option<KsymTable>,
	pub plt_stubs: HashMap<u64, String>,
	pub static_segments: StaticImage,
}

impl MainSoSymbols {
	pub fn load_file<P: AsRef<Path>>(path: P, module_name: &str) -> Result<Self> {
		let data = fs::read(path)?;
		Self::parse(&data, module_name)
	}

	pub fn parse(data: &[u8], module_name: &str) -> Result<Self> {
		let (min_vaddr, static_segments) = StaticImage::parse(data)?;
		let shdrs = sections(data);
		let e_shstrndx = read_u16_le(data, 62) as usize;
		let shstr = shdrs
			.get(e_shstrndx)
			.and_then(|s| slice_section(data, s))
			.unwrap_or(&[]);

		let mut raw_syms = Vec::new();
		let dynsym_names = collect_functions(data, &shdrs, min_vaddr, 0, &mut raw_syms);
		if let Some(debug) = shdrs.iter()
			.find(|sh| shstr.get(sh.name_off as usize..).is_some_and(|s| s.starts_with(b".gnu_debugdata\0")))
			.and_then(|sh| slice_section(data, sh))
			.and_then(decode_debug) {
			collect_functions(&debug, &sections(&debug), min_vaddr, 2, &mut raw_syms);
		}

		raw_syms.sort_by(|a, b| {
			a.0.cmp(&b.0)
				.then_with(|| a.2.cmp(&b.2))
				.then_with(|| b.1.cmp(&a.1))
				.then_with(|| a.3.cmp(&b.3))
		});
		let entries: Vec<SymbolEntry> = raw_syms
			.into_iter()
			.map(|(offset, size, _, name)| SymbolEntry { offset, size, name })
			.collect();
		let functions = if entries.is_empty() {
			None
		} else {
			let mut table = KsymTable::from_entries(module_name.to_string(), entries);
			table.src_size = data.len() as u64;
			Some(table)
		};

		let got_to_name = parse_rela_plt(data, &shdrs, shstr, &dynsym_names);
		let plt_stubs = parse_plt_stubs(data, &shdrs, shstr, min_vaddr, &got_to_name);

		Ok(Self {
			functions,
			plt_stubs,
			static_segments,
		})
	}

	pub fn lookup_plt(&self, rel_offset: u64) -> Option<&str> {
		self.plt_stubs.get(&rel_offset).map(String::as_str)
	}

	pub fn lookup_func(&self, rel_offset: u64) -> Option<(&str, u64)> {
		let hit = self.functions.as_ref()?.lookup(rel_offset)?;
		Some((hit.name, hit.in_sym_offset))
	}
}

const MAX_DEBUG_BYTES: usize = 64 << 20;

fn decode_debug(bytes: &[u8]) -> Option<Vec<u8>> {
	if bytes.is_empty() || bytes.len() > MAX_DEBUG_BYTES {
		return None;
	}
	let stream = liblzma::stream::Stream::new_stream_decoder(65 << 20, 0).ok()?;
	let mut decoder = liblzma::bufread::XzDecoder::new_stream(bytes, stream);
	let mut data = Vec::new();
	decoder.by_ref().take(MAX_DEBUG_BYTES as u64 + 1).read_to_end(&mut data).ok()?;
	(data.len() <= MAX_DEBUG_BYTES && decoder.total_in() == bytes.len() as u64
		&& data.len() >= 64 && data.starts_with(b"\x7fELF\x02\x01")
		&& read_u16_le(&data, 18) == ELF_EM_AARCH64).then_some(data)
}

fn sections(data: &[u8]) -> Vec<SectionHeader> {
	let e_shoff = read_u64_le(data, 40) as usize;
	let e_shentsize = read_u16_le(data, 58) as usize;
	let e_shnum = read_u16_le(data, 60) as usize;

	if e_shoff == 0 || e_shnum == 0 || e_shentsize < 64 {
		return Vec::new();
	}

	let mut shdrs = Vec::with_capacity(e_shnum);
	for i in 0..e_shnum {
		let off = e_shoff.saturating_add(i * e_shentsize);
		if off.saturating_add(64) > data.len() {
			return Vec::new();
		}
		shdrs.push(SectionHeader {
			name_off: read_u32_le(data, off),
			sh_type: read_u32_le(data, off + 4),
			sh_addr: read_u64_le(data, off + 16),
			sh_offset: read_u64_le(data, off + 24),
			sh_size: read_u64_le(data, off + 32),
			sh_link: read_u32_le(data, off + 40),
			sh_entsize: read_u64_le(data, off + 56),
		});
	}
	shdrs
}

fn collect_functions(
	data: &[u8],
	shdrs: &[SectionHeader],
	min_vaddr: u64,
	priority: u8,
	raw_syms: &mut Vec<(u32, u32, u8, String)>,
) -> Vec<String> {
	let mut dynsym_names = Vec::new();
	let mut name_bytes = 0usize;
	for sh in shdrs {
		if sh.sh_type != SHT_SYMTAB && sh.sh_type != SHT_DYNSYM {
			continue;
		}
		let Some(str_sh) = shdrs.get(sh.sh_link as usize) else { continue };
		let Some(sym_bytes) = slice_section(data, sh) else { continue };
		let Some(str_bytes) = slice_section(data, str_sh) else { continue };
		if sh.sh_entsize != 24 || sym_bytes.len() > MAX_DEBUG_BYTES || str_bytes.len() > 32 << 20 {
			continue;
		}
		let entsize = sh.sh_entsize as usize;
		let count = sym_bytes.len() / entsize;
		let prio = priority + u8::from(sh.sh_type == SHT_DYNSYM);

		if priority == 0 && sh.sh_type == SHT_DYNSYM {
			dynsym_names.clear();
			dynsym_names.reserve(count);
		}

		for j in 0..count {
			let off = j * entsize;
			let st_name = read_u32_le(sym_bytes, off) as usize;
			let st_info = sym_bytes[off + 4];
			let st_shndx = read_u16_le(sym_bytes, off + 6);
			let st_value = read_u64_le(sym_bytes, off + 8);
			let st_size = read_u64_le(sym_bytes, off + 16);

			let name = str_bytes.get(st_name..)
				.and_then(|s| s.iter().position(|&c| c == 0).map(|end| &s[..end]))
				.unwrap_or_default();
			name_bytes += name.len();
			if name_bytes > MAX_DEBUG_BYTES {
				return dynsym_names;
			}
			let name = String::from_utf8_lossy(name);
			if priority == 0 && sh.sh_type == SHT_DYNSYM {
				dynsym_names.push(name.to_string());
			}

			let stype = st_info & 0x0f;
			if (stype == STT_FUNC || stype == STT_GNU_IFUNC)
				&& st_shndx != 0
				&& st_value >= min_vaddr
				&& !name.is_empty()
			{
				let rel = st_value - min_vaddr;
				if rel <= u32::MAX as u64 {
					raw_syms.push((
						rel as u32,
						st_size.min(u32::MAX as u64) as u32,
						prio,
						name.into_owned(),
					));
				}
			}
		}
	}
	dynsym_names
}

fn slice_section<'a>(data: &'a [u8], sh: &SectionHeader) -> Option<&'a [u8]> {
	let off = sh.sh_offset as usize;
	let end = off.checked_add(sh.sh_size as usize)?;
	if end <= data.len() {
		Some(&data[off..end])
	} else {
		None
	}
}

fn section_name(shstr: &[u8], off: u32) -> String {
	let idx = off as usize;
	if idx < shstr.len() {
		read_cstr(&shstr[idx..])
	} else {
		String::new()
	}
}

fn parse_min_load_vaddr(data: &[u8], phoff: usize, phentsize: usize, phnum: usize) -> u64 {
	if phoff == 0 || phnum == 0 || phentsize < 56 {
		return 0;
	}
	let mut min_va: Option<u64> = None;
	for i in 0..phnum {
		let off = phoff.saturating_add(i * phentsize);
		if off.saturating_add(56) > data.len() {
			break;
		}
		if read_u32_le(data, off) == PT_LOAD {
			let vaddr = read_u64_le(data, off + 16) & !0xfffu64;
			min_va = Some(match min_va {
				Some(cur) => cur.min(vaddr),
				None => vaddr,
			});
		}
	}
	min_va.unwrap_or(0)
}

fn parse_static_segments(
	data: &[u8],
	phoff: usize,
	phentsize: usize,
	phnum: usize,
	min_vaddr: u64,
) -> StaticImage {
	let mut out = StaticImage::default();
	if phoff == 0 || phnum == 0 || phentsize < 56 {
		return out;
	}
	for i in 0..phnum {
		let off = phoff.saturating_add(i * phentsize);
		if off.saturating_add(56) > data.len() {
			break;
		}
		if read_u32_le(data, off) != PT_LOAD {
			continue;
		}
		let p_flags = read_u32_le(data, off + 4);
		let segments = if p_flags & PF_W == 0 { &mut out.read_only } else { &mut out.writable };
		let p_offset = read_u64_le(data, off + 8) as usize;
		let p_vaddr = read_u64_le(data, off + 16);
		let p_filesz = read_u64_le(data, off + 32) as usize;
		let Some(end) = p_offset.checked_add(p_filesz) else {
			continue;
		};
		if p_filesz == 0 || end > data.len() || p_vaddr < min_vaddr {
			continue;
		}
		segments.push(StaticSegment {
			offset: p_vaddr - min_vaddr,
			bytes: data[p_offset..end].to_vec(),
		});
	}
	out
}

fn parse_rela_plt(
	data: &[u8],
	shdrs: &[SectionHeader],
	shstr: &[u8],
	dynsym_names: &[String],
) -> HashMap<u64, String> {
	let mut got_map = HashMap::new();
	for sh in shdrs {
		if sh.sh_type != SHT_RELA || sh.sh_entsize < 24 {
			continue;
		}
		let name = section_name(shstr, sh.name_off);
		if name != ".rela.plt" {
			continue;
		}
		let Some(bytes) = slice_section(data, sh) else { continue };
		let entsize = sh.sh_entsize as usize;
		let count = bytes.len() / entsize;
		for i in 0..count {
			let off = i * entsize;
			let r_offset = read_u64_le(bytes, off);
			let r_info = read_u64_le(bytes, off + 8);
			let r_type = (r_info & 0xffff_ffff) as u32;
			let r_sym = (r_info >> 32) as usize;
			if r_type == R_AARCH64_JUMP_SLOT
				&& let Some(sym_name) = dynsym_names.get(r_sym)
				&& !sym_name.is_empty()
			{
				got_map.insert(r_offset, sym_name.clone());
			}
		}
	}
	got_map
}

fn parse_plt_stubs(
	data: &[u8],
	shdrs: &[SectionHeader],
	shstr: &[u8],
	min_vaddr: u64,
	got_to_name: &HashMap<u64, String>,
) -> HashMap<u64, String> {
	let mut stubs = HashMap::new();
	if got_to_name.is_empty() {
		return stubs;
	}
	for sh in shdrs {
		let name = section_name(shstr, sh.name_off);
		if name != ".plt" {
			continue;
		}
		let Some(bytes) = slice_section(data, sh) else { continue };
		let count = bytes.len() / 4;
		let mut i = 0usize;
		while i + 2 < count {
			let pc = sh.sh_addr + (i as u64) * 4;
			let insn = read_u32_le(bytes, i * 4);
			if let Some((rd, page)) = decode_adrp(pc, insn) {
				let next = read_u32_le(bytes, (i + 1) * 4);
				if let Some((rn, imm)) = decode_ldr_uimm64(next)
					&& rn == rd
				{
					let got_va = page.wrapping_add(imm);
					if let Some(sym_name) = got_to_name.get(&got_va) {
						let stub_pc = if i > 0 && is_bti(read_u32_le(bytes, (i - 1) * 4)) {
							pc - 4
						} else {
							pc
						};
						if stub_pc >= min_vaddr {
							stubs.insert(stub_pc - min_vaddr, format!("{sym_name}@plt"));
						}
					}
				}
			}
			i += 1;
		}
	}
	stubs
}

fn is_bti(insn: u32) -> bool {
	(insn & 0xffff_ff3f) == 0xd503_241f
}

fn decode_adrp(pc: u64, insn: u32) -> Option<(u8, u64)> {
	if (insn & 0x9f00_0000) != 0x9000_0000 {
		return None;
	}
	let rd = (insn & 0x1f) as u8;
	let immlo = ((insn >> 29) & 0x3) as u64;
	let immhi = ((insn >> 5) & 0x7_ffff) as u64;
	let raw = (immhi << 2) | immlo;
	let signed = ((raw << 43) as i64) >> 43;
	let page = (pc & !0xfffu64).wrapping_add((signed << 12) as u64);
	Some((rd, page))
}

fn decode_ldr_uimm64(insn: u32) -> Option<(u8, u64)> {
	if (insn & 0xffc0_0000) != 0xf940_0000 {
		return None;
	}
	let rn = ((insn >> 5) & 0x1f) as u8;
	let imm12 = ((insn >> 10) & 0xfff) as u64;
	Some((rn, imm12 << 3))
}
