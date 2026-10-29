//! Links Ghostty's libghostty-vt, prebuilt and vendored as T3 Code vendors
//! it (`native/vendor/libghostty-vt/`, built by
//! `native/scripts/build-libghostty-vt.sh`), so building the app needs no
//! Zig. The archive needs only libSystem, which every macOS binary links.

use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let target = std::env::var("TARGET").unwrap();
    let vendor = manifest.join("../../vendor/libghostty-vt");
    let dir = vendor.join("lib").join(&target);
    let archive = dir.join("libghostty-vt.a");
    if !archive.is_file() {
        panic!("libghostty-vt isn't built for {target}: run native/scripts/build-libghostty-vt.sh (expected {})", archive.display());
    }
    println!("cargo:rerun-if-changed={}", archive.display());
    println!("cargo:rerun-if-changed={}", vendor.join("VERSION").display());
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");
    let version = std::fs::read_to_string(vendor.join("VERSION")).unwrap_or_default();
    println!("cargo:rustc-env=GHOSTTY_REVISION={}", version.trim());
}
