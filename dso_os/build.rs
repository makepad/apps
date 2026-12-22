//! Static ARM64 MakepadOS link for `makepad-dso-os`: `linker.ld` at 1 GiB, every C symbol from
//! `makepad-os-std-shim`, and the unwinder from a local static archive (nothing is downloaded).
//! `.cargo/config.toml` picks the toolchain's own LLD, so the link is the same on every host.
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=linker.ld");
    println!("cargo:rerun-if-env-changed=MAKEPADOS_ARM64_UNWIND");
    println!("cargo:rerun-if-env-changed=CC");

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os != "linux" || target_arch != "aarch64" {
        panic!("makepad-dso-os builds only for aarch64-unknown-linux-gnu (got {target_arch}-{target_os})");
    }

    let ld_script = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("linker.ld");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    // std's and the libc crate's `-l` lines: `makepad-os-std-shim` has the symbols.
    for lib in ["c", "m", "rt", "pthread", "dl", "util", "gcc_s", "unwind"] {
        std::fs::write(out.join(format!("lib{lib}.a")), b"!<arch>\n")
            .expect("write empty archive");
    }
    println!("cargo:rustc-link-search=native={}", out.display());

    let unwind_a = find_arm64_unwind().unwrap_or_else(|| panic!(
        "no static aarch64 unwind archive found. Provide one of:\n\
         \x20 1. MAKEPADOS_ARM64_UNWIND=<path to an aarch64 libgcc_eh.a or libunwind.a>\n\
         \x20 2. the GNU cross compiler: aarch64-linux-gnu-gcc (or CC) on PATH, which brings libgcc_eh.a\n\
         \x20 3. an Android NDK at $HOME/.makepad/android_*/ndk/*, which brings libunwind.a"
    ));
    println!("cargo:rerun-if-changed={}", unwind_a.display());

    for arg in ["-static", "--gc-sections", "--icf=safe", "--eh-frame-hdr", "-z", "noexecstack", "--error-limit=0"] {
        println!("cargo:rustc-link-arg-bins={arg}");
    }
    println!("cargo:rustc-link-arg-bins=-T{}", ld_script.display());
    println!("cargo:rustc-link-arg-bins={}", unwind_a.display());
}

/// `MAKEPADOS_ARM64_UNWIND`, then the GNU cross compiler's, then the newest Android NDK's.
fn find_arm64_unwind() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("MAKEPADOS_ARM64_UNWIND") {
        let path = PathBuf::from(explicit);
        assert!(path.is_file(), "MAKEPADOS_ARM64_UNWIND is not a file: {}", path.display());
        return Some(path);
    }
    let cc_candidates: Vec<String> = match std::env::var("CC") {
        Ok(cc) if !cc.is_empty() => vec![cc],
        _ if cfg!(all(target_os = "linux", target_arch = "aarch64")) => vec!["cc".to_string()],
        _ => vec!["aarch64-linux-gnu-gcc".to_string()],
    };
    for cc in cc_candidates {
        if let Ok(output) = Command::new(&cc).arg("-print-file-name=libgcc_eh.a").output() {
            if output.status.success() {
                let path_str = String::from_utf8_lossy(&output.stdout).trim().to_string();
                let path = PathBuf::from(&path_str);
                if path_str.contains('/') && path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    let makepad_dir = home.join(".makepad");
    let mut found = Vec::new();
    for android_dir in sorted_subdirs(&makepad_dir) {
        let Some(name) = android_dir.file_name().and_then(|s| s.to_str()) else { continue };
        if !name.starts_with("android_") {
            continue;
        }
        for ndk_ver in sorted_subdirs(&android_dir.join("ndk")) {
            let prebuilt_root = ndk_ver.join("toolchains/llvm/prebuilt");
            for host_dir in sorted_subdirs(&prebuilt_root) {
                let clang_root = host_dir.join("lib/clang");
                for clang_ver in sorted_subdirs(&clang_root) {
                    let candidate = clang_ver.join("lib/linux/aarch64/libunwind.a");
                    if candidate.is_file() {
                        found.push(candidate);
                    }
                }
            }
        }
    }
    found.pop()
}

fn sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort();
    dirs
}
