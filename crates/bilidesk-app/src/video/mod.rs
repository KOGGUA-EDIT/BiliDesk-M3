use bili_mpv::MpvPlayer;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};

/// Reusable software-rendered RGBA video texture bridge for `wgpu` (Vulkan) + `egui`.
#[derive(Default)]
pub struct VideoTextureRenderer {
    rgba_buf: Vec<u8>,
    tex: Option<TextureHandle>,
    tex_size: [usize; 2],
}

impl VideoTextureRenderer {
    /// Ensure `libmpv` SW render context is initialized, pull any new video frame,
    /// and upload/update the `egui::TextureHandle` ready for zero-overhead Vulkan drawing.
    pub fn update_and_get(
        &mut self,
        ctx: &Context,
        mpv: &MpvPlayer,
        target_w: usize,
        target_h: usize,
    ) -> Option<egui::TextureId> {
        if !mpv.is_render_initialized() {
            let repaint_ctx = ctx.clone();
            let _ = mpv.init_software(move || {
                repaint_ctx.request_repaint();
            });
        }

        // Clamp render resolution to crisp 1080p ceiling for ultra-smooth Vulkan texture upload
        let w = target_w.clamp(64, 1920);
        let h = target_h.clamp(64, 1080);

        let size_changed = self.tex_size != [w, h];
        if size_changed {
            self.rgba_buf.clear();
        }

        if let Ok(updated) = mpv.render_to_rgba(w, h, &mut self.rgba_buf) {
            if (updated || size_changed || self.tex.is_none()) && self.rgba_buf.len() == w * h * 4 {
                let img = ColorImage::from_rgba_unmultiplied([w, h], &self.rgba_buf);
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
                self.tex_size = [w, h];
            }
        }

        self.tex.as_ref().map(|t| t.id())
    }
}
