use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use reqwest::header::{ORIGIN, REFERER};
use tokio::io::AsyncWriteExt;

use crate::client::BiliClient;
use crate::error::{BiliError, Result};

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub task_id: String,
    pub title: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub stage: String,
    pub done: bool,
    pub error: Option<String>,
    pub output_path: Option<PathBuf>,
}

impl BiliClient {
    /// Download a stream URL with sequential backup fallback into `dest_part`.
    pub async fn download_stream_to_file<F>(
        &self,
        urls: &[String],
        bvid: &str,
        dest: &Path,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64, u64),
    {
        let referer = format!("https://www.bilibili.com/video/{}", bvid);
        let mut last_err = BiliError::Other("no download URLs".into());

        for url in urls {
            if url.is_empty() {
                continue;
            }
            let resp = self
                .http
                .get(url)
                .header(REFERER, &referer)
                .header(ORIGIN, "https://www.bilibili.com")
                .timeout(std::time::Duration::from_secs(600))
                .send()
                .await;

            match resp {
                Ok(r) if r.status().is_success() => {
                    let total = r.content_length().unwrap_or(0);
                    let mut file = tokio::fs::File::create(dest).await?;
                    let mut stream = r.bytes_stream();
                    let mut written = 0u64;
                    while let Some(chunk) = stream.next().await {
                        let bytes = chunk?;
                        file.write_all(&bytes).await?;
                        written += bytes.len() as u64;
                        on_progress(written, total);
                    }
                    file.flush().await?;
                    return Ok(written);
                }
                Ok(r) => {
                    last_err = BiliError::Other(format!("HTTP {}", r.status()));
                }
                Err(e) => {
                    last_err = BiliError::Http(e);
                }
            }
        }
        Err(last_err)
    }

    /// Download DASH video + audio (or muxed durl) and remux via ffmpeg if present (or save video/audio).
    pub async fn download_video_dash<F>(
        &self,
        bvid: &str,
        video_urls: &[String],
        audio_urls: Option<&[String]>,
        output_mp4: &Path,
        mut on_progress: F,
    ) -> Result<PathBuf>
    where
        F: FnMut(u64, u64, &str),
    {
        if let Some(parent) = output_mp4.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let v_part = output_mp4.with_extension("v.part");
        let a_part = output_mp4.with_extension("a.part");

        let v_bytes = self
            .download_stream_to_file(video_urls, bvid, &v_part, |d, t| {
                on_progress(d, t, "下载视频流");
            })
            .await?;

        if let Some(a_urls) = audio_urls.filter(|u| !u.is_empty()) {
            let _a_bytes = self
                .download_stream_to_file(a_urls, bvid, &a_part, |d, t| {
                    on_progress(v_bytes + d, v_bytes + t, "下载音频流");
                })
                .await?;

            on_progress(v_bytes, v_bytes, "合流 MP4");
            // Try lossless remux via ffmpeg if installed on PATH
            let status = tokio::process::Command::new("ffmpeg")
                .args([
                    "-y",
                    "-i",
                    &v_part.to_string_lossy(),
                    "-i",
                    &a_part.to_string_lossy(),
                    "-c",
                    "copy",
                    "-movflags",
                    "+faststart",
                    &output_mp4.to_string_lossy(),
                ])
                .output()
                .await;

            match status {
                Ok(out) if out.status.success() => {
                    let _ = tokio::fs::remove_file(&v_part).await;
                    let _ = tokio::fs::remove_file(&a_part).await;
                    return Ok(output_mp4.to_path_buf());
                }
                _ => {
                    // Fallback: keep video MP4 and sidecar m4a if ffmpeg is absent
                    tokio::fs::rename(&v_part, output_mp4).await?;
                    let audio_out = output_mp4.with_extension("m4a");
                    let _ = tokio::fs::rename(&a_part, &audio_out).await;
                    return Ok(output_mp4.to_path_buf());
                }
            }
        } else {
            tokio::fs::rename(&v_part, output_mp4).await?;
            Ok(output_mp4.to_path_buf())
        }
    }
}

pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .chars()
        .take(120)
        .collect()
}
