use super::*;
use std::ops::Range;

fn validity(e: &Evidence) -> char {
	if e.evidence == "conflicting" || e.reason == Some("conflicting") {
		'C'
	} else if e.validity == "boundary" {
		'B'
	} else if e.reason.is_some() {
		'?'
	} else if e.stale.is_some() {
		'S'
	} else {
		'K'
	}
}

fn display(bytes: &[u8], states: &str, ascii: bool) -> String {
	let mut result = Vec::with_capacity(bytes.len() * if ascii { 1 } else { 2 });
	for (&byte, state) in bytes.iter().zip(states.bytes()) {
		if !matches!(state, b'K' | b'S') {
			result.extend_from_slice(if ascii { b"?" } else { b"??" });
		} else if ascii {
			result.push(if (32..=126).contains(&byte) { byte } else { b'.' });
		} else {
			let digits = b"0123456789abcdef";
			result.push(digits[(byte >> 4) as usize]);
			result.push(digits[(byte & 15) as usize]);
		}
	}
	String::from_utf8(result).unwrap()
}

pub(super) fn read(
	ctx: &Context, q: &Query, mut page: Page, input: &Input, selection: &Resolution, range: Range<u64>, encoding: &str,
) -> Result<Page> {
	page.data["unit"] = json!("buffer");
	let start = q.pos.as_u64().unwrap_or(range.start);
	if start < range.start || start > range.end {
		return Err(error("INVALID_CURSOR", "Memory cursor outside the selected range"));
	}
	let mut address = start;
	let mut stale = 0usize;
	let mut earliest = u64::MAX;
	let warning = page.warnings.len();
	let mut chunk = (q.max_bytes / 2).min(4096);
	while address < range.end {
		q.check()?;
		let len = (range.end - address).min(chunk as u64) as usize;
		let (cells, bytes) = input.read(selection, address, len)?;
		let states: String = cells.iter().map(validity).collect();
		let mut row = json!({
			"address":hex(address), "byte_len":len.to_string(), "validity_map":states,
			"known":states.bytes().all(|s| matches!(s, b'K' | b'S')), "stale":states.contains('S')
		});
		if encoding != "coverage" && q.output() != "summary" {
			row[if encoding == "ascii" { "bytes_ascii" } else { "bytes_hex" }] = json!(display(&bytes, &states, encoding == "ascii"));
		}
		for (since, _) in cells.iter().filter_map(|e| e.stale) {
			stale += 1;
			earliest = earliest.min(since);
		}
		if stale > 0 {
			if page.warnings.len() == warning {
				page.warnings.push(json!({"code":"STALE_MEMORY","message":"S marks the last observation before a possible external write."}));
			}
			page.warnings[warning]["count"] = json!(stale.to_string());
			page.warnings[warning]["first"] = json!({"tid":q.n("tid"),"step":earliest.to_string()});
		}
		let next = address + len as u64;
		page.scanned = Some(next - start);
		if address == start && len > 1 && q.max_bytes < 16384 && q.output() != "summary"
			&& !page.fits_first(q, ctx, row.clone(), (next < range.end).then(|| json!(next)))? {
			chunk = len / 2;
			page.warnings.truncate(warning);
			stale = 0;
			earliest = u64::MAX;
			continue;
		}
		address = next;
		if !page.push(q, row, json!(address)) {
			if address == range.end {
				page.next = None;
			}
			break;
		}
	}
	Ok(page)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn coverage_and_values_keep_the_same_offsets() {
		let cells = [
			STATIC,
			Evidence { validity: "stale", stale: Some((2, 1)), ..STATIC },
			UNKNOWN,
			Evidence { reason: Some("conflicting"), ..UNKNOWN },
			Evidence { validity: "boundary", ..UNKNOWN },
		];
		let states: String = cells.iter().map(validity).collect();
		assert_eq!(states, "KS?CB");
		assert_eq!(display(b"\0ABCD", &states, false), "0041??????");
		assert_eq!(display(b"\0ABCD", &states, true), ".A???");
	}
}
