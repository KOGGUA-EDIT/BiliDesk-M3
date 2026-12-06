use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../bilidesk-app/assets/icon.ico");

    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../bilidesk-app/assets/icon.ico");
        res.set("ProductName", "BiliDesk-M3 Installer");
        res.set("FileDescription", "BiliDesk-M3 Material Design 3 Expressive Setup");
        if let Err(err) = res.compile() {
            if !embed_icon_via_windres("../bilidesk-app/assets/icon.ico", "bilidesk-installer") {
                println!(
                    "cargo:warning=Failed to embed Windows icon via winresource ({err}) and windres fallback"
                );
            }
        }
    }
}

#[cfg(windows)]
fn embed_icon_via_windres(rel_ico: &str, bin_name: &str) -> bool {
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return false;
    };
    let Ok(manifest_dir) = env::var("CARGO_MANIFEST_DIR") else {
        return false;
    };
    let src_ico = PathBuf::from(manifest_dir).join(rel_ico);
    if !src_ico.is_file() {
        return false;
    }
    let out_path = PathBuf::from(&out_dir);
    let dst_ico = out_path.join("icon.ico");
    if fs::copy(&src_ico, &dst_ico).is_err() {
        return false;
    }
    let rc_path = out_path.join("app_icon.rc");
    if fs::write(&rc_path, "1 ICON \"icon.ico\"\n").is_err() {
        return false;
    }
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_fmt = if target_arch == "x86" { "pe-i386" } else { "pe-x86-64" };
    let obj_path = out_path.join("app_icon.obj");
    let status = std::process::Command::new("windres")
        .current_dir(&out_path)
        .args([
            "-i",
            "app_icon.rc",
            "-o",
            "app_icon.obj",
            "-O",
            "coff",
            "-F",
            target_fmt,
        ])
        .status();
    match status {
        Ok(s) if s.success() && obj_path.is_file() => {
            println!("cargo:rustc-link-arg-bin={bin_name}={}", obj_path.display());
            true
        }
        _ => false,
    }
}
