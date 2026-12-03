fn main() {
    println!("cargo:rerun-if-changed=.cargo/gnullvm-libs");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_abi = std::env::var("CARGO_CFG_TARGET_ABI").unwrap_or_default();
    if target_os == "windows" && target_abi == "llvm" {
        if let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") {
            let libs = std::path::Path::new(&manifest_dir)
                .join(".cargo")
                .join("gnullvm-libs");
            if libs.exists() {
                println!("cargo:rustc-link-search=native={}", libs.display());
            }
        }
    }
}
