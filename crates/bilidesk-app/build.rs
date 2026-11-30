use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../libs/libmpv-2.dll");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src_dll = manifest_dir.join("..").join("..").join("libs").join("libmpv-2.dll");
    if !src_dll.exists() {
        println!(
            "cargo:warning=libs/libmpv-2.dll not found; place libmpv-2.dll into libs/ for bundled playback"
        );
        return;
    }

    // OUT_DIR is typically target/<profile>/build/<crate>-<hash>/out
    if let Ok(out_dir) = env::var("OUT_DIR") {
        let out_path = PathBuf::from(out_dir);
        if let Some(target_profile_dir) = out_path.ancestors().nth(3) {
            let dst_dll = target_profile_dir.join("libmpv-2.dll");
            let should_copy = match (fs::metadata(&src_dll), fs::metadata(&dst_dll)) {
                (Ok(s), Ok(d)) => s.len() != d.len(),
                (Ok(_), Err(_)) => true,
                _ => false,
            };
            if should_copy {
                let _ = fs::copy(&src_dll, &dst_dll);
            }
        }
    }
}
