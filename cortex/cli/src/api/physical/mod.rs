mod mapping;
mod output;
mod range;
mod raw;

use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cortex_core::format::{
	KT_TLV_MAPS, KT_TLV_META, KT_TLV_SUBSET, KT_TLV_SYMS, KTRACE_HEADER_SIZE, KTRACE_REC_FUNC_RETURN,
	KTRACE_REC_LOOP_BREAK, KTRACE_REC_MEM_SNAP, KTRACE_REC_VEC_REGS, KTRACE_RECORD_HDR_SIZE, KTRACE_TLV_HDR_SIZE,
	KTRACE_TRAILER_FOOTER_SIZE,
};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

pub(super) use mapping::{Mapping, counts, locate, unattached};
pub(super) use output::target;

pub(super) fn thread_choices(ktr: &KtrFile, q: &Query) -> Result<Vec<u32>> {
	let mut stream = ktr.record_stream()?;
	let mut tids = Vec::new();
	let mut raw = 0u64;
	while let Some(row) = stream.read_record(|bytes, _| mapping::Header::read(bytes))? {
		if raw.is_multiple_of(4096) {
			q.check()?;
		}
		raw += 1;
		if !row.auxiliary() && !tids.contains(&row.tid) {
			tids.push(row.tid);
			if tids.len() == 2 {
				break;
			}
		}
	}
	Ok(tids)
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	match q.cmd.as_str() {
		"info" => sections(ctx, q),
		"index" => output::index(ctx, q),
		"split" => output::split(ctx, q),
		"decode" if q.view("steps") == "bytes" => bytes(ctx, q),
		"decode" => raw::decode(ctx, q),
		_ => Err(invalid("Expected a physical query")),
	}
}

pub(super) fn kind(insn: u32, flags: u16) -> &'static str {
	if flags & KTRACE_REC_VEC_REGS != 0 {
		"vector"
	} else if flags & KTRACE_REC_MEM_SNAP != 0 {
		"snapshot"
	} else if flags & (KTRACE_REC_FUNC_RETURN | KTRACE_REC_LOOP_BREAK) != 0 {
		"control"
	} else if insn == 0 {
		"unknown"
	} else {
		"instruction"
	}
}

fn outside() -> Error {
	error("OUT_OF_RANGE", "Range outside input")
}

fn corrupt(e: cortex_core::CortexError, raw: u64, offset: u64) -> Error {
	let code = match e {
		cortex_core::CortexError::UnsupportedFormat(_) => "UNSUPPORTED_FORMAT",
		_ => "CORRUPT_INPUT",
	};
	error(code, e).details(json!({
		"raw_index":raw.to_string(), "byte_offset":offset.to_string(), "last_good_offset":offset.to_string()
	}))
}

fn bytes(ctx: &Context, q: &Query) -> Result<Page> {
	let mut file = File::open(&ctx.path)?;
	let size = file.metadata()?.len();
	let start = q.u("byte_offset").unwrap_or(0);
	let length = q.u("byte_length").unwrap_or(size.saturating_sub(start));
	let end = start.checked_add(length).filter(|&v| v <= size).ok_or_else(outside)?;
	let chunk = q.u("chunk_size").unwrap_or(4096);
	if !(1..=65536).contains(&chunk) {
		return Err(invalid("chunk_size must be in 1..=65536"));
	}
	let mut page = Page::new(json!({
		"unit":"byte_chunk", "byte_offset":start.to_string(),
		"byte_length":length.to_string(), "file_bytes":size.to_string()
	}));
	let mut offset = q.pos.as_u64().unwrap_or(start);
	if offset < start || offset > end || !(offset - start).is_multiple_of(chunk) {
		return Err(error("INVALID_CURSOR", "Invalid byte position"));
	}
	file.seek(SeekFrom::Start(offset))?;
	let mut buf = vec![0; chunk as usize];
	page.total = Some(length.div_ceil(chunk));
	page.scanned = Some(0);
	while offset < end {
		q.check()?;
		let len = (end - offset).min(chunk);
		let mut row = json!({"byte_offset":offset.to_string(), "byte_len":len.to_string()});
		if q.wants("bytes_base64") {
			file.read_exact(&mut buf[..len as usize])?;
			row["bytes_base64"] = json!(STANDARD.encode(&buf[..len as usize]));
		}
		offset += len;
		page.scanned = Some(offset - q.pos.as_u64().unwrap_or(start));
		if !page.push(q, row, json!(offset)) {
			break;
		}
	}
	if offset == end {
		page.next = None;
	}
	Ok(page)
}

fn sections(ctx: &Context, q: &Query) -> Result<Page> {
	let ktr = ctx.ktr()?;
	let mut file = File::open(&ctx.path)?;
	let mut page = Page::new(json!({"unit":"section"}));
	let footer = ktr.footer.as_ref();
	let count = footer.map_or(0, |f| u64::from(f.tlv_count));
	let total = 2 + count + u64::from(footer.is_some());
	page.total = Some(total);
	let mut id = q.pos[0].as_u64().unwrap_or(0);
	let mut offset = q.pos[1].as_u64().unwrap_or(0);
	let first = id;
	page.scanned = Some(0);
	if !ktr.trailer.invalid_symbols.is_empty() {
		page.warnings.push(json!({
			"code":"INVALID_SYMBOLS","message":"One or more embedded symbol tables could not be parsed",
			"count":ktr.trailer.invalid_symbols.len().to_string(),"first":null
		}));
	}
	while id < total {
		q.check()?;
		let mut tlv = None;
		let (kind, len, status) = if id == 0 {
			("header", KTRACE_HEADER_SIZE as u64, "valid")
		} else if id == 1 {
			("records", ktr.records_end - ktr.records_start, "unchecked")
		} else if id < 2 + count {
			let mut header = [0; KTRACE_TLV_HDR_SIZE];
			file.seek(SeekFrom::Start(offset))?;
			file.read_exact(&mut header)?;
			let kind = u32::from_le_bytes(header[..4].try_into().unwrap());
			let len = u32::from_le_bytes(header[4..].try_into().unwrap());
			tlv = Some(kind);
			let status = match kind {
				KT_TLV_META | KT_TLV_MAPS | KT_TLV_SUBSET => "valid",
				KT_TLV_SYMS if ktr.trailer.invalid_symbols.binary_search(&offset).is_ok() => "invalid",
				KT_TLV_SYMS => "valid",
				_ => "unknown",
			};
			("tlv", u64::from(len) + KTRACE_TLV_HDR_SIZE as u64, status)
		} else {
			("footer", KTRACE_TRAILER_FOOTER_SIZE as u64, "valid")
		};
		let row = json!({
			"section_id":id.to_string(), "kind":kind, "byte_offset":offset.to_string(),
			"byte_len":len.to_string(), "tlv_type":tlv, "status":status
		});
		id += 1;
		offset += len;
		page.scanned = Some(id - first);
		if !page.push(q, row, json!([id, offset])) {
			break;
		}
	}
	if id == total {
		page.next = None;
	}
	Ok(page)
}
