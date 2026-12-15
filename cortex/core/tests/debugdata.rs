use cortex_core::format::elf::MainSoSymbols;
use liblzma::write::XzEncoder;
use std::io::Write;

fn elf(base: u64, symbols: &[(u64, &str)], debug: &[u8]) -> Vec<u8> {
	let mut image = vec![0u8; 128 + 4 * 64];
	image[..6].copy_from_slice(b"\x7fELF\x02\x01");
	image[18] = 183;
	image[40] = 128;
	image[58] = 64;
	image[60] = 4;
	image[62] = 1;
	if base != 0 {
		image[32] = 64;
		image[54] = 56;
		image[56] = 1;
		image[64] = 1;
		image[80..88].copy_from_slice(&base.to_le_bytes());
	}

	let mut names = b"\0.gnu_debugdata\0".to_vec();
	let mut entries = Vec::new();
	for &(address, name) in symbols {
		entries.extend((names.len() as u32).to_le_bytes());
		entries.extend([2, 0, 1, 0]);
		entries.extend(address.to_le_bytes());
		entries.extend(16u64.to_le_bytes());
		names.extend(name.as_bytes());
		names.push(0);
	}
	let mut section = |id: usize, ty: u8, data: &[u8]| {
		let start = 128 + id * 64;
		let offset = image.len() as u64;
		image[start + 4] = ty;
		image[start + 24..start + 32].copy_from_slice(&offset.to_le_bytes());
		image[start + 32..start + 40].copy_from_slice(&(data.len() as u64).to_le_bytes());
		image.extend(data);
	};
	section(1, 3, &names);
	section(2, if base == 0 { 2 } else { 11 }, &entries);
	section(3, 1, debug);
	image[256 + 40] = 1;
	image[256 + 56] = 24;
	image[320] = 1;
	image
}

fn compress(data: &[u8]) -> Vec<u8> {
	let mut encoder = XzEncoder::new(Vec::new(), 1);
	encoder.write_all(data).unwrap();
	encoder.finish().unwrap()
}

#[test]
fn debug_symbols_use_outer_base_and_keep_public_names() {
	let nested = compress(&elf(0, &[(0x4500, "nested")], &[]));
	let inner = elf(0, &[(0x4100, "duplicate"), (0x4300, "_ZN3Foo3barEi")], &nested);
	let outer = elf(0x4000, &[(0x4100, "exported")], &compress(&inner));
	let parsed = MainSoSymbols::parse(&outer, "sample.so").unwrap();
	let table = parsed.functions.unwrap();
	assert_eq!(table.len(), 2);
	assert_eq!(table.lookup(0x100).unwrap().name, "exported");
	let hit = table.lookup(0x304).unwrap();
	assert_eq!(hit.raw_name, "_ZN3Foo3barEi");
	assert_eq!(hit.name, "Foo::bar");
	assert_eq!(hit.in_sym_offset, 4);
	assert!(table.lookup(0x310).is_none());
}

#[test]
fn corrupt_debug_data_keeps_outer_symbols() {
	let mut inner = elf(0, &[(0x4300, "hidden")], &[]);
	let mut truncated = compress(&inner);
	truncated.pop();
	let mut damaged = compress(&inner);
	damaged[8] ^= 1;
	inner[18] = 62;
	for debug in [truncated, damaged, compress(&inner), compress(b"invalid"), vec![]] {
		let outer = elf(0x4000, &[(0x4100, "exported")], &debug);
		let table = MainSoSymbols::parse(&outer, "sample.so").unwrap().functions.unwrap();
		assert_eq!(table.len(), 1);
		assert_eq!(table.lookup(0x100).unwrap().name, "exported");
	}
}
