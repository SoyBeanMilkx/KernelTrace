use super::{Kind, Memory, Prototype, jni, method_from_symbol};
use crate::model::CallNode;
use serde::Serialize;

const WINDOW: usize = 256;
const MAX_USES: usize = 3;

#[derive(Debug, Serialize)]
pub struct Link {
	pub step: u64,
	pub method: &'static str,
	pub argument: &'static str,
	pub detail: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct JniContext {
	pub method: &'static str,
	pub inputs: Vec<Link>,
	pub uses: Vec<Link>,
}

struct Call<'a> {
	node: &'a CallNode,
	method: &'static str,
	proto: Prototype,
}

impl<'a> Call<'a> {
	fn parse(node: &'a CallNode) -> Option<Self> {
		let module = node.module.rsplit('/').next()?;
		let ("env", method) = method_from_symbol(module, node.name.rsplit('!').next()?)? else {
			return None;
		};
		Some(Self { node, method, proto: jni::signature(method)? })
	}

	fn argument(&self, handle: Kind, value: u64) -> Option<&'static str> {
		self.proto.args.iter().zip(self.node.args.iter().skip(1))
			.find(|((_, kind), raw)| kind.handle() == Some(handle) && **raw == value)
			.map(|((name, _), _)| *name)
	}

	fn closes(&self, handle: Kind, value: u64) -> bool {
		handle == Kind::JObject && (self.method == "PopLocalFrame"
			|| (matches!(self.method, "DeleteLocalRef" | "DeleteGlobalRef" | "DeleteWeakGlobalRef")
				&& self.node.args[1] == value))
	}

	fn returns(&self, handle: Kind, value: u64) -> bool {
		self.proto.result.handle() == Some(handle) && self.node.ret_val == Some(value)
	}

	fn label(&self, entry: &Memory) -> Option<String> {
		let node = self.node;
		let memory = Memory::at(entry.index, node.tid, node.start_step, node.invocation_id);
		let text = |arg: usize| memory.complete_utf(node.args[arg]);
		match self.method {
			"GetObjectArrayElement" => Some(format!("array[{}]", node.args[2] as i32)),
			"FindClass" | "DefineClass" => text(1),
			"GetMethodID" | "GetStaticMethodID" | "GetFieldID" | "GetStaticFieldID" => {
				let name = text(2)?;
				Some(match text(3) {
					Some(sig) if sig.starts_with('(') => format!("{name}{sig}"),
					Some(sig) => format!("{name} · {sig}"),
					None => name,
				})
			}
			_ => None,
		}
	}
}

fn source(before: &[CallNode], handle: Kind, value: u64) -> Option<Call<'_>> {
	if value == 0 {
		return None;
	}
	for call in before.iter().rev().filter_map(Call::parse) {
		if call.returns(handle, value) {
			return Some(call);
		}
		if call.closes(handle, value) {
			break;
		}
	}
	None
}

fn nearby<'a>(
	nodes: &'a [CallNode],
	node: &CallNode,
	segments: &[u64],
) -> (&'a [CallNode], &'a [CallNode]) {
	let i = node.id as usize;
	if i >= nodes.len() {
		return (&[], &[]);
	}
	let segment = segments.partition_point(|&s| s <= node.start_step);
	let lo = segments[..segment].last().copied().unwrap_or(0);
	let hi = segments.get(segment).copied().unwrap_or(u64::MAX);
	let same = |n: &&CallNode| n.tid == node.tid && n.invocation_id == node.invocation_id
		&& (lo..hi).contains(&n.start_step);
	let before = &nodes[i.saturating_sub(WINDOW)..i];
	let after = &nodes[i + 1..nodes.len().min(i + 1 + WINDOW)];
	let preceding = before.iter().rev().take_while(same).count();
	let following = after.iter().take_while(same).count();
	(&before[before.len() - preceding..], &after[..following])
}

