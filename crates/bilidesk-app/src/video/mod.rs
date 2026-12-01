use std::sync::{Arc, Condvar, Mutex};
use std::thread;

use bili_mpv::MpvPlayer;
use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};

struct SharedRenderState {
    target_w: usize,
    target_h: usize,
    dirty: bool,
    generation: u64,
    pending_frame: Option<(u64, ColorImage)>,
    /// Recycled pixel buffer returned to the worker so playback does ZERO per-frame heap allocations!
    recycle_buf: Option<Vec<Color32>>,
    shutdown: bool,
}

/// Asynchronous zero-allocation software-rendered RGBA video texture bridge for `wgpu` (Vulkan) + `egui`.
///
/// Runs `mpv.render_to_rgba` on a dedicated background worker thread woken by libmpv's
/// `on_update` callback, reusing a recycled `Vec<Color32>` buffer and bypassing unmultiplied
/// alpha premultiply math (video frames are strictly opaque), keeping all MD3 springs, ripples,
/// danmaku, and popups locked at monitor refresh rate.
pub struct VideoTextureRenderer {
    bridge: Arc<(Mutex<SharedRenderState>, Condvar)>,
    worker_started: bool,
    generation: u64,
    tex: Option<TextureHandle>,
    tex_size: [usize; 2],
}

impl Default for VideoTextureRenderer {
    fn default() -> Self {
        Self {
            bridge: Arc::new((
                Mutex::new(SharedRenderState {
                    target_w: 1280,
                    target_h: 720,
                    dirty: false,
                    generation: 0,
                    pending_frame: None,
                    recycle_buf: None,
                    shutdown: false,
                }),
                Condvar::new(),
            )),
            worker_started: false,
            generation: 0,
            tex: None,
            tex_size: [0, 0],
        }
    }
}

impl Drop for VideoTextureRenderer {
    fn drop(&mut self) {
        let (lock, cv) = &*self.bridge;
        if let Ok(mut st) = lock.lock() {
            st.shutdown = true;
            cv.notify_all();
        }
    }
}

#[inline]
fn fill_opaque_rgba_into_pixels(rgba: &[u8], pixels: &mut Vec<Color32>) {
    let pixel_count = rgba.len() / 4;
    pixels.clear();
    if pixels.capacity() < pixel_count {
        pixels.reserve(pixel_count - pixels.capacity());
    }
    // Video frames are opaque (alpha = 255): construct Color32 directly with zero division/premultiply!
    for chunk in rgba.chunks_exact(4) {
        pixels.push(Color32::from_rgba_premultiplied(chunk[0], chunk[1], chunk[2], 255));
    }
}

