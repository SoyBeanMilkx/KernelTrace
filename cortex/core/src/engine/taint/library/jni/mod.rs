mod arguments;
mod buffers;

use super::effects::MAX_EXPANSION;
use super::{Checked, Effects, Evidence, Inputs, Registers, Span};
use smallvec::smallvec;

fn named_result(e: &mut Effects, evidence: &Evidence, r: &Registers, member: bool) -> Checked<()> {
	let mut inputs = smallvec![Span::reg(1, 8)];
	let mut ranges = Vec::new();
	let mut complete = true;
	let strings = if member { 2..=3 } else { 1..=1 };
	for reg in strings {
		if member {
			inputs.push(Span::reg(reg, 8));
		}
		let base = r[usize::from(reg)];
		let (len, ended) = evidence.string_prefix(base);
		ranges.push((base, len));
		complete &= ended;
	}
	e.query(
		&ranges,
		inputs,
		8,
		if complete { "VM lookup or allocation" } else { "VM result; input string partially recorded" },
	)
}

fn register_natives(e: &mut Effects, evidence: &Evidence, r: &Registers, ret: u64) -> Checked<()> {
	let count = r[3] as i32;
	let label = "Native method registration";
	e.sink(1, 8, label);
	e.sink(2, 8, "Native method table");
	e.sink(3, 4, label);
	let mut ranges = Vec::new();
	let mut complete = true;
	if count > 0 && ret as i32 == 0 && (e.live.has_memory() || !e.forward && e.live.tracks(Span::reg(0, 4))) {
		let bytes = count as u64 * 24;
		if bytes > MAX_EXPANSION || r[2] == 0 || r[2].checked_add(bytes).is_none() {
			return Err("Invalid or oversized native method table");
		}
		ranges.push((r[2], bytes));
		let mut total = bytes;
		for i in 0..count as u64 {
			let method = r[2] + i * 24;
			for slot in [method, method + 8] {
				if let Ok(ptr) = evidence.pointer(slot) {
					let (len, ended) = evidence.string_prefix(ptr);
					total += len;
					if total > MAX_EXPANSION {
						return Err("Native method dependencies exceed 65,536 bytes");
					}
					ranges.push((ptr, len));
					complete &= ended;
				} else {
					complete = false;
				}
			}
		}
	}
	e.query(
		&ranges,
		smallvec![Span::reg(1, 8), Span::reg(2, 8), Span::reg(3, 4)],
		4,
		if complete { "VM registration status" } else { "VM status; method table partially recorded" },
	)
}

pub(super) fn model(
	name: &str,
	r: &Registers,
	ret: u64,
	evidence: &Evidence,
	e: &mut Effects,
) -> Checked<Option<&'static str>> {
	if name == "JavaVM::GetEnv" || name == "JNIEnv::GetJavaVM" {
		let get_env = name == "JavaVM::GetEnv";
		let status = ret as i32;
		e.sink(1, 8, "Interface output address");
		let mut inputs = smallvec![Span::reg(0, 8)];
		if get_env {
			inputs.push(Span::reg(2, 4));
		}
		e.query(&[], inputs, 4, "VM interface status")?;
		if status == 0 {
			e.vm_buffer(r[1], 8, Span::reg(0, 8), "Thread JNI interface or VM pointer")?;
		} else if get_env && matches!(status, -2 | -3) {
			e.fill(r[1], 8, None, "Null JNI interface")?;
		} else if e.live.has_memory() {
			return Ok(Some("VM interface output on failure is unspecified"));
		}
		return Ok(None);
	}
	let name = name.strip_prefix("JNIEnv::").ok_or("Unmodeled JavaVM interface")?;
	e.sink(0, 8, "JNI environment");
	match name {
		"FindClass" | "NewStringUTF" => named_result(e, evidence, r, false)?,
		"GetFieldID" | "GetStaticFieldID" | "GetMethodID" | "GetStaticMethodID" => {
			named_result(e, evidence, r, true)?
		}
		"RegisterNatives" => register_natives(e, evidence, r, ret)?,
		"GetStringUTFChars" | "GetLongArrayElements" | "ReleaseLongArrayElements" => {
			return buffers::model(name, r, ret, evidence, e);
		}
		"DeleteLocalRef" | "ExceptionClear" | "SetObjectField" | "SetObjectArrayElement" => {
			if name != "ExceptionClear" {
				e.sink(1, 8, "JNI reference");
			}
			if name.starts_with("Set") {
				e.sink(2, if name == "SetObjectField" { 8 } else { 4 }, "VM field or array index");
				e.sink(3, 8, "Reference stored in Java heap");
			}
			e.scalar(Inputs::new(), 8, "No JNI return value (void)");
		}
		"CallStaticObjectMethodV"
		| "CallObjectMethodV"
		| "CallVoidMethodV"
		| "CallBooleanMethodV"
		| "CallIntMethodV"
		| "CallLongMethodV" => {
			e.sink(1, 8, "Java receiver or class");
			e.sink(2, 8, "Dispatched Java method ID");
			e.sink(3, 8, "Java va_list address");
			let size = match name {
				"CallBooleanMethodV" => 1,
				"CallIntMethodV" => 4,
				_ => 8,
			};
			e.scalar(
				Inputs::new(),
				size,
				if name == "CallVoidMethodV" {
					"No JNI return value (void)"
				} else {
					"Java method result; body not recorded"
				},
			);
			if e.live.has_memory() {
				if e.forward {
					arguments::uses(name, r, evidence, e)?;
				}
				return Ok(Some("Java method body and native memory side effects were not recorded"));
			}
		}
		_ => {
			let (args, size, source): (&[(u8, u8)], u8, _) = match name {
				"GetSuperclass" | "GetObjectClass" => (&[(1, 8)], 8, "VM class lookup"),
				"GetLongField" | "GetObjectField" | "GetStaticObjectField" => {
					(&[(1, 8), (2, 8)], 8, "Java field contents")
				}
				"GetStaticIntField" => (&[(1, 8), (2, 8)], 4, "Java static field contents"),
				"GetObjectArrayElement" => (&[(1, 8), (2, 4)], 8, "Java array element"),
				"GetArrayLength" => (&[(1, 8)], 4, "Java array length"),
				"NewDirectByteBuffer" => (&[(1, 8), (2, 8)], 8, "VM direct buffer reference"),
				"NewLongArray" => (&[(1, 4)], 8, "VM long array reference"),
				"NewObjectArray" => (&[(1, 4), (2, 8), (3, 8)], 8, "VM object array reference"),
				"ExceptionCheck" => (&[], 1, "VM pending exception state"),
				"IsInstanceOf" => (&[(1, 8), (2, 8)], 1, "VM type relationship"),
				_ => return Err("Unmodeled JNI interface"),
			};
			e.query(&[], args.iter().map(|&(reg, n)| Span::reg(reg, n)).collect(), size, source)?;
		}
	}
	Ok(None)
}
