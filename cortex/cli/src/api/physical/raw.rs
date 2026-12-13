use super::*;
use mapping::{Header, Scan};
use serde::ser::SerializeMap;

struct Record<'a> {
	fields: &'a [&'a str],
	raw: u64,
	offset: u64,
	bytes: &'a [u8],
	header: Header,
	step: Option<u64>,
	status: &'static str,
}

impl serde::Serialize for Record<'_> {
	fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
		let mut map = serializer.serialize_map(None)?;
		let h = self.header;
		let bytes = self.bytes;
		let mask = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
		map.serialize_entry("raw_index", &self.raw.to_string())?;
		for &field in self.fields {
			match field {
				"byte_offset" => map.serialize_entry(field, &self.offset.to_string())?,
				"byte_len" => map.serialize_entry(field, &bytes.len().to_string())?,
				"kind" => map.serialize_entry(field, kind(h.insn, h.flags))?,
				"tid" => map.serialize_entry(field, &h.tid)?,
				"cpu" => map.serialize_entry(field, &u16::from_le_bytes(bytes[32..34].try_into().unwrap()))?,
				"timestamp" => {
					map.serialize_entry(field, &u64::from_le_bytes(bytes[..8].try_into().unwrap()).to_string())?
				}
				"invocation_id" => map.serialize_entry(field, &h.invocation)?,
				"raw_flags" => map.serialize_entry(field, &h.flags)?,
				"pc_raw" => map.serialize_entry(field, &hex(h.pc))?,
				"insn_raw" => map.serialize_entry(field, &word(h.insn))?,
				"reg_mask" => map.serialize_entry(field, &hex(mask))?,
				"reg_count" => map.serialize_entry(field, &mask.count_ones())?,
				"record_base64" => map.serialize_entry(field, &STANDARD.encode(bytes))?,
				"words" => {
					let words: Vec<_> = bytes[KTRACE_RECORD_HDR_SIZE..]
						.as_chunks::<8>()
						.0
						.iter()
						.map(|v| hex(u64::from_le_bytes(*v)))
						.collect();
					map.serialize_entry(field, &words)?;
				}
				"link_status" => map.serialize_entry(field, self.status)?,
				"link" => map.serialize_entry(field, &self.step.map(|s| json!({"tid":h.tid,"step":s.to_string()})))?,
				"snapshot" => map.serialize_entry(
					field,
					&h.snapshot().then(|| {
						json!({
							"address":hex(h.pc),"byte_len":(h.insn & 0xffff).to_string()
						})
					}),
				)?,
				_ => {}
			}
		}
		if self.status == "unknown" {
			map.serialize_entry("unavailable", &json!({"link":"corrupt"}))?;
		}
		map.end()
	}
}

fn row<'a>(
	q: &Query,
	fields: &'a [&'a str],
	raw: u64,
	offset: u64,
	bytes: &'a [u8],
	scan: Option<&mut Scan>,
) -> Result<Record<'a>> {
	let header = Header::read(bytes);
	let (step, status) = if let Some(scan) = scan {
		match scan.lookup(q, raw) {
			Ok(Some(step)) => (Some(step), if header.snapshot() { "attached" } else { "direct" }),
			Ok(None) => (None, "unattached"),
			Err(e) if e.code == "CORRUPT_INPUT" => (None, "unknown"),
			Err(e) => return Err(e),
		}
	} else {
		(None, "")
	};
	Ok(Record { fields, raw, offset, bytes, header, step, status })
}

