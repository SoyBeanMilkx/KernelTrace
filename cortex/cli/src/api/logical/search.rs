use super::*;
use cortex_core::engine::conditions::{Access, MemoryFilter, MemoryMatch, MemoryTest};
use cortex_core::engine::memory::address;
use cortex_core::engine::search_index::Events;
use cortex_core::model::{Confidence, ResolvedAddr};
use std::collections::HashMap;

mod numeric;

enum Register {
	Equals(u64),
	Changed(Option<u64>),
}

struct Filter<'a> {
	pc: Option<u64>,
	end: Option<u64>,
	insn: Option<u64>,
	module: Option<&'a str>,
	offset: Option<u64>,
	symbol: Option<&'a str>,
	target: Option<u64>,
	mnemonic: Option<&'a str>,
	text: Option<&'a str>,
	ignore_case: bool,
	events: Events,
	svc: Option<u32>,
	register: Option<(usize, Register)>,
	memory: Option<MemoryFilter>,
	fields: Vec<&'static str>,
	locations: HashMap<u64, ResolvedAddr>,
}

fn register(q: &Query) -> Result<Option<(usize, Register)>> {
	let Some(name) = q.s("reg") else {
		forbid(q, &["changed", "changed_to"])?;
		return Ok(None);
	};
	let id = query::register(name)?;
	let test = match (q.u("equals"), q.flag("changed"), q.u("changed_to")) {
		(Some(value), false, None) => Register::Equals(value),
		(None, true, None) => Register::Changed(None),
		(None, false, Some(value)) => Register::Changed(Some(value)),
		_ => {
			return Err(invalid(
				"--reg requires exactly one of --equals, --changed, --changed-to",
			));
		}
	};
	Ok(Some((id, test)))
}

fn memory(q: &Query, accesses: bool) -> Result<Option<MemoryFilter>> {
	let address = q.u("address");
	if address.is_none() {
		forbid(q, &["length"])?;
	}
	let length = q.u("length").unwrap_or(1);
	if length == 0 || address.is_some_and(|v| v.checked_add(length).is_none()) {
		return Err(error("OUT_OF_RANGE", "Invalid address range"));
	}
	let byte = q.u("byte");
	if byte.is_some() {
		forbid(q, &["value"])?;
	}
	let value = byte.or_else(|| q.u("value"));
	if !accesses && address.is_none() && value.is_none() && q.s("access").is_none() {
		return Ok(None);
	}
	let access = match q.s("access") {
		Some("read") => Access::Read,
		Some("write") => Access::Write,
		Some("snapshot") => Access::Snapshot,
		_ => Access::Any,
	};
	Ok(Some(MemoryFilter::new(MemoryTest {
		address: address.map(hex),
		length,
		access,
		value: value.map(hex),
		byte: byte.is_some(),
	})?))
}

impl<'a> Filter<'a> {
	fn new(q: &'a Query, accesses: bool) -> Result<Self> {
		for (key, required) in [("pc_end", "pc"), ("offset", "module"), ("ignore_case", "text")] {
			if q.args.get(required).is_none() {
				forbid(q, &[key])?;
			}
		}
		let pc = q.u("pc");
		let end = q.u("pc_end");
		if pc.zip(end).is_some_and(|(a, b)| a > b) {
			return Err(error("OUT_OF_RANGE", "Reversed PC range"));
		}
		let register = register(q)?;
		let memory = memory(q, accesses)?;
		let mut fields: Vec<_> = [
			"pc", "insn", "module", "offset", "symbol", "target", "mnemonic", "text", "event", "svc", "reg", "address",
			"access", "value", "byte",
		]
		.into_iter()
		.filter(|&name| q.args.get(name).is_some())
		.collect();
		if register.is_none() && q.u("equals").is_some() {
			fields.push("equals");
		}
		if !accesses && fields.is_empty() {
			return Err(invalid("Specify a search condition or --view accesses"));
		}
		let events = Events::select(q.args["event"]
			.as_array()
			.into_iter()
			.flatten()
			.filter_map(Value::as_str));
		Ok(Self {
			pc,
			end,
			insn: q.u("insn"),
			module: q.s("module"),
			offset: q.u("offset"),
			symbol: q.s("symbol"),
			target: q.u("target"),
			mnemonic: q.s("mnemonic"),
			text: q.s("text"),
			ignore_case: q.flag("ignore_case"),
			events,
			svc: q.n("svc"),
			register,
			memory,
			fields,
			locations: HashMap::new(),
		})
	}

