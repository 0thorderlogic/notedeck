fn main() {
    // The Tectonic sidecar (bundle.externalBin) must exist for tauri-build. When it
    // hasn't been fetched (scripts/fetch-tectonic.sh), use an empty placeholder:
    // the app ignores it and falls back to an installed TeX.
    let target = std::env::var("TARGET").unwrap_or_default();
    let ext = if target.contains("windows") { ".exe" } else { "" };
    let sidecar = std::path::PathBuf::from(format!("binaries/notedeck-tectonic-{target}{ext}"));
    if !sidecar.exists() {
        println!("cargo:warning=Tectonic sidecar not found; run scripts/fetch-tectonic.sh (or .ps1) to bundle it");
        let _ = std::fs::create_dir_all("binaries");
        let _ = std::fs::write(&sidecar, b"");
    }
    println!("cargo:rerun-if-changed=binaries");
    // frontendDist (the Trunk output) must exist for tauri-build, even for `cargo check` / `cargo test`
    // on a fresh checkout. `cargo tauri build` runs Trunk first (beforeBuildCommand); a bare
    // `cargo run` needs `trunk build` in ../ui-wasm beforehand, otherwise the window is empty.
    let _ = std::fs::create_dir_all("../ui-wasm/dist");
    build_relays();
    tauri_build::build()
}

/// Build the collaboration relay (`crates/notedeck-relay`) as static Linux binaries for the
/// servers NoteDeck copies it to, and hand their paths to `collab.rs` (`include_bytes!`).
/// A target that can't be built (its Rust target is not installed) gets an empty file:
/// live co-editing then reports that servers of that kind are not supported. With
/// `NOTEDECK_REQUIRE_RELAY=1` (release builds) that is an error instead, so no installer
/// ships without its relays.
fn build_relays() {
    use std::path::PathBuf;
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let manifest = PathBuf::from("../crates/notedeck-relay/Cargo.toml");
    println!("cargo:rerun-if-changed=../crates/notedeck-relay/src");
    println!("cargo:rerun-if-changed=../crates/notedeck-relay/Cargo.toml");
    println!("cargo:rerun-if-env-changed=NOTEDECK_REQUIRE_RELAY");
    let required = std::env::var("NOTEDECK_REQUIRE_RELAY").is_ok_and(|v| v == "1");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for (arch, target) in [("X86_64", "x86_64-unknown-linux-musl"), ("AARCH64", "aarch64-unknown-linux-musl")] {
        let target_dir = out.join("relay-target");
        let status = std::process::Command::new(&cargo)
            .args(["build", "--release", "--target", target, "--manifest-path"])
            .arg(&manifest)
            .arg("--target-dir")
            .arg(&target_dir)
            // A separate build: don't inherit this build's flags, or the wrapper meant for
            // workspace members (`cargo clippy` sets it to clippy-driver).
            .env_remove("RUSTC_WORKSPACE_WRAPPER")
            .env_remove("RUSTFLAGS")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env_remove("CARGO_BUILD_TARGET")
            // Static musl binaries link fine with Rust's own linker on any host.
            .env(format!("CARGO_TARGET_{}_UNKNOWN_LINUX_MUSL_LINKER", arch), "rust-lld")
            .status();
        let built = target_dir.join(target).join("release").join("notedeck-relay");
        let dest = out.join(format!("notedeck-relay-{}", arch.to_lowercase()));
        if matches!(status, Ok(s) if s.success()) && built.exists() {
            std::fs::copy(&built, &dest).expect("copy relay");
        } else if required {
            panic!("Could not build the collaboration relay for {target} (rustup target add {target}), and NOTEDECK_REQUIRE_RELAY=1");
        } else {
            println!("cargo:warning=Could not build the collaboration relay for {target} (rustup target add {target}); live co-editing won't work on such servers");
            std::fs::write(&dest, b"").expect("write placeholder");
        }
        println!("cargo:rustc-env=NOTEDECK_RELAY_{arch}={}", dest.display());
    }
}
