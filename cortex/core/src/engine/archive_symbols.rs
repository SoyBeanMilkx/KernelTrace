use bincode::Options;
use lz4_flex::frame::{FrameDecoder, FrameEncoder, FrameInfo};
use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use super::flow_archive::{Attachments, FlowStore, Key, MAX_GRAPH};
use super::index::Source;
use crate::format::elf::MainSoSymbols;
use crate::format::ksym::{KsymTable, SymbolEntry, SymbolStore};
use crate::model::TraceSessionInfo;

const KSYM: Key = (u32::MAX, u32::MAX, 1);
const MAIN: Key = (u32::MAX, u32::MAX, 2);
const SUPPLEMENTS: Key = (u32::MAX, u32::MAX, 4);

pub(super) struct ArchiveSymbols {
	pub embedded: Option<SymbolStore>,
	pub main: Option<MainSoSymbols>,
	pub supplements: SymbolStore,
	pub bound: Vec<Vec<u8>>,
}

fn invalid() -> io::Error {
	io::Error::new(io::ErrorKind::InvalidData, "Invalid ATR symbol table")
}

fn options() -> impl Options {
	bincode::DefaultOptions::new().with_fixint_encoding().with_limit(MAX_GRAPH)
}

fn load<T>(
	flows: &mut FlowStore,
	key: Key,
	parse: impl FnOnce(&mut FrameDecoder<&[u8]>) -> io::Result<T>,
) -> io::Result<Option<T>> {
	let Some(bytes) = flows.entry(key)? else { return Ok(None) };
	if bytes.len() < 15 || bytes[4] & 4 == 0 || bytes[bytes.len() - 8..bytes.len() - 4] != [0; 4] {
		return Err(invalid());
	}
	let mut decoder = FrameDecoder::new(bytes.as_slice());
	let value = parse(&mut decoder)?;
	if decoder.read(&mut [0])? != 0 || !decoder.into_inner().is_empty() {
		return Err(invalid());
	}
	Ok(Some(value))
}

impl ArchiveSymbols {
	pub fn load(flows: &mut FlowStore, info: &TraceSessionInfo) -> io::Result<Self> {
		let embedded = load(flows, KSYM, |decoder| {
			let mut tables = SymbolStore::default();
			let mut blob = Vec::new();
			let mut remaining = MAX_GRAPH;
			for lib in &info.sym_libs {
				let size = u64::from(lib.bytes);
				remaining = remaining.checked_sub(size).ok_or_else(invalid)?;
				blob.clear();
				decoder.by_ref().take(size).read_to_end(&mut blob)?;
				let table = KsymTable::parse(&blob).map_err(|_| invalid())?;
				if blob.len() != lib.bytes as usize || table.so_name != lib.so_name || table.len() != lib.sym_count as usize {
					return Err(invalid());
				}
				tables.insert(table);
			}
			if tables.is_empty() {
				return Err(invalid());
			}
			Ok(tables)
		})?;
		let main = load(flows, MAIN, |decoder| {
			let (entries, plt_stubs): (Vec<SymbolEntry>, HashMap<u64, String>) =
				options().deserialize_from(decoder).map_err(|_| invalid())?;
			if (entries.is_empty() && plt_stubs.is_empty()) || entries.windows(2).any(|w| w[0].offset >= w[1].offset) {
				return Err(invalid());
			}
			let module = info.module_name.trim_end_matches(" (deleted)");
			let module = module.rsplit(['/', '\\']).next().unwrap_or(module);
			Ok(MainSoSymbols {
				functions: (!entries.is_empty()).then(|| KsymTable::from_entries(module.to_owned(), entries)),
				plt_stubs,
				..MainSoSymbols::default()
			})
		})?;
		let supplements = load(flows, SUPPLEMENTS, |decoder| {
			let saved: Vec<(String, u64, Vec<SymbolEntry>)> =
				options().deserialize_from(decoder).map_err(|_| invalid())?;
			let mut store = SymbolStore::default();
			for (name, size, entries) in saved {
				if entries.is_empty() || entries.windows(2).any(|w| w[0].offset >= w[1].offset)
					|| store.get(&name).is_some() {
					return Err(invalid());
				}
				let mut table = KsymTable::from_entries(name, entries);
				table.src_size = size;
				if embedded.as_ref().and_then(|s| s.get(&table.so_name)).is_some_and(|old| !table.covers(old)) {
					return Err(invalid());
				}
				store.insert(table);
			}
			Ok(store)
		})?.unwrap_or_default();
		Ok(Self { embedded, main, supplements, bound: Vec::new() })
	}
}

fn compress(write: impl FnOnce(&mut FrameEncoder<Vec<u8>>) -> io::Result<()>) -> io::Result<Vec<u8>> {
	let mut encoder = FrameEncoder::with_frame_info(FrameInfo::new().content_checksum(true), Vec::new());
	write(&mut encoder)?;
	let bytes = encoder.finish().map_err(io::Error::other)?;
	if bytes.len() as u64 > MAX_GRAPH {
		return Err(invalid());
	}
	Ok(bytes)
}

pub(super) fn pack(
	source: &Source,
	replacement: Option<&MainSoSymbols>,
	cancelled: &AtomicBool,
) -> io::Result<Attachments> {
	let (blobs, main, supplements) = match source {
		Source::Ktr(ktr) => (&ktr.trailer.raw_sym_blobs, ktr.main_so.as_ref(), &ktr.supplements),
		Source::Atr(archive) => (&archive.symbols.bound, None, &archive.symbols.supplements),
	};
	let mut records = Attachments::new();
	if !supplements.is_empty() {
		let mut tables: Vec<_> = supplements.tables().map(|t| (&t.so_name, t.src_size, t.entries())).collect();
		tables.sort_by_key(|t| t.0);
		records.insert(SUPPLEMENTS, compress(|encoder| {
			options().serialize_into(encoder, &tables).map_err(io::Error::other)
		})?);
	}
	if !blobs.is_empty() {
		let bytes = compress(|encoder| {
			let mut remaining = MAX_GRAPH;
			for blob in blobs {
				remaining = remaining.checked_sub(blob.len() as u64).ok_or_else(invalid)?;
				if cancelled.load(Ordering::Relaxed) {
					return Err(io::Error::other("save cancelled"));
				}
				encoder.write_all(blob)?;
			}
			Ok(())
		})?;
		records.insert(KSYM, bytes);
	}
	if let Some(main) = replacement.or(main) {
		let entries = main.functions.as_ref().map(KsymTable::entries).unwrap_or_default();
		let bytes = if entries.is_empty() && main.plt_stubs.is_empty() {
			Vec::new()
		} else {
			compress(|encoder| options().serialize_into(encoder, &(entries, &main.plt_stubs)).map_err(io::Error::other))?
		};
		records.insert(MAIN, bytes);
	}
	Ok(records)
}
