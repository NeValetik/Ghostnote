//! LAME (`mp3lame-sys`) checks the CPU with `__builtin_cpu_supports`, which needs `__cpu_model`
//! from clang's runtime library. Rust doesn't link that library, so on Intel Macs we add it.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "macos" || target("CARGO_CFG_TARGET_ARCH") != "x86_64" {
        return;
    }
    match Command::new("clang").arg("--print-runtime-dir").output() {
        Ok(out) if out.status.success() => {
            println!("cargo:rustc-link-search=native={}", String::from_utf8_lossy(&out.stdout).trim());
            println!("cargo:rustc-link-lib=clang_rt.osx");
        }
        _ => println!("cargo:warning=clang's runtime library was not found; linking LAME may fail"),
    }
}
