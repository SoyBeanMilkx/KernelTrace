use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{class, ffi, msg_send, sel};
use std::sync::OnceLock;
use tauri::{AppHandle, Manager};

static APP: OnceLock<AppHandle> = OnceLock::new();

extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> usize {
	let Some(window) = APP.get().and_then(|app| app.get_webview_window("main")) else {
		return 1;
	};
	let _ = window.unminimize();
	let _ = window.set_focus();
	usize::from(window.close().is_err())
}

pub fn route_quit(app: &AppHandle) {
	let application: Retained<AnyObject> = unsafe { msg_send![class!(NSApplication), sharedApplication] };
	let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*application, delegate] };
	let Some(delegate) = delegate else { return };
	let selector = sel!(applicationShouldTerminate:);
	let class = delegate.class();
	if class.instance_method(selector).is_some() || APP.set(app.clone()).is_err() {
		return;
	}
	type Callback = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> usize;
	unsafe {
		let method = std::mem::transmute::<Callback, Imp>(should_terminate);
		ffi::class_addMethod(std::ptr::from_ref(class).cast_mut(), selector, method, c"Q@:@".as_ptr());
	}
}
