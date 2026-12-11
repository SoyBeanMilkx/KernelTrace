use super::prototype::{Kind, Prototype, proto};

// Prototypes follow the Android NDK JNI interface. The receiver occupies x0.
pub(super) fn signature(name: &str) -> Option<Prototype> {
	Some(match name {
		"GetVersion" => proto!(Int; ),
		"DefineClass" => proto!(Pointer; name: Utf, loader: Pointer, buf: Pointer, bufLen: Int),
		"FindClass" => proto!(Pointer; name: Utf),
		"FromReflectedMethod" => proto!(Pointer; method: Pointer),
		"FromReflectedField" => proto!(Pointer; field: Pointer),
		"ToReflectedMethod" => proto!(Pointer; class: Pointer, methodID: Pointer, isStatic: Bool),
		"GetSuperclass" | "AllocObject" => proto!(Pointer; class: Pointer),
		"IsAssignableFrom" => proto!(Bool; clazz1: Pointer, clazz2: Pointer),
		"ToReflectedField" => proto!(Pointer; class: Pointer, fieldID: Pointer, isStatic: Bool),
		"Throw" | "MonitorEnter" | "MonitorExit" => proto!(Status; obj: Pointer),
		"ThrowNew" => proto!(Status; class: Pointer, message: Utf),
		"ExceptionOccurred" => proto!(Pointer; ),
		"ExceptionDescribe" | "ExceptionClear" => proto!(Void; ),
		"FatalError" => proto!(Void; msg: Utf),
		"PushLocalFrame" | "EnsureLocalCapacity" => proto!(Status; capacity: Int),
		"PopLocalFrame" => proto!(Pointer; result: Pointer),
		"NewGlobalRef" | "GetObjectClass" | "NewWeakGlobalRef" => proto!(Pointer; obj: Pointer),
		"DeleteGlobalRef" => proto!(Void; globalRef: Pointer),
		"DeleteLocalRef" => proto!(Void; localRef: Pointer),
		"IsSameObject" => proto!(Bool; ref1: Pointer, ref2: Pointer),
		"NewLocalRef" => proto!(Pointer; ref: Pointer),
		"NewObject" | "CallStaticObjectMethod" => {
			proto!(Pointer; class: Pointer, methodID: Pointer; true)
		}
		"NewObjectV" | "NewObjectA" | "CallStaticObjectMethodV" | "CallStaticObjectMethodA" => {
			proto!(Pointer; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"IsInstanceOf" => proto!(Bool; obj: Pointer, class: Pointer),
		"GetMethodID" | "GetFieldID" | "GetStaticMethodID" | "GetStaticFieldID" => {
			proto!(Pointer; class: Pointer, name: Utf, signature: Utf)
		}
		"CallObjectMethod" => proto!(Pointer; obj: Pointer, methodID: Pointer; true),
		"CallObjectMethodV" | "CallObjectMethodA" => {
			proto!(Pointer; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallBooleanMethod" => proto!(Bool; obj: Pointer, methodID: Pointer; true),
		"CallBooleanMethodV" | "CallBooleanMethodA" => {
			proto!(Bool; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallByteMethod" => proto!(I8; obj: Pointer, methodID: Pointer; true),
		"CallByteMethodV" | "CallByteMethodA" => {
			proto!(I8; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallCharMethod" => proto!(U16; obj: Pointer, methodID: Pointer; true),
		"CallCharMethodV" | "CallCharMethodA" => {
			proto!(U16; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallShortMethod" => proto!(I16; obj: Pointer, methodID: Pointer; true),
		"CallShortMethodV" | "CallShortMethodA" => {
			proto!(I16; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallIntMethod" => proto!(Int; obj: Pointer, methodID: Pointer; true),
		"CallIntMethodV" | "CallIntMethodA" => {
			proto!(Int; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallLongMethod" => proto!(Long; obj: Pointer, methodID: Pointer; true),
		"CallLongMethodV" | "CallLongMethodA" => {
			proto!(Long; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallFloatMethod" | "CallDoubleMethod" => proto!(Fp; obj: Pointer, methodID: Pointer; true),
		"CallFloatMethodV" | "CallFloatMethodA" | "CallDoubleMethodV" | "CallDoubleMethodA" => {
			proto!(Fp; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallVoidMethod" => proto!(Void; obj: Pointer, methodID: Pointer; true),
		"CallVoidMethodV" | "CallVoidMethodA" => {
			proto!(Void; obj: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualObjectMethod" => {
			proto!(Pointer; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualObjectMethodV" | "CallNonvirtualObjectMethodA" => {
			proto!(Pointer; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualBooleanMethod" => {
			proto!(Bool; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualBooleanMethodV" | "CallNonvirtualBooleanMethodA" => {
			proto!(Bool; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualByteMethod" => {
			proto!(I8; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualByteMethodV" | "CallNonvirtualByteMethodA" => {
			proto!(I8; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualCharMethod" => {
			proto!(U16; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualCharMethodV" | "CallNonvirtualCharMethodA" => {
			proto!(U16; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualShortMethod" => {
			proto!(I16; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualShortMethodV" | "CallNonvirtualShortMethodA" => {
			proto!(I16; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualIntMethod" => {
			proto!(Int; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualIntMethodV" | "CallNonvirtualIntMethodA" => {
			proto!(Int; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualLongMethod" => {
			proto!(Long; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualLongMethodV" | "CallNonvirtualLongMethodA" => {
			proto!(Long; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualFloatMethod" | "CallNonvirtualDoubleMethod" => {
			proto!(Fp; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualFloatMethodV"
		| "CallNonvirtualFloatMethodA"
		| "CallNonvirtualDoubleMethodV"
		| "CallNonvirtualDoubleMethodA" => {
			proto!(Fp; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallNonvirtualVoidMethod" => {
			proto!(Void; obj: Pointer, class: Pointer, methodID: Pointer; true)
		}
		"CallNonvirtualVoidMethodV" | "CallNonvirtualVoidMethodA" => {
			proto!(Void; obj: Pointer, class: Pointer, methodID: Pointer, args: Pointer)
		}
		"GetObjectField" => proto!(Pointer; obj: Pointer, fieldID: Pointer),
		"GetBooleanField" => proto!(Bool; obj: Pointer, fieldID: Pointer),
		"GetByteField" => proto!(I8; obj: Pointer, fieldID: Pointer),
		"GetCharField" => proto!(U16; obj: Pointer, fieldID: Pointer),
		"GetShortField" => proto!(I16; obj: Pointer, fieldID: Pointer),
		"GetIntField" => proto!(Int; obj: Pointer, fieldID: Pointer),
		"GetLongField" => proto!(Long; obj: Pointer, fieldID: Pointer),
		"GetFloatField" | "GetDoubleField" => proto!(Fp; obj: Pointer, fieldID: Pointer),
		"SetObjectField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: Pointer),
		"SetBooleanField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: Bool),
		"SetByteField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: I8),
		"SetCharField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: U16),
		"SetShortField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: I16),
		"SetIntField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: Int),
		"SetLongField" => proto!(Void; obj: Pointer, fieldID: Pointer, value: Long),
		"SetFloatField" | "SetDoubleField" => {
			proto!(Void; obj: Pointer, fieldID: Pointer, value: Fp)
		}
		"CallStaticBooleanMethod" => proto!(Bool; class: Pointer, methodID: Pointer; true),
		"CallStaticBooleanMethodV" | "CallStaticBooleanMethodA" => {
			proto!(Bool; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticByteMethod" => proto!(I8; class: Pointer, methodID: Pointer; true),
		"CallStaticByteMethodV" | "CallStaticByteMethodA" => {
			proto!(I8; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticCharMethod" => proto!(U16; class: Pointer, methodID: Pointer; true),
		"CallStaticCharMethodV" | "CallStaticCharMethodA" => {
			proto!(U16; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticShortMethod" => proto!(I16; class: Pointer, methodID: Pointer; true),
		"CallStaticShortMethodV" | "CallStaticShortMethodA" => {
			proto!(I16; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticIntMethod" => proto!(Int; class: Pointer, methodID: Pointer; true),
		"CallStaticIntMethodV" | "CallStaticIntMethodA" => {
			proto!(Int; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticLongMethod" => proto!(Long; class: Pointer, methodID: Pointer; true),
		"CallStaticLongMethodV" | "CallStaticLongMethodA" => {
			proto!(Long; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"CallStaticFloatMethod" | "CallStaticDoubleMethod" => {
			proto!(Fp; class: Pointer, methodID: Pointer; true)
		}
		"CallStaticFloatMethodV"
		| "CallStaticFloatMethodA"
		| "CallStaticDoubleMethodV"
		| "CallStaticDoubleMethodA" => proto!(Fp; class: Pointer, methodID: Pointer, args: Pointer),
		"CallStaticVoidMethod" => proto!(Void; class: Pointer, methodID: Pointer; true),
		"CallStaticVoidMethodV" | "CallStaticVoidMethodA" => {
			proto!(Void; class: Pointer, methodID: Pointer, args: Pointer)
		}
		"GetStaticObjectField" => proto!(Pointer; class: Pointer, fieldID: Pointer),
		"GetStaticBooleanField" => proto!(Bool; class: Pointer, fieldID: Pointer),
		"GetStaticByteField" => proto!(I8; class: Pointer, fieldID: Pointer),
		"GetStaticCharField" => proto!(U16; class: Pointer, fieldID: Pointer),
		"GetStaticShortField" => proto!(I16; class: Pointer, fieldID: Pointer),
		"GetStaticIntField" => proto!(Int; class: Pointer, fieldID: Pointer),
		"GetStaticLongField" => proto!(Long; class: Pointer, fieldID: Pointer),
		"GetStaticFloatField" | "GetStaticDoubleField" => {
			proto!(Fp; class: Pointer, fieldID: Pointer)
		}
		"SetStaticObjectField" => proto!(Void; class: Pointer, fieldID: Pointer, value: Pointer),
		"SetStaticBooleanField" => proto!(Void; class: Pointer, fieldID: Pointer, value: Bool),
		"SetStaticByteField" => proto!(Void; class: Pointer, fieldID: Pointer, value: I8),
		"SetStaticCharField" => proto!(Void; class: Pointer, fieldID: Pointer, value: U16),
		"SetStaticShortField" => proto!(Void; class: Pointer, fieldID: Pointer, value: I16),
		"SetStaticIntField" => proto!(Void; class: Pointer, fieldID: Pointer, value: Int),
		"SetStaticLongField" => proto!(Void; class: Pointer, fieldID: Pointer, value: Long),
		"SetStaticFloatField" | "SetStaticDoubleField" => {
			proto!(Void; class: Pointer, fieldID: Pointer, value: Fp)
		}
		"NewString" => proto!(Pointer; unicodeChars: Pointer, len: Int),
		"GetStringLength" | "GetStringUTFLength" => proto!(Int; string: Pointer),
		"GetStringChars" | "GetStringCritical" => proto!(Pointer; string: Pointer, isCopy: Pointer),
		"ReleaseStringChars" => proto!(Void; string: Pointer, chars: Pointer),
		"NewStringUTF" => proto!(Pointer; bytes: Utf),
		"GetStringUTFChars" => proto!(Utf; string: Pointer, isCopy: Pointer),
		"ReleaseStringUTFChars" => proto!(Void; string: Pointer, utf: Utf),
		"GetArrayLength" => proto!(Int; array: Pointer),
		"NewObjectArray" => {
			proto!(Pointer; length: Int, elementClass: Pointer, initialElement: Pointer)
		}
		"GetObjectArrayElement" => proto!(Pointer; array: Pointer, index: Int),
		"SetObjectArrayElement" => proto!(Void; array: Pointer, index: Int, value: Pointer),
		"NewBooleanArray" | "NewByteArray" | "NewCharArray" | "NewShortArray" | "NewIntArray"
		| "NewLongArray" | "NewFloatArray" | "NewDoubleArray" => proto!(Pointer; length: Int),
		"GetBooleanArrayElements"
		| "GetByteArrayElements"
		| "GetCharArrayElements"
		| "GetShortArrayElements"
		| "GetIntArrayElements"
		| "GetLongArrayElements"
		| "GetFloatArrayElements"
		| "GetDoubleArrayElements"
		| "GetPrimitiveArrayCritical" => proto!(Pointer; array: Pointer, isCopy: Pointer),
		"ReleaseBooleanArrayElements"
		| "ReleaseByteArrayElements"
		| "ReleaseCharArrayElements"
		| "ReleaseShortArrayElements"
		| "ReleaseIntArrayElements"
		| "ReleaseLongArrayElements"
		| "ReleaseFloatArrayElements"
		| "ReleaseDoubleArrayElements" => proto!(Void; array: Pointer, elems: Pointer, mode: Int),
		"GetBooleanArrayRegion"
		| "GetByteArrayRegion"
		| "GetCharArrayRegion"
		| "GetShortArrayRegion"
		| "GetIntArrayRegion"
		| "GetLongArrayRegion"
		| "GetFloatArrayRegion"
		| "GetDoubleArrayRegion"
		| "SetBooleanArrayRegion"
		| "SetByteArrayRegion"
		| "SetCharArrayRegion"
		| "SetShortArrayRegion"
		| "SetIntArrayRegion"
		| "SetLongArrayRegion"
		| "SetFloatArrayRegion"
		| "SetDoubleArrayRegion" => proto!(Void; array: Pointer, start: Int, len: Int, buf: Pointer),
		"RegisterNatives" => proto!(Status; class: Pointer, methods: Pointer, count: Int),
		"UnregisterNatives" => proto!(Status; class: Pointer),
		"GetJavaVM" => proto!(Status; vm: Pointer),
		"GetStringRegion" => {
			proto!(Void; str: Pointer, start: Int, len: Int, buf: Pointer)
		}
		"GetStringUTFRegion" => {
			proto!(Void; str: Pointer, start: Int, len: Int, buf: OutUtf)
		}
		"ReleasePrimitiveArrayCritical" => proto!(Void; array: Pointer, carray: Pointer, mode: Int),
		"ReleaseStringCritical" => proto!(Void; string: Pointer, carray: Pointer),
		"DeleteWeakGlobalRef" => proto!(Void; obj: Pointer),
		"ExceptionCheck" => proto!(Bool; ),
		"NewDirectByteBuffer" => proto!(Pointer; address: Pointer, capacity: Long),
		"GetDirectBufferAddress" => proto!(Pointer; buf: Pointer),
		"GetDirectBufferCapacity" => proto!(Long; buf: Pointer),
		"GetObjectRefType" => proto!(Int; obj: Pointer),
		"DestroyJavaVM" | "DetachCurrentThread" => proto!(Status; ),
		"AttachCurrentThread" | "AttachCurrentThreadAsDaemon" => {
			proto!(Status; envOut: Pointer, thr_args: Pointer)
		}
		"GetEnv" => proto!(Status; env: Pointer, version: Version),
		_ => return None,
	})
}
