//! Links llama.cpp, prebuilt and vendored (`native/vendor/llama-cpp/`,
//! built by `native/scripts/build-llama-cpp.sh`), so building the app needs
//! no CMake, and compiles the shim against its header. The archives need
//! Metal, Foundation and the C++ runtime.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let target = std::env::var("TARGET").unwrap();
    let vendor = manifest.join("../../vendor/llama-cpp");
    let dir = vendor.join("lib").join(&target);
    let libs = ["llama", "ggml", "ggml-base", "ggml-cpu", "ggml-metal"];
    for lib in libs {
        let archive = dir.join(format!("lib{lib}.a"));
        if !archive.is_file() {
            panic!("llama.cpp isn't built for {target}: run native/scripts/build-llama-cpp.sh (expected {})", archive.display());
        }
        println!("cargo:rerun-if-changed={}", archive.display());
    }
    println!("cargo:rerun-if-changed={}", vendor.join("VERSION").display());
    println!("cargo:rerun-if-changed=src/shim.c");
    cc::Build::new().file("src/shim.c").include(vendor.join("include")).flag("-std=c11").warnings(true).compile("embed_shim");
    println!("cargo:rustc-link-search=native={}", dir.display());
    for lib in libs {
        println!("cargo:rustc-link-lib=static={lib}");
    }
    for framework in ["Metal", "MetalKit", "Foundation", "Accelerate"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-lib=c++");
    let version = std::fs::read_to_string(vendor.join("VERSION")).unwrap_or_default();
    println!("cargo:rustc-env=LLAMA_CPP_REVISION={}", version.trim());
}
