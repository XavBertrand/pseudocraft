//! Refuses to build an engine tuned to the build machine.

use std::path::PathBuf;

const REQUIRED: [(&str, &str); 7] = [
    ("GGML_NATIVE", "OFF"),
    ("GGML_AVX", "ON"),
    ("GGML_AVX2", "ON"),
    ("GGML_FMA", "ON"),
    ("GGML_F16C", "ON"),
    ("GGML_BMI2", "ON"),
    ("GGML_AVX512", "OFF"),
];

fn main() {
    let libraries = PathBuf::from(
        std::env::var_os("DEP_TRANSCRIBE_LIB_DIR").expect("the engine did not say where it is"),
    );
    let cache = libraries
        .parent()
        .expect("library directory without a parent")
        .join("build/CMakeCache.txt");
    println!("cargo:rerun-if-changed={}", cache.display());
    println!("cargo:rerun-if-changed=build.rs");
    let text = std::fs::read_to_string(&cache).expect("the engine's CMake cache cannot be read");
    for (option, wanted) in REQUIRED {
        let found = text.lines().find_map(|line| {
            let (name, value) = line.split_once('=')?;
            (name.split_once(':')?.0 == option).then_some(value)
        });
        assert!(
            found == Some(wanted),
            "engine built with {option}={} instead of {wanted}. Run cargo from \
             crates/audio-worker so that its .cargo/config.toml applies, without \
             TRANSCRIBE_CMAKE_ARGS or CMAKE_ARGS overriding it.",
            found.unwrap_or("(absent)")
        );
    }
}
