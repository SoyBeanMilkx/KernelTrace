use super::Node;
use serde::Serialize;

pub const STOP_CODES: &str = "resolved overwritten boundary gap unsupported missing_evidence conflict limit unknown";

#[derive(Clone, Serialize)]
pub struct Stop {
	pub step: Option<u64>,
	pub reason: &'static str,
	pub code: &'static str,
	pub complete: bool,
	pub missing_evidence: Option<&'static str>,
}

impl Stop {
	pub fn new(step: Option<u64>, reason: &'static str) -> Self {
		let code = match reason {
			"All sources resolved" | "Reaching definition found." => "resolved",
			"All tracked values overwritten" | "The register is overwritten here." => "overwritten",
			"End of thread" | "End of recorded execution" | "Origin is a recording end marker"
			| "Reached the start of this thread." | "Reached the end of this thread."
			| "Remaining sources predate this thread’s recording" => "boundary",
			"Recording gap or invocation boundary" => "boundary",
			"External return without a modeled call" | "External call or system call"
			| "Unrecognized call site" | "Instruction semantics unavailable"
			| "Instruction access metadata unavailable." => "unsupported",
			"Call has no matching recorded return" | "Instruction memory access unavailable"
			| "Could not read argument history" | "External input call has no confirmed output"
			| "Partial final fread element has unknown byte count" | "fgets output extent is unknown"
			| "First differing byte could not be established" => "missing_evidence",
			"Tracked bytes cross a SIMD memory transfer" => "unsupported",
			"Unexplained change to a tracked register" | "Input changed across call" => "conflict",
			_ if reason.starts_with("Trace boundary") => "boundary",
			_ if reason.contains("gap") => "gap",
			_ if reason.contains("conflict") => "conflict",
			_ if reason.contains("not recorded") || reason.contains("unavailable")
				|| reason.contains("partially recorded") || reason.contains("unrecorded") => "missing_evidence",
			_ if reason.contains("exceed") || reason.contains("overflow") => "limit",
			_ if reason.starts_with("Unsupported") || reason.to_ascii_lowercase().contains("unmodeled") => "unsupported",
			_ => "unknown",
		};
		let missing_evidence = match reason {
			"End of thread" | "Reached the end of this thread." => Some("Later steps on this thread"),
			"Remaining sources predate this thread’s recording" | "Reached the start of this thread." =>
				Some("Earlier steps on this thread"),
			"End of recorded execution" | "Origin is a recording end marker" => Some("Recorded execution beyond the marker"),
			"Recording gap or invocation boundary" => Some("Continuous steps in the same invocation"),
			"External return without a modeled call" | "External call or system call" =>
				Some("A supported model of the call’s effects"),
			"Call has no matching recorded return" => Some("A matching return record"),
			"Unrecognized call site" => Some("A confirmed call site"),
			"Instruction semantics unavailable" | "Instruction access metadata unavailable." =>
				Some("Instruction read and write effects"),
			"Instruction memory access unavailable" => Some("Memory access details for this instruction"),
			"Vector access address unavailable" => Some("The effective address of the vector access"),
			"Argument bytes needed for this call were not recorded" => Some("Recorded argument bytes"),
			"Previous allocation size was not recorded" => Some("The previous allocation size"),
			"Java array extent was not recorded" | "Released array extent was not recorded" => Some("The array extent"),
			"Returned JNI string was only partially recorded" => Some("The complete returned string"),
			"Java method body and native memory side effects were not recorded" => Some("Recorded method effects"),
			"Could not read argument history" => Some("Argument history"),
			"External input call has no confirmed output" => Some("Confirmed output bytes"),
			"Partial final fread element has unknown byte count" | "fgets output extent is unknown" =>
				Some("The exact output length"),
			"First differing byte could not be established" => Some("The first differing byte"),
			"Case comparison depends on unrecorded locale" => Some("The recorded locale"),
			_ if code == "unsupported" => Some("A supported model of this operation’s effects"),
			_ if code == "gap" => Some("Continuous recorded steps"),
			_ => None,
		};
		Self { step, reason, code, complete: matches!(code, "resolved" | "overwritten"), missing_evidence }
	}
}

#[derive(Clone, Copy, Default, Serialize)]
pub struct Counts {
	pub nodes: u64,
	pub edges: u64,
	pub groups: u64,
	pub min_step: Option<u64>,
	pub max_step: Option<u64>,
}

impl Counts {
	pub fn add(&mut self, node: &Node) {
		self.nodes += 1;
		self.edges += node.edges.len() as u64;
		self.groups += u64::from(node.step == node.group_step);
		self.min_step = Some(self.min_step.unwrap_or(node.step).min(node.step));
		self.max_step = Some(self.max_step.unwrap_or(node.step).max(node.step));
	}
}

#[derive(Default)]
pub(super) struct Report {
	last: Option<(u32, String, u64)>,
	pub counts: Counts,
}

impl Report {
	pub fn record(&mut self, node: &mut Node) {
		match &self.last {
			Some((id, name, step)) if *id == node.call_id && *name == node.function => node.group_step = *step,
			_ => self.last = Some((node.call_id, node.function.clone(), node.step)),
		}
		self.counts.add(node);
	}
}
