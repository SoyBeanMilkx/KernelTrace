use super::*;
mod contiguous;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cortex_core::engine::memory::address::{self, Resolution};
use cortex_core::format::elf::StaticImage;
use cortex_core::model::{AccessKind, Confidence};

#[derive(Clone, Copy, PartialEq)]
struct Evidence {
	source: Option<(u32, u64, Option<usize>)>,
	stale: Option<(u64, u32)>,
	kind: &'static str,
	evidence: &'static str,
	validity: &'static str,
	confidence: Confidence,
	reason: Option<&'static str>,
}

const UNKNOWN: Evidence = Evidence {
	source: None,
	stale: None,
	kind: "unknown",
	evidence: "none",
	validity: "unknown",
	confidence: Confidence::Unknown,
	reason: Some("not_recorded"),
};
const STATIC: Evidence = Evidence { kind: "static", confidence: Confidence::Observed, reason: None, ..UNKNOWN };

enum Input<'a> {
	Trace(&'a TraceIndex, u32, u64, bool),
	Archive(&'a TraceIndex),
	Image(&'a StaticImage),
}

impl Input<'_> {
	fn read(&self, resolution: &Resolution, start: u64, len: usize) -> Result<(Vec<Evidence>, Vec<u8>)> {
		let mut evidence = vec![UNKNOWN; len];
		let mut bytes = vec![0; len];
		match *self {
			Self::Trace(index, tid, step, before) => {
				let Some(start) = resolution.observed(start) else {
					if matches!(resolution, Resolution::Ambiguous(_)) {
						evidence.fill(Evidence { reason: Some("ambiguous_tag"), ..UNKNOWN });
					}
					return Ok((evidence, bytes));
				};
				let cells = if before {
					index.memory_before(tid, step, start, len)?
				} else {
					index.memory(tid, step, start, len)?
				};
				for cell in cells {
					let reason = cell.reason();
					evidence[cell.offset] = Evidence {
						source: (!cell.conflicting).then_some((tid, cell.step, cell.access_index)),
						stale: cell.stale,
						kind: match cell.kind {
							_ if cell.conflicting || (cell.access_index.is_none() && reason.is_some()) => "unknown",
							AccessKind::Read => "read",
							AccessKind::Write => "write",
							AccessKind::Snapshot => "snapshot",
						},
						evidence: cell.evidence(),
						validity: cell.validity(),
						confidence: cell.reported_confidence(),
						reason,
					};
					if let Some(value) = cell.value {
						bytes[cell.offset] = value;
					}
				}
			}
			Self::Archive(index) => {
				let address = index
					.session_info()
					.module_base
					.checked_add(start)
					.ok_or_else(|| error("OUT_OF_RANGE", "Static address overflow"))?;
				for (i, value) in index.so_bytes(address, len)?.into_iter().enumerate() {
					if let Some(value) = value {
						bytes[i] = value;
						evidence[i] = STATIC;
					}
				}
			}
			Self::Image(image) => {
				for seg in image.segments() {
					let lo = start.max(seg.offset);
					let hi = (start + len as u64).min(seg.offset.saturating_add(seg.bytes.len() as u64));
					if lo < hi {
						let dest = (lo - start) as usize..(hi - start) as usize;
						let source = (lo - seg.offset) as usize..(hi - seg.offset) as usize;
						bytes[dest.clone()].copy_from_slice(&seg.bytes[source]);
						evidence[dest].fill(STATIC);
					}
				}
			}
		}
		Ok((evidence, bytes))
	}
}

fn hex_bytes(bytes: &[u8]) -> String {
	const DIGITS: &[u8; 16] = b"0123456789abcdef";
	let mut result = String::with_capacity(bytes.len() * 2);
	for &byte in bytes {
		result.push(DIGITS[(byte >> 4) as usize] as char);
		result.push(DIGITS[(byte & 15) as usize] as char);
	}
	result
}

fn ascii_bytes(bytes: &[u8]) -> String {
	bytes.iter().map(|&b| if (32..=126).contains(&b) { char::from(b) } else { '.' }).collect()
}

fn report_address(page: &mut Page, selection: &Resolution) {
	let (mode, tags): (_, &[u8]) = match selection {
		Resolution::Exact => ("exact", &[]),
		Resolution::None => ("none", &[]),
		Resolution::Tbi(tag) => {
			page.warnings.push(json!({
				"code":"TBI_ADDRESS_MATCH","count":"1","first":null,
				"message":"A single tagged address matched. See observed_address for the recorded address."
			}));
			("tbi", std::slice::from_ref(tag))
		}
		Resolution::Ambiguous(tags) => {
			page.warnings.push(json!({
				"code":"AMBIGUOUS_ADDRESS_TAG","count":"1","first":null,
				"message":"Multiple address tags matched this range. Specify a tagged address to select one."
			}));
			("ambiguous", tags)
		}
	};
	page.data["address_match"] = json!(mode);
	page.data["candidate_tags"] = json!(tags.iter().map(|value| format!("0x{value:02x}")).collect::<Vec<_>>());
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let trace = q.view("trace") == "trace";
	let start = q
		.u(if trace { "address" } else { "offset" })
		.ok_or_else(|| invalid(if trace { "--address is required" } else { "--offset is required" }))?;
	let length = q.u("length").ok_or_else(|| invalid("--length is required"))?;
	let end = start.checked_add(length).ok_or_else(|| error("OUT_OF_RANGE", "Address range overflow"))?;
	let at = q.s("at").unwrap_or("after");
	let encoding = q.s("encoding").unwrap_or("base64");
	let mut segment = None;
	let mut selection = Resolution::Exact;
	let input = if trace {
		let tid = thread_id(q)?;
		let step = q.u("step").ok_or_else(|| invalid("--step is required"))?;
		let index = ctx.index()?;
		let r = windows(index, q)?[0];
		check_step(tid, step, r.count, None)?;
		let starts = index.segments(tid)?;
		let id = starts.partition_point(|&s| s <= step) - 1;
		segment = Some(id.to_string());
		let last = if at == "before" { (step > starts[id]).then(|| step - 1) } else { Some(step) };
		if last.is_some_and(|s| s as usize / TRACE_PAGE_SIZE > starts[id] as usize / TRACE_PAGE_SIZE) {
			q.prepare_memory(index, tid)?;
		}
		let before = at == "before";
		if q.fold_address() {
			let mut cache = ctx.memory_address.borrow_mut();
			selection = if let Some((key, value)) = &*cache && key == &q.key {
				value.clone()
			} else {
				let resolution = address::resolve(index, tid, step, before, start..end, || q.check())?;
				*cache = Some((q.key.clone(), resolution.clone()));
				resolution
			};
		}
		Input::Trace(index, tid, step, before)
	} else {
		let module = q.s("module").ok_or_else(|| invalid("--module is required"))?;
		if !ctx.so.is_empty() {
			Input::Image(ctx.image(module)?)
		} else {
			if ctx.is_ktr() || context::basename(module) != context::basename(&ctx.reader()?.session_info().module_name) || !ctx.has_static_image()? {
				return Err(error("CAPABILITY_UNAVAILABLE", "Provide --so for the requested module"));
			}
			let index = ctx.index()?;
			if index.session_info().module_base.checked_add(end).is_none() {
				return Err(error("OUT_OF_RANGE", "Static address overflow"));
			}
			Input::Archive(index)
		}
	};
	let mut page = Page::new(json!({
		"unit":"span","view":q.view("trace"),"address_space":if trace { "va" } else { "module_offset" },
		"start":hex(start),"length":length.to_string(),"segment_id":segment,"at":trace.then_some(at),"encoding":encoding
	}));
	page.scope["encoding"] = json!(encoding);
	if trace {
		page.scope["address_mode"] = json!(q.s("address_mode").unwrap_or("auto"));
		report_address(&mut page, &selection);
	}
	if q.s("layout") == Some("contiguous") {
		return contiguous::read(ctx, q, page, &input, &selection, start..end, encoding);
	}
	let stale_index = page.warnings.len();
	let mut addr = q.pos.as_u64().unwrap_or(start);
	let first = addr;
	let mut stale_bytes = 0usize;
	let mut earliest = u64::MAX;
	while addr < end {
		q.check()?;
		let len = (end - addr).min(4096 - (addr - start) % 4096) as usize;
		let (evidence, bytes) = input.read(&selection, addr, len)?;
		let mut i = 0;
		while i < len {
			let e = evidence[i];
			let mut j = i + 1;
			while j < len && evidence[j] == e {
				j += 1;
			}
			let observed = e.reason.is_none().then_some(&bytes[i..j]);
			let mut row = json!({
				"address":hex(addr + i as u64),"byte_len":(j - i).to_string(),"known":observed.is_some(),
				"stale":e.stale.is_some(),"stale_since":null,"stale_call_id":null,"stale_function":null,
				"source":e.source.map(|(tid, step, _)| json!({"tid":tid,"step":step.to_string()})),
				"access_index":e.source.and_then(|(_, _, id)| id),"kind":e.kind,"confidence":e.confidence,"reason":e.reason
			});
			if trace {
				row["evidence"] = json!(e.evidence);
				row["validity"] = json!(e.validity);
			}
			if trace && q.wants("observed_address") {
				let address = selection
					.observed(addr + i as u64)
					.filter(|_| e.source.is_some() || e.reason == Some("conflicting"));
				row["observed_address"] = json!(address.map(hex));
			}
			if encoding != "coverage" && q.wants("bytes_base64")
				&& (encoding == "base64" || q.output() == "full" || q.args.get("fields").is_some()) {
				row["bytes_base64"] = json!(observed.map(|v| STANDARD.encode(v)));
			}
			if encoding == "hex" && q.wants("bytes_hex") {
				row["bytes_hex"] = json!(observed.map(hex_bytes));
			}
			if encoding == "ascii" && q.wants("bytes_ascii") {
				row["bytes_ascii"] = json!(observed.map(ascii_bytes));
			}
			if let (Some((since, call)), Some((tid, _, _))) = (e.stale, e.source) {
				row["stale_since"] = json!({"tid":tid,"step":since.to_string()});
				row["stale_call_id"] = json!(call);
				row["stale_function"] = json!(node(ctx.index()?, tid, call)?.name);
				row["reason"] = json!("external_write");
				earliest = earliest.min(since);
				stale_bytes += j - i;
				if page.warnings.len() == stale_index {
					page.warnings.push(json!({
						"code":"STALE_MEMORY","message":"An external call may have overwritten these bytes. Values show the last observation."
					}));
				}
				page.warnings[stale_index]["count"] = json!(stale_bytes.to_string());
				page.warnings[stale_index]["first"] = json!({"tid":tid,"step":earliest.to_string()});
			}
			let next = addr + j as u64;
			page.scanned = Some(next - first);
			if !page.push(q, row, json!(next)) {
				if next == end {
					page.next = None;
				}
				return Ok(page);
			}
			i = j;
		}
		addr += len as u64;
	}
	Ok(page)
}
