fn main() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    println!("cargo:rerun-if-changed=capabilities");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let tauri_runtime_feature = std::env::var_os("CARGO_FEATURE_TAURI_RUNTIME").is_some();

    if target_os == "android" || target_os == "ios" || tauri_runtime_feature {
        tauri_build::build();
    }
}