	fn matches(&mut self, ctx: &Context, step: &Step) -> Result<Option<bool>> {
		let row = step.row;
		let control = physical::kind(row.insn, row.flags) == "control";
		if self
			.pc
			.is_some_and(|pc| self.end.map_or(row.pc != pc, |end| !(pc..end).contains(&row.pc)))
			|| self.insn.is_some_and(|v| control || u64::from(row.insn) != v)
			|| self
				.mnemonic
				.is_some_and(|s| control || !row.mnemonic.eq_ignore_ascii_case(s))
			|| self
				.svc
				.is_some_and(|v| row.svc.as_ref().is_none_or(|svc| svc.number != v))
			|| !self.events.matches(row) {
			return Ok(Some(false));
		}
		let mut unknown = false;
		if let Some((r, test)) = &self.register {
			match test {
				Register::Equals(v) if row.regs[*r] != *v => return Ok(Some(false)),
				Register::Changed(_) if !step.after => unknown = true,
				Register::Changed(want)
					if !row
						.deltas
						.iter()
						.any(|d| d.index as usize == *r && want.is_none_or(|v| v == d.after)) => {
					return Ok(Some(false));
				}
				_ => {}
			}
		}
		if let Some(want) = self.target {
			if row.call_target.is_none() {
				return Ok(Some(false));
			}
			match target(ctx.index()?, row)? {
				Some(v) if v.target_va != want => return Ok(Some(false)),
				None => unknown = true,
				_ => {}
			}
		}
		if self.module.is_some() || self.symbol.is_some() || self.text.is_some() {
			if self.locations.len() >= 16384 {
				self.locations.clear();
			}
			let loc = match self.locations.entry(row.pc) {
				std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
				std::collections::hash_map::Entry::Vacant(e) => e.insert(ctx.resolve(row.pc)?),
			};
			if let Some(name) = self.module {
				if loc.module.is_empty() {
					unknown = true;
				} else if (loc.module != name && context::basename(&loc.module) != name)
					|| self.offset.is_some_and(|v| v != loc.module_offset) {
					return Ok(Some(false));
				}
			}
			if let Some(name) = self.symbol {
				match &loc.symbol {
					Some(s) if s != name => return Ok(Some(false)),
					None => unknown = true,
					_ => {}
				}
			}
			if let Some(text) = self.text {
				let contains = |s: &str| {
					if self.ignore_case && !text.is_empty() {
						s.as_bytes()
							.windows(text.len())
							.any(|part| part.eq_ignore_ascii_case(text.as_bytes()))
					} else {
						s.contains(text)
					}
				};
				let asm = !control
					&& (contains(&row.mnemonic)
						|| contains(&row.operands)
						|| text.contains(' ') && contains(&format!("{} {}", row.mnemonic, row.operands)));
				let matched = asm
					|| contains(&loc.module)
					|| loc.symbol.as_deref().is_some_and(contains)
					|| row.call_target.as_deref().is_some_and(contains)
					|| row.call_target.is_some() && {
						let index = ctx.index()?;
						target(index, row)?.and_then(|n| index.alias(n)).as_deref().is_some_and(contains)
					}
					|| row.svc.as_ref().is_some_and(|v| contains(&v.name));
				if !matched {
					return Ok(Some(false));
				}
			}
		}
		Ok((!unknown).then_some(true))
	}
}

