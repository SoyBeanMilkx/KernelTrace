fn main() {
	if std::env::var("PROFILE").as_deref() == Ok("release") {
		println!("cargo:rerun-if-changed=../dist");
	}
	tauri_build::build();
}
