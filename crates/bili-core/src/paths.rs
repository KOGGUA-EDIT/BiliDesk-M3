use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub default_download_dir: PathBuf,
    pub default_image_download_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let proj = ProjectDirs::from("io.github", "BiliDeskM3", "BiliDesk-M3");
        let data_dir = proj
            .as_ref()
            .map(|p| p.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("./data"));
        let cache_dir = proj
            .as_ref()
            .map(|p| p.cache_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("./cache"));

        let app_root = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| data_dir.clone());
        let exe_dl_root = app_root.join("Download");
        let dl_root = if fs::create_dir_all(&exe_dl_root).is_ok() {
            exe_dl_root
        } else {
            let fallback = data_dir.join("Download");
            let _ = fs::create_dir_all(&fallback);
            fallback
        };
        let default_download_dir = dl_root.join("视频");
        let default_image_download_dir = dl_root.join("图片");

        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&cache_dir);
        let _ = fs::create_dir_all(&default_download_dir);
        let _ = fs::create_dir_all(&default_image_download_dir);

        // One-time seamless migration from legacy `BiliDesk-Q` data directory (if present)
        if let Some(legacy) = ProjectDirs::from("com", "BiliDeskQ", "BiliDesk-Q") {
            let legacy_data = legacy.data_local_dir();
            if legacy_data.exists() && legacy_data != data_dir {
                for fname in ["settings.json", "session.json", "playback_progress.json"] {
                    let src = legacy_data.join(fname);
                    let dst = data_dir.join(fname);
                    if src.exists() && !dst.exists() {
                        let _ = fs::copy(&src, &dst);
                    }
                }
            }
        }

        Self {
            data_dir,
            cache_dir,
            default_download_dir,
            default_image_download_dir,
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.json")
    }

    pub fn progress_file(&self) -> PathBuf {
        self.data_dir.join("playback_progress.json")
    }

    pub fn short_video_cache_dir(&self) -> PathBuf {
        let dir = self.cache_dir.join("vcache");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn image_cache_dir(&self) -> PathBuf {
        let dir = self.cache_dir.join("imgcache");
        let _ = fs::create_dir_all(&dir);
        dir
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data)?;
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)
}
