/// whisper.cpp is configured through rust/.cargo/config.toml, which cargo reads only when it
/// runs inside rust/. Without it the library would be optimized for the build machine (and
/// crash on other CPUs) and be many times slower, so stop instead.
fn check_whisper_settings() {
    for name in ["GGML_NATIVE", "CMAKE_CXX_FLAGS_RELEASE"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let native = std::env::var("GGML_NATIVE").unwrap_or_default();
    let flags = std::env::var("CMAKE_CXX_FLAGS_RELEASE").unwrap_or_default();
    let whisper = std::env::var_os("CARGO_FEATURE_ASR").is_some();
    if whisper && std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc") {
        assert!(
            native.eq_ignore_ascii_case("OFF") && flags.contains("O2"),
            "run cargo inside rust/ so rust/.cargo/config.toml applies (GGML_NATIVE=OFF and /O2 for whisper.cpp)"
        );
    }
}

fn main() {
    check_whisper_settings();
    tauri_build::build()
}
