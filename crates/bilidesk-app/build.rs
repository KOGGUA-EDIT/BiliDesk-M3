use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../libs/libmpv-2.dll");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/shaders");

    // Ship the bundled shader plugin seeds next to the executable (handy as a template for
    // hand-written plugins). The app itself seeds them from embedded copies on first run.
    if let Ok(out_dir) = env::var("OUT_DIR") {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
        let src_dir = manifest_dir.join("assets").join("shaders");
        if src_dir.is_dir() {
            if let Some(target_profile_dir) = PathBuf::from(out_dir)
                .ancestors()
                .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
                .and_then(|p| p.parent())
            {
                let dst_dir = target_profile_dir.join("plugins-seed");
                let _ = fs::create_dir_all(&dst_dir);
                if let Ok(rd) = fs::read_dir(&src_dir) {
                    for e in rd.flatten() {
                        let p = e.path();
                        if p.is_file() {
                            let _ = fs::copy(&p, dst_dir.join(e.file_name()));
                        }
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "BiliDesk-M3");
        res.set("FileDescription", "BiliDesk-M3 - Material Design 3 Expressive Bilibili Client");
        let _ = res.compile();
    }

    // Only bundle Windows libmpv-2.dll when targeting Windows (macOS/Linux use system/Homebrew libmpv)
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src_dll = manifest_dir.join("..").join("..").join("libs").join("libmpv-2.dll");
    if !src_dll.exists() {
        println!(
            "cargo:warning=libs/libmpv-2.dll not found; place libmpv-2.dll into libs/ for bundled playback"
        );
        return;
    }

    if let Ok(out_dir) = env::var("OUT_DIR") {
        let out_path = PathBuf::from(out_dir);
        let profile_dir = out_path
            .ancestors()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
            .and_then(|p| p.parent());
        if let Some(target_profile_dir) = profile_dir {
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
