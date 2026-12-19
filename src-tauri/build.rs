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
    tauri_build::build()
}
