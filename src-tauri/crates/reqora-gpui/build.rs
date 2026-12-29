//! Embed the Reqora icon and Windows version metadata into the GPUI binary.
//!
//! The build script is a no-op on non-Windows targets so macOS/Linux builds
//! don't need `rc.exe` / `windres`. On Windows it compiles an `.rc` resource
//! that gives `Reqora-GPUI.exe` its Explorer icon and Properties details
//! (product name, version, description) instead of the default generic exe
//! metadata.

fn main() {
    println!("cargo:rerun-if-changed=../../icons/icon.ico");
    println!("cargo:rerun-if-changed=Cargo.toml");

    #[cfg(windows)]
    embed_windows_resources();
}

#[cfg(windows)]
fn embed_windows_resources() {
    // A Windows host may still cross-compile for another target; only embed
    // resources when the target binary is actually a Windows executable.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = tauri_winres::WindowsResource::new();
    res.set_icon("../../icons/icon.ico");
    res.set("FileDescription", "Reqora GPUI");
    res.set("ProductName", "Reqora");
    res.set("OriginalFilename", "Reqora-GPUI.exe");
    res.set("LegalCopyright", "MIT License");
    if let Err(error) = res.compile() {
        panic!("failed to embed Windows resources for reqora-gpui: {error}");
    }
}