#[derive(Default)]
struct Scan {
	count: u64,
	skipped: u64,
	unknown: u64,
	start: Option<(u32, u64)>,
	end: Option<(u32, u64)>,
}

impl Scan {
	fn apply(&self, page: &mut Page) {
		let loc = |(tid, step): (u32, u64)| json!({"tid":tid,"step":step.to_string()});
		page.scanned = Some(self.count);
		page.data["checked_steps"] = json!((self.count - self.skipped).to_string());
		page.data["skipped_steps"] = json!(self.skipped.to_string());
		page.data["unknown_steps"] = json!(self.unknown.to_string());
		page.data["scan_start"] = json!(self.start.map(loc));
		page.data["scan_end"] = json!(self.end.map(loc));
	}
}

pub(super) fn run(ctx: &Context, q: &Query) -> Result<Page> {
	let accesses = q.view("steps") == "accesses";
	let mut filter = Filter::new(q, accesses)?;
	let mut numeric = numeric::Numeric::new(q);
	let details = numeric.is_some() && q.wants("numeric_matches") && q.output() != "summary";
	let index = ctx.index()?;
	let mut selected = Selection::new(
		ctx,
		q,
		windows(index, q)?,
		filter.register.is_some() || numeric.as_ref().is_some_and(numeric::Numeric::registers),
		filter.mnemonic.is_some() || filter.text.is_some(),
	)?;
	let mut page = Page::new(json!({"unit":if accesses { "access" } else { "step" }}));
	scope(&mut page, q, &selected.ranges);
	let register = filter.register.as_ref().map(|(id, _)| *id);
	let candidates = accelerator::Candidates::load(ctx, q, &mut page, register, filter.events)?;
	let fold = q.fold_address();
	let mut boundaries = ctx.boundaries.borrow_mut();
	boundaries.prepare(index, q, &selected.ranges)?;
	let value_filter = q.u("byte").is_some() || q.u("value").is_some();
	let mut scan = Scan::default();
	let mut sub = q.pos.get(1).and_then(Value::as_u64).unwrap_or(0) as usize;
	let first = q.pos.get(0).and_then(Value::as_u64).unwrap_or(0);
	let budget = q.u("scan_steps").unwrap_or(1_000_000);
	let total = selected.total;
	let mut cursor = first;
	let mut block_end = first;
	while cursor < total {
		let pos = cursor;
		let skip = std::mem::take(&mut sub);
		if skip == 0 && scan.count - scan.skipped >= budget {
			page.next = Some(json!([pos, 0]));
			page.reason = "scan_budget";
			break;
		}
		if pos == block_end {
			q.check()?;
			let (range, step) = selected.locate(pos);
			let block = step as usize / TRACE_PAGE_SIZE;
			let offset = step % TRACE_PAGE_SIZE as u64;
			let remaining = if selected.desc {
				(offset + 1).min(step + 1 - range.start)
			} else {
				(TRACE_PAGE_SIZE as u64 - offset).min(range.end - step)
			};
			block_end = pos + remaining;
			if skip == 0 && candidates.excluded(range.tid, block) && !boundaries.intersects(range.tid, block) {
				scan.start.get_or_insert((range.tid, step));
				let last = if selected.desc {
					step + 1 - remaining
				} else {
					step + remaining - 1
				};
				scan.end = Some((range.tid, last));
				scan.count += remaining;
				scan.skipped += remaining;
				cursor = block_end;
				continue;
			}
		}
		cursor += 1;
		let step = selected.read(q, pos)?;
		let row = step.row;
		if skip == 0 {
			scan.count += 1;
			scan.start.get_or_insert((row.tid, row.step));
			scan.end = Some((row.tid, row.step));
		}
		if !step.included {
			continue;
		}
		let decision = filter.matches(ctx, &step)?;
		if decision == Some(false) {
			continue;
		}
		let mut matches = Vec::new();
		let writes = boundaries.at(row);
		let mut unknown = value_filter && !writes.is_empty();
		let writes = if value_filter { &[][..] } else { writes };
		if let Some(test) = &filter.memory {
			for (i, access) in row.mem.iter().enumerate() {
				let result = if fold {
					test.evaluate(&cortex_core::model::MemAccess { addr: address::untag(access.addr), ..*access })
				} else {
					test.evaluate(access)
				};
				match result {
					MemoryMatch::Hit { byte_offsets, .. } => matches.push((i, byte_offsets)),
					MemoryMatch::Unknown => unknown = true,
					MemoryMatch::Miss => {}
				}
			}
			if matches.is_empty() && writes.is_empty() && !unknown {
				continue;
			}
		}
		let mut numbers = numeric::Hits::default();
		if let Some(test) = &mut numeric {
			numbers = test.matches(&step, details);
			if numbers.confidence.is_none() {
				if numbers.unknown {
					scan.unknown += 1;
				}
				continue;
			}
		}
		if skip == 0 && (decision.is_none() || unknown && (accesses || matches.is_empty())) {
			scan.unknown += 1;
		}
		if decision.is_none() || filter.memory.is_some() && matches.is_empty() && writes.is_empty() {
			continue;
		}
		scan.apply(&mut page);
		let count = if accesses { matches.len() + writes.len() } else { 1 };
		for i in skip..count {
			let position = if q.desc() { count - 1 - i } else { i };
			let mut item = if accesses && position < writes.len() {
				let write = external::describe(index, row.tid, writes[position])?;
				json!({"tid":row.tid,"step":row.step.to_string(),"call_id":row.call_id,"pc":hex(row.pc),
					"access_index":null,"kind":"external_write","address":write["address"],"size":null,"value":null,
					"byte_offsets":[],"confidence":"inferred","external_write":write})
			} else if accesses {
				let (id, offsets) = &matches[position - writes.len()];
				let m = &row.mem[*id];
				json!({"tid":row.tid,"step":row.step.to_string(),"call_id":row.call_id,"pc":hex(row.pc),
					"access_index":id,"kind":m.kind,"address":hex(m.addr),"size":m.size,
					"value":m.value.map(hex),"byte_offsets":offsets,"confidence":m.confidence(),"external_write":null})
			} else {
				let external = writes.iter().map(|&id| external::describe(index, row.tid, id)).collect::<Result<Vec<_>>>()?;
				let confidence = if !external.is_empty() || !matches.is_empty() || numbers.confidence.is_some() {
					matches
						.iter()
						.map(|(i, _)| row.mem[*i].confidence())
						.chain((!external.is_empty()).then_some(Confidence::Inferred))
						.chain(numbers.confidence)
						.min_by_key(|v| match v {
							Confidence::Unknown => 0,
							Confidence::Inferred => 1,
							Confidence::Derived => 2,
							Confidence::Observed => 3,
						})
						.unwrap_or(Confidence::Unknown)
				} else if filter.register.is_some() || filter.target.is_some() {
					Confidence::Derived
				} else {
					Confidence::Observed
				};
				let code = physical::kind(row.insn, row.flags) != "control";
				json!({"tid":row.tid,"step":row.step.to_string(),"call_id":row.call_id,"pc":hex(row.pc),
					"insn":code.then(|| word(row.insn)),"matched_fields":filter.fields,
					"external_writes":external,"access_indices":matches.iter().map(|(i, _)| *i).collect::<Vec<_>>(),"confidence":confidence})
			};
			if !numbers.items.is_empty() {
				item["numeric_matches"] = Value::Array(std::mem::take(&mut numbers.items));
			}
			let next = if i + 1 < count {
				json!([pos, i + 1])
			} else {
				json!([pos + 1, 0])
			};
			if !page.push(q, item, next) {
				if pos + 1 == total && i + 1 == count {
					page.next = None;
				}
				return Ok(page);
			}
		}
	}
	scan.apply(&mut page);
	Ok(page)
}