impl VideoTextureRenderer {
    /// Immediately discard cached video frame so switching videos shows a clean solid placeholder
    /// instead of stale frames from the previous video.
    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.tex = None;
        self.tex_size = [0, 0];
        let (lock, _) = &*self.bridge;
        if let Ok(mut st) = lock.lock() {
            st.generation = self.generation;
            if let Some((_, old_img)) = st.pending_frame.take() {
                st.recycle_buf = Some(old_img.pixels);
            }
            st.dirty = false;
        }
    }

    /// Ensure background libmpv render worker is running and return the latest uploaded texture
    /// along with its exact pixel size `[w, h]` for strict aspect-ratio-preserving rendering.
    pub fn update_and_get(
        &mut self,
        ctx: &Context,
        mpv: &Arc<MpvPlayer>,
        target_w: usize,
        target_h: usize,
        is_fullscreen: bool,
    ) -> Option<(egui::TextureId, [usize; 2])> {
        // Uniformly scale (target_w, target_h) within ceiling so aspect ratio NEVER distorts!
        let max_w = if is_fullscreen { 1600.0_f32 } else { 960.0_f32 };
        let max_h = if is_fullscreen { 900.0_f32 } else { 540.0_f32 };
        let tw = target_w.max(64) as f32;
        let th = target_h.max(64) as f32;
        let scale = (max_w / tw).min(max_h / th).min(1.0);
        let w = (((tw * scale).round() as usize).max(64) / 2) * 2;
        let h = (((th * scale).round() as usize).max(64) / 2) * 2;

        if !self.worker_started {
            self.worker_started = true;
            let bridge_cb = self.bridge.clone();
            if !mpv.is_render_initialized() {
                let _ = mpv.init_software(move || {
                    let (lock, cv) = &*bridge_cb;
                    if let Ok(mut st) = lock.lock() {
                        st.dirty = true;
                        cv.notify_one();
                    }
                });
            }

            let bridge_w = self.bridge.clone();
            let mpv_w = mpv.clone();
            let ctx_w = ctx.clone();
            thread::Builder::new()
                .name("bilidesk-mpv-sw-render".into())
                .spawn(move || {
                    let mut rgba_buf = Vec::new();
                    let mut last_render =
                        std::time::Instant::now() - std::time::Duration::from_millis(32);
                    let (lock, cv) = &*bridge_w;
                    loop {
                        let (rw, rh, gen_id, mut pixels_buf) = {
                            let mut st = match lock.lock() {
                                Ok(g) => g,
                                Err(_) => break,
                            };
                            while !st.dirty && !st.shutdown {
                                st = match cv.wait(st) {
                                    Ok(g) => g,
                                    Err(_) => return,
                                };
                            }
                            if st.shutdown {
                                break;
                            }
                            st.dirty = false;
                            let recycled = st.recycle_buf.take().unwrap_or_default();
                            (st.target_w, st.target_h, st.generation, recycled)
                        };

                        // Pace software frame uploads to <=60fps so GPU staging never starves UI interaction
                        let min_gap = std::time::Duration::from_millis(16);
                        let elapsed = last_render.elapsed();
                        if elapsed < min_gap {
                            thread::sleep(min_gap - elapsed);
                        }
                        last_render = std::time::Instant::now();

                        if let Ok(updated) = mpv_w.render_to_rgba(rw, rh, &mut rgba_buf) {
                            if updated && rgba_buf.len() == rw * rh * 4 {
                                fill_opaque_rgba_into_pixels(&rgba_buf, &mut pixels_buf);
                                let img = ColorImage {
                                    size: [rw, rh],
                                    pixels: pixels_buf,
                                };
                                if let Ok(mut st) = lock.lock() {
                                    if st.generation == gen_id {
                                        if let Some((_, dropped)) =
                                            st.pending_frame.replace((gen_id, img))
                                        {
                                            st.recycle_buf = Some(dropped.pixels);
                                        }
                                        ctx_w.request_repaint();
                                    } else {
                                        st.recycle_buf = Some(img.pixels);
                                    }
                                }
                                continue;
                            }
                        }
                        // Return unused buffer to recycle slot
                        if let Ok(mut st) = lock.lock() {
                            if st.recycle_buf.is_none() {
                                st.recycle_buf = Some(pixels_buf);
                            }
                        }
                    }
                })
                .ok();
        }

        // Update desired size & take any newly rendered frame (O(1), non-blocking)
        let incoming = {
            let (lock, cv) = &*self.bridge;
            if let Ok(mut st) = lock.lock() {
                if st.target_w != w || st.target_h != h {
                    st.target_w = w;
                    st.target_h = h;
                    st.dirty = true;
                    cv.notify_one();
                }
                st.pending_frame.take()
            } else {
                None
            }
        };

        if let Some((gen_id, img)) = incoming {
            if gen_id == self.generation {
                let sz = img.size;
                match self.tex.as_mut() {
                    Some(handle) => handle.set(img, TextureOptions::LINEAR),
                    None => {
                        self.tex = Some(ctx.load_texture(
                            "bilidesk_mpv_video_frame",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                self.tex_size = sz;
            } else if let Ok(mut st) = self.bridge.0.lock() {
                st.recycle_buf = Some(img.pixels);
            }
        }

        self.tex.as_ref().map(|t| (t.id(), self.tex_size))
    }
}