pub(super) fn context(
	entry: &Memory,
	node: &CallNode,
	method: &'static str,
	proto: &Prototype,
	regs: &[u64],
	ret: Option<u64>,
) -> Option<JniContext> {
	let nodes = entry.index.nodes(node.tid).ok()?;
	let segments = entry.index.segments(node.tid).ok()?;
	let (before, after) = nearby(nodes, node, segments);
	let mut inputs = Vec::new();
	for (&(argument, kind), &value) in proto.args.iter().zip(&regs[1..]) {
		let Some(handle) = kind.handle() else {
			continue;
		};
		if let Some(call) = source(before, handle, value) {
			inputs.push(Link {
				step: call.node.start_step,
				method: call.method,
				argument,
				detail: call.label(entry),
			});
		}
	}
	let mut uses = Vec::new();
	if let (Some(handle), Some(value)) = (proto.result.handle(), ret.filter(|v| *v != 0)) {
		for call in after.iter().filter_map(Call::parse) {
			if let Some(argument) = call.argument(handle, value) {
				let detail = call.proto.args.iter().zip(call.node.args.iter().skip(1))
					.find_map(|((_, kind), &id)| match kind {
						Kind::JMethodId | Kind::JFieldId if id != 0 => {
							let (prior, _) = nearby(nodes, call.node, segments);
							source(prior, *kind, id)?.label(entry)
						}
						_ => None,
					});
				uses.push(Link { step: call.node.start_step, method: call.method, argument, detail });
			}
			if uses.len() == MAX_USES || call.closes(handle, value) || call.returns(handle, value) {
				break;
			}
		}
	}
	Some(JniContext { method, inputs, uses })
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::model::CallArgs;

	fn node(id: u32, name: &str, arg: u64, ret: Option<u64>) -> CallNode {
		CallNode {
			id,
			parent_id: None,
			tid: 1,
			invocation_id: 0,
			name: format!("libart.so!art::JNI<false>::{name}"),
			module: "libart.so".into(),
			target_va: 0,
			target_offset: None,
			is_external: true,
			depth: 1,
			start_step: id.into(),
			end_step: id.into(),
			return_step: None,
			self_steps: 0,
			total_steps: 0,
			args: CallArgs::Archived([1, arg, 7, 0]),
			ret_val: ret,
		}
	}

	#[test]
	fn matches_typed_arguments_only() {
		let array = node(0, "GetObjectArrayElement", 2, Some(7));
		let call = Call::parse(&array).unwrap();
		assert_eq!(call.argument(Kind::JObject, 2), Some("array"));
		assert_eq!(call.argument(Kind::JObject, 7), None);
		assert_eq!(call.proto.args[0].1.type_name(), Some("jobjectArray"));
		assert_eq!(call.proto.args[1].1.type_name(), Some("jsize"));
		assert_eq!(call.proto.result.type_name(), Some("jobject"));
		let method = node(1, "CallObjectMethod", 7, Some(0));
		let call = Call::parse(&method).unwrap();
		assert_eq!(call.argument(Kind::JObject, 7), Some("obj"));
		assert_eq!(call.argument(Kind::JMethodId, 7), Some("methodID"));
		assert_eq!(call.argument(Kind::JFieldId, 7), None);
	}

	#[test]
	fn stops_at_release_frame_and_reuse() {
		let mut calls = vec![node(0, "GetObjectArrayElement", 1, Some(7))];
		assert!(source(&calls, Kind::JMethodId, 7).is_none());
		calls.push(node(1, "DeleteLocalRef", 7, None));
		assert!(source(&calls, Kind::JObject, 7).is_none());
		calls.push(node(2, "NewStringUTF", 8, Some(7)));
		assert_eq!(source(&calls, Kind::JObject, 7).unwrap().node.id, 2);
		calls.push(node(3, "PopLocalFrame", 0, Some(0)));
		assert!(source(&calls, Kind::JObject, 7).is_none());
		assert!(source(&calls, Kind::JObject, 0).is_none());
	}

	#[test]
	fn limits_matches_to_continuous_calls() {
		let mut nodes: Vec<_> = (0..6).map(|i| node(i, "NewGlobalRef", 7, None)).collect();
		let (before, after) = nearby(&nodes, &nodes[2], &[0, 1, 4]);
		assert_eq!((before.len(), after.len()), (1, 1));
		nodes[1].invocation_id = 1;
		nodes[3].tid = 2;
		let (before, after) = nearby(&nodes, &nodes[2], &[0]);
		assert!(before.is_empty() && after.is_empty());
	}
}