fn reverse(ctx: &Context, q: &Query, fields: &[&str], page: &mut Page, start: u64, end: Option<u64>) -> Result<()> {
	let ktr = ctx.ktr()?;
	let cache = Mapping::get(ctx);
	cache.restore_reverse(q)?;
	let end = match end.or(q.pos[2].as_u64()) {
		Some(v) => v,
		None => cache.count(ktr, q)?,
	};
	let next = q.pos[0].as_u64().unwrap_or(end);
	if start > next || next > end {
		return Err(outside());
	}
	page.total = Some(end - start);
	let first = next.saturating_sub(q.limit as u64).max(start);
	let offset = cache.offset(ktr, q, first)?;
	let mut reader = ktr.record_stream_at(offset)?;
	let mut records = Vec::with_capacity((next - first) as usize);
	for raw in first..next {
		let at = reader.position();
		let bytes = reader.read_record(|b, _| b.to_vec()).map_err(|e| corrupt(e, raw, at))?.ok_or_else(outside)?;
		records.push((raw, at, bytes));
	}
	let low = if q.s("format") == Some("jsonl") || !q.id.is_null() { start } else { first };
	let mut scan =
		(q.wants("link") || q.wants("link_status")).then(|| cache.raw(ktr, &Value::Null, low)).transpose()?;
	for (raw, at, bytes) in records.into_iter().rev() {
		q.check()?;
		let item = row(q, fields, raw, at, &bytes, scan.as_deref_mut())?;
		page.scanned = Some(next - raw);
		if !page.write_row(q, &item, json!([raw, at, end, cache.reverse_points(raw)])) {
			if raw == start {
				page.next = None;
			}
			break;
		}
	}
	Ok(())
}

pub(super) fn decode(ctx: &Context, q: &Query) -> Result<Page> {
	let ktr = ctx.ktr()?;
	let start = q.u("start").unwrap_or(0);
	let end = q.u("end");
	if end.is_some_and(|v| v < start) {
		return Err(outside());
	}
	let mut page = Page::new(json!({
		"unit":"record", "records_start":ktr.records_start.to_string(), "records_end":ktr.records_end.to_string()
	}));
	page.total = end.map(|v| v - start);
	page.scanned = Some(0);
	let fields: Vec<_> = q.shape.fields.split_ascii_whitespace().filter(|k| q.wants(k)).collect();
	if q.desc() {
		reverse(ctx, q, &fields, &mut page, start, end)?;
		return Ok(page);
	}
	let cache = Mapping::get(ctx);
	let mut raw = q.pos[0].as_u64().unwrap_or(start);
	let offset = match q.pos[1].as_u64() {
		Some(at) => at,
		None if raw == 0 => ktr.records_start,
		None => cache.offset(ktr, q, raw)?,
	};
	if raw < start || end.is_some_and(|v| raw > v) {
		return Err(outside());
	}
	if q.pos.is_null()
		&& let Some(last) = end
		&& let Err(e) = cache.offset(ktr, q, last)
		&& e.code != "CORRUPT_INPUT" {
		return Err(e);
	}
	let mut reader = match cache.input.take() {
		Some(stream) if stream.position() == offset => stream,
		_ => ktr.record_stream_at(offset)?,
	};
	let mut scan = (q.wants("link") || q.wants("link_status")).then(|| cache.raw(ktr, &q.pos, raw)).transpose()?;
	let mut state = q.pos[2].clone();
	let first = raw;
	while Some(raw) != end && reader.position() < ktr.records_end {
		q.check()?;
		let at = reader.position();
		let more = match reader.read_record(|bytes, _| -> Result<bool> {
			let item = row(q, &fields, raw, at, bytes, scan.as_deref_mut())?;
			let offset = at + bytes.len() as u64;
			if let Some(next) = scan.as_ref().and_then(|s| s.checkpoint(raw + 1, offset)) {
				state = next;
			}
			page.scanned = Some(raw + 1 - first);
			Ok(page.write_row(q, &item, json!([raw + 1, offset, state])))
		}) {
			Ok(Some(result)) => result?,
			Ok(None) => break,
			Err(e) if page.rows.is_empty() => return Err(corrupt(e, raw, at)),
			Err(_) => {
				page.reason = "error_pending";
				page.next = Some(json!([raw, at]));
				return Ok(page);
			}
		};
		raw += 1;
		if !more {
			break;
		}
	}
	if reader.position() == ktr.records_end || Some(raw) == end {
		if end.is_some_and(|last| raw < last) {
			return Err(outside());
		}
		page.next = None;
		page.total = Some(raw - start);
	}
	cache.input.replace(Some(reader));
	Ok(page)
}
