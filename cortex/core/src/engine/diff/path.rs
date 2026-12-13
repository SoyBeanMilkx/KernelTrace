use super::*;

struct Transition {
	popped: usize,
	targets: Vec<u64>,
}

fn transition(calls: &[CallNode], old: Option<u32>, current: u32) -> Option<Transition> {
	let mut node = calls.get(current as usize)?;
	let mut path = Transition { popped: 0, targets: Vec::new() };
	let Some(id) = old else {
		path.targets.push(node.target_va);
		return Some(path);
	};
	let mut before = calls.get(id as usize)?;
	while before.id != node.id {
		if before.depth >= node.depth {
			if before.return_step.is_none() && before.ret_val.is_none() {
				return None;
			}
			path.popped += 1;
			let parent = before.parent_id?;
			if parent >= before.id {
				return None;
			}
			before = calls.get(parent as usize)?;
		} else {
			path.targets.push(node.target_va);
			let parent = node.parent_id?;
			if parent >= node.id {
				return None;
			}
			node = calls.get(parent as usize)?;
		}
	}
	if path.popped != 0 {
		path.targets.push(node.target_va);
	}
	Some(path)
}

struct Comparison<'a> {
	left: &'a TraceIndex,
	right: &'a TraceIndex,
	same: bool,
	include_code: bool,
}

impl Comparison<'_> {
	fn difference(&self, a: u64, b: u64, reason: &'static str) -> Option<&'static str> {
		if self.same {
			return (a != b).then_some(reason);
		}
		let x = self.left.diff_address(a);
		let y = self.right.diff_address(b);
		if x.image.is_none() || y.image.is_none() { Some("unmapped") } else { (x != y).then_some(reason) }
	}

	fn compare_rows(
		&self,
		[lc, rc]: [&[CallNode]; 2],
		[x, y]: [&ParsedRow; 2],
		[ls, rs]: [u64; 2],
		old: Option<[u32; 2]>,
	) -> Option<&'static str> {
		if x.flags & EDGES != y.flags & EDGES || (x.flags | y.flags) & DISCONTINUITY != 0 {
			return Some("boundary");
		}
		if x.flags & END != 0 {
			return None;
		}
		if let Some(reason) = self.difference(x.pc, y.pc, "path") {
			return Some(reason);
		}
		if old != Some([x.call, y.call]) {
			let (Some(a), Some(b)) =
				(transition(lc, old.map(|p| p[0]), x.call), transition(rc, old.map(|p| p[1]), y.call))
			else {
				return Some("boundary");
			};
			if a.popped != b.popped || a.targets.len() != b.targets.len() {
				return Some("context");
			}
			for (p, q) in a.targets.into_iter().zip(b.targets).rev() {
				if let Some(reason) = self.difference(p, q, "context") {
					return Some(reason);
				}
			}
		}
		if self.include_code && x.insn != y.insn {
			return Some("instruction");
		}
		match (call_target(lc, x, ls), call_target(rc, y, rs)) {
			(Some(a), Some(b)) => self.difference(a.target_va, b.target_va, "call_target"),
			(None, None) if x.target.is_none() && y.target.is_none() => None,
			_ => Some("boundary"),
		}
	}
}

impl Reader<'_> {
	fn select(&mut self, step: &mut u64, filter: Option<u32>) -> Result<bool> {
		let Some(call) = filter else { return Ok(false) };
		let start = *step;
		while let Some(row) = self.load(*step)? {
			if row.call == call {
				break;
			}
			let id = row.call as usize;
			let end = self.calls.get(id).map_or(*step, |node| node.end_step);
			*step = end.max(*step).saturating_add(1).min(self.end);
		}
		let segments = &self.thread.segments;
		Ok(*step != start && segments.get(segments.partition_point(|&s| s < start)).is_some_and(|&s| s < *step))
	}
}

pub fn compare_scoped(
	left: &TraceIndex,
	right: &TraceIndex,
	[a, b]: [Range; 2],
	[lf, rf]: [Option<u32>; 2],
	include_code: bool,
	mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<Difference> {
	let mut l = Reader::new(left, a)?;
	let mut r = Reader::new(right, b)?;
	let rule = Comparison { left, right, same: std::ptr::eq(left, right), include_code };
	let total = (l.end - a.start).min(r.end - b.start);
	let calls = [l.calls, r.calls];
	let (mut ls, mut rs) = (a.start, b.start);
	let mut previous = None;
	let mut invocations = None;
	let mut context = None;
	let mut matched = 0;
	let reason = loop {
		if matched % TRACE_PAGE_SIZE as u64 == 0
			&& (left.cancelled.load(Ordering::Relaxed)
				|| right.cancelled.load(Ordering::Relaxed)
				|| !progress(matched, total)) {
			return Err(CortexError::InvalidArg("Trace comparison cancelled".into()));
		}
		let left_gap = l.select(&mut ls, lf)?;
		let right_gap = r.select(&mut rs, rf)?;
		if left_gap || right_gap {
			break "boundary";
		}
		let (x, y) = match (l.load(ls)?, r.load(rs)?) {
			(Some(x), Some(y)) => (x, y),
			(None, None) => break "equal",
			(None, _) => break "left_end",
			(_, None) => break "right_end",
		};
		if let Some((u, v)) = invocations {
			if (u != x.invocation) != (v != y.invocation) {
				break "boundary";
			}
			if u != x.invocation {
				context = None;
			}
		}
		if let Some(reason) = rule.compare_rows(calls, [x, y], [ls, rs], context) {
			break reason;
		}
		invocations = Some((x.invocation, y.invocation));
		context = Some([x.call, y.call]);
		previous = Some((ls, rs));
		matched += 1;
		ls += 1;
		rs += 1;
	};
	let mut pair = |(ls, rs)| -> Result<Pair> { Ok(Pair { left: l.site(ls)?, right: r.site(rs)? }) };
	Ok(Difference {
		confidence: match reason {
			"unmapped" | "boundary" => Confidence::Unknown,
			"instruction" => Confidence::Observed,
			_ if rule.same => Confidence::Derived,
			_ => Confidence::Inferred,
		},
		reason,
		matched,
		previous: previous.map(&mut pair).transpose()?,
		at: pair((ls, rs))?,
	})
}
