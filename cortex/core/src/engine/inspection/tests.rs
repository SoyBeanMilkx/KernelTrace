use super::{Kind, Prototype, jni, method_from_symbol, system};

fn names(proto: &Prototype) -> Vec<&'static str> {
	proto.args.iter().map(|&(name, _)| name).collect()
}

#[test]
fn art_uses_the_correct_interface_and_prototype() {
	for (owner, receiver, method, expected) in [
		("art::JNI<false>", "env", "GetStringUTFChars", &["string", "isCopy"][..]),
		("art::JNI<true>", "env", "ExceptionCheck", &[]),
		("art::CheckJNI", "env", "NewObject", &["class", "methodID"]),
		("art::(anonymous namespace)::CheckJNI", "env", "ReleaseStringUTFChars", &["string", "utf"]),
		("art::JII", "vm", "GetEnv", &["env", "version"]),
		("JNIEnv", "env", "GetObjectArrayElement", &["array", "index"]),
		("JavaVM", "vm", "AttachCurrentThread", &["envOut", "thr_args"]),
		("art::JNI<false>", "env", "RegisterNatives", &["class", "methods", "count"]),
	] {
		let symbol = format!("{owner}::{method}");
		for module in ["libart.so", "libartd.so"] {
			let resolved = method_from_symbol(module, &symbol).unwrap();
			assert_eq!(resolved, (receiver, method));
			let proto = jni::signature(resolved.1).unwrap();
			assert_eq!(names(&proto), expected);
			assert_eq!(proto.variadic, method == "NewObject");
		}
	}
}

#[test]
fn ambiguous_names_stay_untyped() {
	for (module, symbol) in [
		("libother.so", "art::JNI<false>::GetStringUTFChars"),
		("libart.so", "art::JNI<false>::GetEnv"),
		("libart.so", "art::JII::GetMethodID"),
		("libart.so", "art::Other::GetMethodID"),
		("libart.so", "art::JNI<false>::GetMethodID+0x8"),
		("libart.so", "JNIEnv::Unknown"),
	] {
		assert!(method_from_symbol(module, symbol).is_none());
	}
	assert!(system::library("other.so", "memcpy", &[]).is_none());
	assert!(system::library("libc.so", "__memcpy_aarch64_other", &[]).is_none());
}

#[test]
fn libc_implementations_keep_distinct_abis() {
	for suffix in ["", "_simd", "_nt", "_mops", "_sve", "_sve2"] {
		let symbol = format!("__memcpy_aarch64{suffix}");
		let proto = system::library("libc.so", &symbol, &[]).unwrap();
		assert_eq!(names(&proto), ["dest", "src", "size"]);
		assert!(proto.args[2].1 == Kind::Size && proto.result == Kind::Pointer);
	}
	for (symbol, expected) in [
		("__memcpy_chk", &["dest", "src", "size", "capacity"][..]),
		("pthread_rwlock_unlock", &["rwlock"]),
		("pthread_rwlock_init", &["rwlock", "attr"]),
		("readdir", &["dir"]),
		("vsnprintf", &["buf", "size", "format", "args"]),
		("rand", &[]),
		("pthread_self", &[]),
		("__errno", &[]),
	] {
		let proto = system::library("libc.so", symbol, &[]).unwrap();
		assert_eq!(names(&proto), expected);
		assert!(!proto.variadic);
	}
	assert!(system::library("libc.so", "strtod", &[]).unwrap().result == Kind::Fp);
	assert!(system::library("libc.so", "srand", &[]).unwrap().result == Kind::Void);
}

#[test]
fn optional_arguments_follow_the_command() {
	for (name, arg, expected, variadic) in [
		("fcntl", 3, &["fd", "cmd"][..], false),
		("fcntl", 6, &["fd", "cmd", "lock"], false),
		("fcntl", 4, &["fd", "cmd", "flags"], false),
		("fcntl", 999, &["fd", "cmd"], true),
		("open", 0, &["path", "flags"], false),
		("open", 0x40, &["path", "flags", "mode"], false),
	] {
		let proto = system::library("libc.so", name, &[0, arg]).unwrap();
		assert_eq!(names(&proto), expected);
		assert_eq!(proto.variadic, variadic);
	}
}
