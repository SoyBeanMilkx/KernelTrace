use super::prototype::{Kind, Prototype, proto};

pub(super) fn signature(name: &str) -> Option<Prototype> {
	Some(match name {
		"GetVersion" => proto!(Int; ),
		"DefineClass" => proto!(JClass; name: Utf, loader: JObject, buf: Pointer, bufLen: JSize),
		"FindClass" => proto!(JClass; name: Utf),
		"FromReflectedMethod" => proto!(JMethodId; method: JObject),
		"FromReflectedField" => proto!(JFieldId; field: JObject),
		"ToReflectedMethod" => proto!(JObject; class: JClass, methodID: JMethodId, isStatic: Bool),
		"GetSuperclass" => proto!(JClass; class: JClass),
		"AllocObject" => proto!(JObject; class: JClass),
		"IsAssignableFrom" => proto!(Bool; clazz1: JClass, clazz2: JClass),
		"ToReflectedField" => proto!(JObject; class: JClass, fieldID: JFieldId, isStatic: Bool),
		"Throw" => proto!(Status; obj: JThrowable),
		"MonitorEnter" | "MonitorExit" => proto!(Status; obj: JObject),
		"ThrowNew" => proto!(Status; class: JClass, message: Utf),
		"ExceptionOccurred" => proto!(JThrowable; ),
		"ExceptionDescribe" | "ExceptionClear" => proto!(Void; ),
		"FatalError" => proto!(Void; msg: Utf),
		"PushLocalFrame" | "EnsureLocalCapacity" => proto!(Status; capacity: Int),
		"PopLocalFrame" => proto!(JObject; result: JObject),
		"GetObjectClass" => proto!(JClass; obj: JObject),
		"NewWeakGlobalRef" => proto!(JWeak; obj: JObject),
		"NewGlobalRef" => proto!(JObject; obj: JObject),
		"DeleteGlobalRef" => proto!(Void; globalRef: JObject),
		"DeleteLocalRef" => proto!(Void; localRef: JObject),
		"IsSameObject" => proto!(Bool; ref1: JObject, ref2: JObject),
		"NewLocalRef" => proto!(JObject; ref: JObject),
		"NewObject" | "CallStaticObjectMethod" => {
			proto!(JObject; class: JClass, methodID: JMethodId; true)
		}
		"NewObjectV" | "NewObjectA" | "CallStaticObjectMethodV" | "CallStaticObjectMethodA" => {
			proto!(JObject; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"IsInstanceOf" => proto!(Bool; obj: JObject, class: JClass),
		"GetMethodID" | "GetStaticMethodID" => proto!(JMethodId; class: JClass, name: Utf, signature: Utf),
		"GetFieldID" | "GetStaticFieldID" => proto!(JFieldId; class: JClass, name: Utf, signature: Utf),
		"CallObjectMethod" => proto!(JObject; obj: JObject, methodID: JMethodId; true),
		"CallObjectMethodV" | "CallObjectMethodA" => {
			proto!(JObject; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallBooleanMethod" => proto!(Bool; obj: JObject, methodID: JMethodId; true),
		"CallBooleanMethodV" | "CallBooleanMethodA" => {
			proto!(Bool; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallByteMethod" => proto!(I8; obj: JObject, methodID: JMethodId; true),
		"CallByteMethodV" | "CallByteMethodA" => {
			proto!(I8; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallCharMethod" => proto!(U16; obj: JObject, methodID: JMethodId; true),
		"CallCharMethodV" | "CallCharMethodA" => {
			proto!(U16; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallShortMethod" => proto!(I16; obj: JObject, methodID: JMethodId; true),
		"CallShortMethodV" | "CallShortMethodA" => {
			proto!(I16; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallIntMethod" => proto!(Int; obj: JObject, methodID: JMethodId; true),
		"CallIntMethodV" | "CallIntMethodA" => {
			proto!(Int; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallLongMethod" => proto!(Long; obj: JObject, methodID: JMethodId; true),
		"CallLongMethodV" | "CallLongMethodA" => {
			proto!(Long; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallFloatMethod" | "CallDoubleMethod" => proto!(Fp; obj: JObject, methodID: JMethodId; true),
		"CallFloatMethodV" | "CallFloatMethodA" | "CallDoubleMethodV" | "CallDoubleMethodA" => {
			proto!(Fp; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallVoidMethod" => proto!(Void; obj: JObject, methodID: JMethodId; true),
		"CallVoidMethodV" | "CallVoidMethodA" => {
			proto!(Void; obj: JObject, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualObjectMethod" => {
			proto!(JObject; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualObjectMethodV" | "CallNonvirtualObjectMethodA" => {
			proto!(JObject; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualBooleanMethod" => {
			proto!(Bool; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualBooleanMethodV" | "CallNonvirtualBooleanMethodA" => {
			proto!(Bool; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualByteMethod" => {
			proto!(I8; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualByteMethodV" | "CallNonvirtualByteMethodA" => {
			proto!(I8; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualCharMethod" => {
			proto!(U16; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualCharMethodV" | "CallNonvirtualCharMethodA" => {
			proto!(U16; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualShortMethod" => {
			proto!(I16; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualShortMethodV" | "CallNonvirtualShortMethodA" => {
			proto!(I16; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualIntMethod" => {
			proto!(Int; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualIntMethodV" | "CallNonvirtualIntMethodA" => {
			proto!(Int; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualLongMethod" => {
			proto!(Long; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualLongMethodV" | "CallNonvirtualLongMethodA" => {
			proto!(Long; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualFloatMethod" | "CallNonvirtualDoubleMethod" => {
			proto!(Fp; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualFloatMethodV"
		| "CallNonvirtualFloatMethodA"
		| "CallNonvirtualDoubleMethodV"
		| "CallNonvirtualDoubleMethodA" => {
			proto!(Fp; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallNonvirtualVoidMethod" => {
			proto!(Void; obj: JObject, class: JClass, methodID: JMethodId; true)
		}
		"CallNonvirtualVoidMethodV" | "CallNonvirtualVoidMethodA" => {
			proto!(Void; obj: JObject, class: JClass, methodID: JMethodId, args: Pointer)
		}
		"GetObjectField" => proto!(JObject; obj: JObject, fieldID: JFieldId),
		"GetBooleanField" => proto!(Bool; obj: JObject, fieldID: JFieldId),
		"GetByteField" => proto!(I8; obj: JObject, fieldID: JFieldId),
		"GetCharField" => proto!(U16; obj: JObject, fieldID: JFieldId),
		"GetShortField" => proto!(I16; obj: JObject, fieldID: JFieldId),
		"GetIntField" => proto!(Int; obj: JObject, fieldID: JFieldId),
		"GetLongField" => proto!(Long; obj: JObject, fieldID: JFieldId),
		"GetFloatField" | "GetDoubleField" => proto!(Fp; obj: JObject, fieldID: JFieldId),
		"SetObjectField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: JObject),
		"SetBooleanField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: Bool),
		"SetByteField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: I8),
		"SetCharField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: U16),
		"SetShortField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: I16),
		"SetIntField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: Int),
		"SetLongField" => proto!(Void; obj: JObject, fieldID: JFieldId, value: Long),
		"SetFloatField" | "SetDoubleField" => {
			proto!(Void; obj: JObject, fieldID: JFieldId, value: Fp)
		}
		"CallStaticBooleanMethod" => proto!(Bool; class: JClass, methodID: JMethodId; true),
		"CallStaticBooleanMethodV" | "CallStaticBooleanMethodA" => {
			proto!(Bool; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticByteMethod" => proto!(I8; class: JClass, methodID: JMethodId; true),
		"CallStaticByteMethodV" | "CallStaticByteMethodA" => {
			proto!(I8; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticCharMethod" => proto!(U16; class: JClass, methodID: JMethodId; true),
		"CallStaticCharMethodV" | "CallStaticCharMethodA" => {
			proto!(U16; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticShortMethod" => proto!(I16; class: JClass, methodID: JMethodId; true),
		"CallStaticShortMethodV" | "CallStaticShortMethodA" => {
			proto!(I16; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticIntMethod" => proto!(Int; class: JClass, methodID: JMethodId; true),
		"CallStaticIntMethodV" | "CallStaticIntMethodA" => {
			proto!(Int; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticLongMethod" => proto!(Long; class: JClass, methodID: JMethodId; true),
		"CallStaticLongMethodV" | "CallStaticLongMethodA" => {
			proto!(Long; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"CallStaticFloatMethod" | "CallStaticDoubleMethod" => {
			proto!(Fp; class: JClass, methodID: JMethodId; true)
		}
		"CallStaticFloatMethodV"
		| "CallStaticFloatMethodA"
		| "CallStaticDoubleMethodV"
		| "CallStaticDoubleMethodA" => proto!(Fp; class: JClass, methodID: JMethodId, args: Pointer),
		"CallStaticVoidMethod" => proto!(Void; class: JClass, methodID: JMethodId; true),
		"CallStaticVoidMethodV" | "CallStaticVoidMethodA" => {
			proto!(Void; class: JClass, methodID: JMethodId, args: Pointer)
		}
		"GetStaticObjectField" => proto!(JObject; class: JClass, fieldID: JFieldId),
		"GetStaticBooleanField" => proto!(Bool; class: JClass, fieldID: JFieldId),
		"GetStaticByteField" => proto!(I8; class: JClass, fieldID: JFieldId),
		"GetStaticCharField" => proto!(U16; class: JClass, fieldID: JFieldId),
		"GetStaticShortField" => proto!(I16; class: JClass, fieldID: JFieldId),
		"GetStaticIntField" => proto!(Int; class: JClass, fieldID: JFieldId),
		"GetStaticLongField" => proto!(Long; class: JClass, fieldID: JFieldId),
		"GetStaticFloatField" | "GetStaticDoubleField" => {
			proto!(Fp; class: JClass, fieldID: JFieldId)
		}
		"SetStaticObjectField" => proto!(Void; class: JClass, fieldID: JFieldId, value: JObject),
		"SetStaticBooleanField" => proto!(Void; class: JClass, fieldID: JFieldId, value: Bool),
		"SetStaticByteField" => proto!(Void; class: JClass, fieldID: JFieldId, value: I8),
		"SetStaticCharField" => proto!(Void; class: JClass, fieldID: JFieldId, value: U16),
		"SetStaticShortField" => proto!(Void; class: JClass, fieldID: JFieldId, value: I16),
		"SetStaticIntField" => proto!(Void; class: JClass, fieldID: JFieldId, value: Int),
		"SetStaticLongField" => proto!(Void; class: JClass, fieldID: JFieldId, value: Long),
		"SetStaticFloatField" | "SetStaticDoubleField" => {
			proto!(Void; class: JClass, fieldID: JFieldId, value: Fp)
		}
		"NewString" => proto!(JString; unicodeChars: Pointer, len: JSize),
		"GetStringLength" | "GetStringUTFLength" => proto!(JSize; string: JString),
		"GetStringChars" | "GetStringCritical" => proto!(Pointer; string: JString, isCopy: Pointer),
		"ReleaseStringChars" => proto!(Void; string: JString, chars: Pointer),
		"NewStringUTF" => proto!(JString; bytes: Utf),
		"GetStringUTFChars" => proto!(Utf; string: JString, isCopy: Pointer),
		"ReleaseStringUTFChars" => proto!(Void; string: JString, utf: Utf),
		"GetArrayLength" => proto!(JSize; array: JArray),
		"NewObjectArray" => {
			proto!(JObjectArray; length: JSize, elementClass: JClass, initialElement: JObject)
		}
		"GetObjectArrayElement" => proto!(JObject; array: JObjectArray, index: JSize),
		"SetObjectArrayElement" => proto!(Void; array: JObjectArray, index: JSize, value: JObject),
		"NewBooleanArray" | "NewByteArray" | "NewCharArray" | "NewShortArray" | "NewIntArray"
		| "NewLongArray" | "NewFloatArray" | "NewDoubleArray" => proto!(JArray; length: JSize),
		"GetBooleanArrayElements"
		| "GetByteArrayElements"
		| "GetCharArrayElements"
		| "GetShortArrayElements"
		| "GetIntArrayElements"
		| "GetLongArrayElements"
		| "GetFloatArrayElements"
		| "GetDoubleArrayElements"
		| "GetPrimitiveArrayCritical" => proto!(Pointer; array: JArray, isCopy: Pointer),
		"ReleaseBooleanArrayElements"
		| "ReleaseByteArrayElements"
		| "ReleaseCharArrayElements"
		| "ReleaseShortArrayElements"
		| "ReleaseIntArrayElements"
		| "ReleaseLongArrayElements"
		| "ReleaseFloatArrayElements"
		| "ReleaseDoubleArrayElements" => proto!(Void; array: JArray, elems: Pointer, mode: Int),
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
		| "SetDoubleArrayRegion" => proto!(Void; array: JArray, start: JSize, len: JSize, buf: Pointer),
		"RegisterNatives" => proto!(Status; class: JClass, methods: Pointer, count: Int),
		"UnregisterNatives" => proto!(Status; class: JClass),
		"GetJavaVM" => proto!(Status; vm: Pointer),
		"GetStringRegion" => {
			proto!(Void; str: JString, start: JSize, len: JSize, buf: Pointer)
		}
		"GetStringUTFRegion" => {
			proto!(Void; str: JString, start: JSize, len: JSize, buf: OutUtf)
		}
		"ReleasePrimitiveArrayCritical" => proto!(Void; array: JArray, carray: Pointer, mode: Int),
		"ReleaseStringCritical" => proto!(Void; string: JString, carray: Pointer),
		"DeleteWeakGlobalRef" => proto!(Void; obj: JWeak),
		"ExceptionCheck" => proto!(Bool; ),
		"NewDirectByteBuffer" => proto!(JObject; address: Pointer, capacity: Long),
		"GetDirectBufferAddress" => proto!(Pointer; buf: JObject),
		"GetDirectBufferCapacity" => proto!(Long; buf: JObject),
		"GetObjectRefType" => proto!(Int; obj: JObject),
		"DestroyJavaVM" | "DetachCurrentThread" => proto!(Status; ),
		"AttachCurrentThread" | "AttachCurrentThreadAsDaemon" => {
			proto!(Status; envOut: Pointer, thr_args: Pointer)
		}
		"GetEnv" => proto!(Status; env: Pointer, version: Version),
		_ => return None,
	})
}
