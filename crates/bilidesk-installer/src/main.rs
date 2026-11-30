#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

const LOGO_BYTES: &[u8] = include_bytes!("../../bilidesk-app/assets/logo.png");
const ICON_BYTES: &[u8] = include_bytes!("../../bilidesk-app/assets/icon.ico");

#[cfg(feature = "embedded-payload")]
const PAYLOAD_APP: &[u8] = include_bytes!("../../../target/release/bilidesk-app.exe");
#[cfg(feature = "embedded-payload")]
const PAYLOAD_MPV: &[u8] = include_bytes!("../../../libs/libmpv-2.dll");

#[derive(Clone, PartialEq)]
enum Stage {
    Configure,
    Installing,
    Done,
    Error(String),
}

#[derive(Clone)]
struct ProgressState {
    fraction: f32,
    message: String,
    done: bool,
    error: Option<String>,
}

struct InstallerApp {
    stage: Stage,
    install_dir: PathBuf,
    create_desktop_shortcut: bool,
    create_start_menu_shortcut: bool,
    logo_tex: Option<egui::TextureHandle>,
    progress: Arc<Mutex<ProgressState>>,
    start_time: Option<f64>,
    warmup_frames: u8,
}

impl InstallerApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_cjk_fonts(&cc.egui_ctx);

        let default_dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
            .join("Programs")
            .join("BiliDesk-M3");

        let logo_tex = load_logo_texture(&cc.egui_ctx);

        Self {
            stage: Stage::Configure,
            install_dir: default_dir,
            create_desktop_shortcut: true,
            create_start_menu_shortcut: true,
            logo_tex,
            progress: Arc::new(Mutex::new(ProgressState {
                fraction: 0.0,
                message: "准备安装…".into(),
                done: false,
                error: None,
            })),
            start_time: None,
            warmup_frames: 0,
        }
    }

    fn start_install(&mut self) {
        self.stage = Stage::Installing;
        let dir = self.install_dir.clone();
        let desktop = self.create_desktop_shortcut;
        let start_menu = self.create_start_menu_shortcut;
        let prog = Arc::clone(&self.progress);

        {
            let mut p = prog.lock().unwrap();
            p.fraction = 0.05;
            p.message = "正在准备安装目录…".into();
            p.done = false;
            p.error = None;
        }

        thread::spawn(move || {
            let res = run_install_steps(&dir, desktop, start_menu, &prog);
            let mut p = prog.lock().unwrap();
            match res {
                Ok(()) => {
                    p.fraction = 1.0;
                    p.message = "安装完成！".into();
                    p.done = true;
                }
                Err(e) => {
                    p.error = Some(e);
                    p.done = true;
                }
            }
        });
    }
}

impl eframe::App for InstallerApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.warmup_frames == 0 {
            self.warmup_frames = 1;
            #[cfg(windows)]
            apply_frameless_popup_style();
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(480.0, 500.0)));
            ctx.request_repaint();
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |_| {});
            return;
        }
        if self.warmup_frames < 3 {
            self.warmup_frames += 1;
            ctx.request_repaint();
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |_| {});
            return;
        }

        // Sync background thread progress
        if self.stage == Stage::Installing {
            ctx.request_repaint();
            let p = self.progress.lock().unwrap().clone();
            if p.done {
                if let Some(err) = p.error {
                    self.stage = Stage::Error(err);
                } else {
                    self.stage = Stage::Done;
                }
            }
        }

        // M3 Expressive dark plum palette matching BiliDesk-M3
        let bg = Color32::from_rgb(20, 17, 27);
        let surface = Color32::from_rgb(31, 26, 42);
        let surface_hi = Color32::from_rgb(41, 35, 56);
        let primary = Color32::from_rgb(203, 184, 255);
        let on_primary = Color32::from_rgb(34, 22, 62);
        let text_main = Color32::from_rgb(238, 232, 248);
        let text_sub = Color32::from_rgb(168, 158, 190);
        let outline = Color32::from_rgba_unmultiplied(203, 184, 255, 36);

        let outer_frame = egui::Frame::NONE.inner_margin(egui::Margin::same(1));

        egui::CentralPanel::default().frame(outer_frame).show(ctx, |ui| {
            // Paint rounded card 1px inset with StrokeKind::Inside so corner AA feathering is NEVER clipped!
            let card_rect = ui.max_rect();
            ui.painter().rect_filled(card_rect, CornerRadius::same(16), bg);
            ui.painter().rect_stroke(
                card_rect,
                CornerRadius::same(16),
                Stroke::new(1.0_f32, outline),
                StrokeKind::Inside,
            );

            // Top draggable bar with minimal close button
            let bar_rect = Rect::from_min_size(card_rect.min, Vec2::new(card_rect.width(), 36.0));
            let drag_resp = ui.interact(
                Rect::from_min_max(bar_rect.min, Pos2::new(bar_rect.max.x - 42.0, bar_rect.max.y)),
                ui.id().with("installer_drag"),
                Sense::drag(),
            );
            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            let close_rect = Rect::from_center_size(
                Pos2::new(bar_rect.max.x - 22.0, bar_rect.center().y + 2.0),
                Vec2::splat(28.0),
            );
            let close_resp = ui.interact(close_rect, ui.id().with("installer_close"), Sense::click());
            if close_resp.hovered() {
                ui.painter().circle_filled(close_rect.center(), 13.0, Color32::from_rgba_unmultiplied(255, 110, 130, 44));
            }
            let c = close_rect.center();
            let x_col = if close_resp.hovered() { Color32::from_rgb(255, 160, 175) } else { text_sub };
            ui.painter().line_segment([Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)], Stroke::new(1.6_f32, x_col));
            ui.painter().line_segment([Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)], Stroke::new(1.6_f32, x_col));
            if close_resp.clicked() {
                #[cfg(windows)]
                hide_active_window();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }

            ui.add_space(22.0);

            egui::Frame::NONE.inner_margin(egui::Margin::symmetric(34, 4)).show(ui, |ui| {
                // Header: Logo + Title
                ui.vertical_centered(|ui| {
                    if let Some(tex) = &self.logo_tex {
                        ui.image(egui::load::SizedTexture::new(tex.id(), Vec2::splat(64.0)));
                    }
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("BiliDesk-M3").size(22.0).strong().color(text_main));
                    ui.add_space(3.0);
                    ui.label(
                        egui::RichText::new("美观、快乐且快速的 Material Design 3 哔哩哔哩客户端")
                            .size(12.5)
                            .color(text_sub),
                    );
                });

                ui.add_space(18.0);

                match self.stage.clone() {
                    Stage::Configure => {
                        // Install location card
                        egui::Frame::NONE
                            .fill(surface)
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::symmetric(14, 12))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new("安装位置").size(12.0).color(text_sub));
                                ui.add_space(6.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(ui.available_width(), 32.0),
                                    Layout::right_to_left(Align::Center),
                                    |ui| {
                                        let browse = pill_button(ui, "更改", surface_hi, primary, 64.0, 30.0);
                                        if browse.clicked() {
                                            if let Some(folder) = rfd::FileDialog::new()
                                                .set_title("选择 BiliDesk-M3 安装目录")
                                                .pick_folder()
                                            {
                                                self.install_dir = if folder.file_name().and_then(|n| n.to_str()) == Some("BiliDesk-M3") {
                                                    folder
                                                } else {
                                                    folder.join("BiliDesk-M3")
                                                };
                                            }
                                        }
                                        ui.add_space(8.0);
                                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(self.install_dir.to_string_lossy().as_ref())
                                                        .size(13.0)
                                                        .color(text_main),
                                                )
                                                .truncate(),
                                            );
                                        });
                                    },
                                );
                            });

                        ui.add_space(12.0);

                        // Minimal shortcut toggles
                        egui::Frame::NONE
                            .fill(surface)
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::symmetric(14, 10))
                            .show(ui, |ui| {
                                m3_checkbox_row(ui, "创建桌面快捷方式", &mut self.create_desktop_shortcut, primary, on_primary, text_main);
                                ui.add_space(6.0);
                                m3_checkbox_row(ui, "添加到开始菜单", &mut self.create_start_menu_shortcut, primary, on_primary, text_main);
                            });

                        ui.add_space(18.0);

                        let label = if self.install_dir.join("bilidesk-app.exe").exists() {
                            "更新安装"
                        } else {
                            "立即安装"
                        };
                        ui.vertical_centered(|ui| {
                            if pill_button(ui, label, primary, on_primary, 200.0, 42.0).clicked() {
                                self.start_time = Some(ctx.input(|i| i.time));
                                self.start_install();
                            }
                        });
                    }

                    Stage::Installing => {
                        let p = self.progress.lock().unwrap().clone();
                        let t0 = self.start_time.unwrap_or(0.0);
                        let elapsed = (ctx.input(|i| i.time) - t0).max(0.0) as f32;

                        ui.add_space(16.0);
                        ui.vertical_centered(|ui| {
                            draw_m3_polygon_loader(ui, 44.0, elapsed, primary);
                            ui.add_space(16.0);
                            ui.label(egui::RichText::new(&p.message).size(13.5).color(text_main));
                            ui.add_space(14.0);

                            // M3 pill progress bar
                            let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(320.0, 8.0), Sense::hover());
                            ui.painter().rect_filled(bar_rect, CornerRadius::same(4), surface_hi);
                            let fill_w = (bar_rect.width() * p.fraction.clamp(0.05, 1.0)).max(16.0);
                            let fill_rect = Rect::from_min_size(bar_rect.min, Vec2::new(fill_w, bar_rect.height()));
                            ui.painter().rect_filled(fill_rect, CornerRadius::same(4), primary);
                        });
                    }

                    Stage::Done => {
                        ui.add_space(14.0);
                        ui.vertical_centered(|ui| {
                            let (badge_rect, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                            ui.painter().circle_filled(badge_rect.center(), 26.0, Color32::from_rgba_unmultiplied(203, 184, 255, 34));
                            let c = badge_rect.center();
                            ui.painter().line_segment([Pos2::new(c.x - 10.0, c.y + 1.0), Pos2::new(c.x - 2.0, c.y + 9.0)], Stroke::new(2.8_f32, primary));
                            ui.painter().line_segment([Pos2::new(c.x - 2.0, c.y + 9.0), Pos2::new(c.x + 12.0, c.y - 8.0)], Stroke::new(2.8_f32, primary));

                            ui.add_space(12.0);
                            ui.label(egui::RichText::new("安装完成！").size(17.0).strong().color(text_main));
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(format!("已安装到 {}", self.install_dir.display()))
                                    .size(12.0)
                                    .color(text_sub),
                            );

                            ui.add_space(24.0);
                            ui.horizontal(|ui| {
                                ui.add_space(68.0);
                                if pill_button(ui, "立即启动", primary, on_primary, 140.0, 40.0).clicked() {
                                    let exe = self.install_dir.join("bilidesk-app.exe");
                                    let _ = Command::new(&exe).current_dir(&self.install_dir).spawn();
                                    #[cfg(windows)]
                                    hide_active_window();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                ui.add_space(12.0);
                                if pill_button(ui, "完成", surface_hi, text_main, 110.0, 40.0).clicked() {
                                    #[cfg(windows)]
                                    hide_active_window();
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            });
                        });
                    }

                    Stage::Error(err) => {
                        ui.add_space(12.0);
                        ui.vertical_centered(|ui| {
                            ui.label(egui::RichText::new("安装未完成").size(16.0).strong().color(Color32::from_rgb(255, 160, 175)));
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(&err).size(12.5).color(text_sub));
                            ui.add_space(20.0);
                            if pill_button(ui, "返回重试", surface_hi, text_main, 130.0, 38.0).clicked() {
                                self.stage = Stage::Configure;
                            }
                        });
                    }
                }
            });
        });
    }
}

fn run_install_steps(
    dir: &Path,
    desktop: bool,
    start_menu: bool,
    prog: &Arc<Mutex<ProgressState>>,
) -> Result<(), String> {
    let set_prog = |f: f32, msg: &str| {
        let mut p = prog.lock().unwrap();
        p.fraction = f;
        p.message = msg.to_string();
    };

    set_prog(0.15, "正在创建安装目录…");
    fs::create_dir_all(dir).map_err(|e| format!("无法创建目录: {e}"))?;

    // Stop running app if updating
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = Command::new("taskkill")
            .args(["/F", "/IM", "bilidesk-app.exe"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    set_prog(0.40, "正在释放主程序与播放器核心…");
    let dst_exe = dir.join("bilidesk-app.exe");
    let dst_mpv = dir.join("libmpv-2.dll");
    let dst_ico = dir.join("icon.ico");

    #[cfg(feature = "embedded-payload")]
    {
        fs::write(&dst_exe, PAYLOAD_APP).map_err(|e| format!("写入主程序失败: {e}"))?;
        fs::write(&dst_mpv, PAYLOAD_MPV).map_err(|e| format!("写入 libmpv-2.dll 失败: {e}"))?;
    }

    #[cfg(not(feature = "embedded-payload"))]
    {
        let (src_exe, src_mpv) = locate_local_payload()?;
        fs::copy(&src_exe, &dst_exe).map_err(|e| format!("复制主程序失败: {e}"))?;
        if let Some(mpv) = src_mpv {
            let _ = fs::copy(&mpv, &dst_mpv);
        }
    }

    let _ = fs::write(&dst_ico, ICON_BYTES);

    // Copy self as uninstaller
    if let Ok(self_exe) = std::env::current_exe() {
        let _ = fs::copy(&self_exe, dir.join("uninstall.exe"));
    }

    set_prog(0.75, "正在创建快捷方式…");
    #[cfg(windows)]
    {
        if desktop {
            let _ = create_shortcut_ps("Desktop", &dst_exe, dir, &dst_ico);
        }
        if start_menu {
            let _ = create_shortcut_ps("StartMenu", &dst_exe, dir, &dst_ico);
        }
        set_prog(0.90, "正在注册应用信息…");
        let _ = register_uninstall_entry(dir, &dst_ico);
    }

    Ok(())
}

#[cfg(not(feature = "embedded-payload"))]
fn locate_local_payload() -> Result<(PathBuf, Option<PathBuf>), String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));

    let candidates = [
        exe_dir.join("bilidesk-app.exe"),
        PathBuf::from("target/release/bilidesk-app.exe"),
        PathBuf::from("target/debug/bilidesk-app.exe"),
    ];
    let src_exe = candidates
        .into_iter()
        .find(|p| p.exists())
        .ok_or_else(|| "未找到 bilidesk-app.exe（请先构建 release 或使用内置载荷版本）".to_string())?;

    let mpv_candidates = [
        exe_dir.join("libmpv-2.dll"),
        src_exe.parent().unwrap_or(Path::new(".")).join("libmpv-2.dll"),
        PathBuf::from("libs/libmpv-2.dll"),
    ];
    let src_mpv = mpv_candidates.into_iter().find(|p| p.exists());
    Ok((src_exe, src_mpv))
}

#[cfg(windows)]
fn create_shortcut_ps(kind: &str, target: &Path, workdir: &Path, icon: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let lnk_expr = if kind == "Desktop" {
        "[Environment]::GetFolderPath('Desktop') + '\\BiliDesk-M3.lnk'"
    } else {
        "[Environment]::GetFolderPath('Programs') + '\\BiliDesk-M3.lnk'"
    };
    let t = target.to_string_lossy().replace('\'', "''");
    let w = workdir.to_string_lossy().replace('\'', "''");
    let i = icon.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $s = $ws.CreateShortcut({lnk_expr}); \
         $s.TargetPath = '{t}'; \
         $s.WorkingDirectory = '{w}'; \
         $s.IconLocation = '{i},0'; \
         $s.Description = 'BiliDesk-M3'; \
         $s.Save()"
    );
    let out = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).to_string())
    }
}

#[cfg(windows)]
fn register_uninstall_entry(dir: &Path, icon: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\BiliDesk-M3";
    let uninst = format!("\"{}\" --uninstall", dir.join("uninstall.exe").display());
    let pairs = [
        ("DisplayName", "BiliDesk-M3"),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", "BiliDesk-M3"),
        ("InstallLocation", &dir.to_string_lossy()),
        ("DisplayIcon", &icon.to_string_lossy()),
        ("UninstallString", &uninst),
    ];
    for (name, val) in pairs {
        let _ = Command::new("reg")
            .args(["add", key, "/v", name, "/t", "REG_SZ", "/d", val, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    Ok(())
}

#[cfg(windows)]
fn run_uninstall() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "bilidesk-app.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let script = "\
        Remove-Item -Force -ErrorAction SilentlyContinue ([Environment]::GetFolderPath('Desktop') + '\\BiliDesk-M3.lnk'); \
        Remove-Item -Force -ErrorAction SilentlyContinue ([Environment]::GetFolderPath('Programs') + '\\BiliDesk-M3.lnk'); \
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\BiliDesk-M3'";
    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let d = dir.to_string_lossy().replace('"', "\"\"");
            let _ = Command::new("cmd")
                .args(["/C", &format!("ping 127.0.0.1 -n 2 > nul & rmdir /S /Q \"{d}\"")])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
}

fn pill_button(ui: &mut egui::Ui, label: &str, fill: Color32, text_color: Color32, w: f32, h: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let bg = if resp.is_pointer_button_down_on() {
        Color32::from_rgba_unmultiplied(
            fill.r().saturating_sub(14),
            fill.g().saturating_sub(14),
            fill.b().saturating_sub(14),
            fill.a(),
        )
    } else if resp.hovered() {
        Color32::from_rgba_unmultiplied(
            fill.r().saturating_add(12),
            fill.g().saturating_add(12),
            fill.b().saturating_add(12),
            fill.a(),
        )
    } else {
        fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same((h / 2.0) as u8), bg);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.5),
        text_color,
    );
    resp
}

fn m3_checkbox_row(
    ui: &mut egui::Ui,
    label: &str,
    checked: &mut bool,
    primary: Color32,
    on_primary: Color32,
    text_main: Color32,
) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    if resp.clicked() {
        *checked = !*checked;
    }
    let box_rect = Rect::from_center_size(Pos2::new(rect.min.x + 12.0, rect.center().y), Vec2::splat(18.0));
    if *checked {
        ui.painter().rect_filled(box_rect, CornerRadius::same(5), primary);
        let c = box_rect.center();
        ui.painter().line_segment([Pos2::new(c.x - 4.5, c.y + 0.5), Pos2::new(c.x - 1.0, c.y + 4.0)], Stroke::new(2.0_f32, on_primary));
        ui.painter().line_segment([Pos2::new(c.x - 1.0, c.y + 4.0), Pos2::new(c.x + 5.0, c.y - 3.5)], Stroke::new(2.0_f32, on_primary));
    } else {
        ui.painter().rect_stroke(box_rect, CornerRadius::same(5), Stroke::new(1.6_f32, Color32::from_rgb(138, 128, 160)), StrokeKind::Inside);
    }
    ui.painter().text(
        Pos2::new(rect.min.x + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.5),
        text_main,
    );
}

fn draw_m3_polygon_loader(ui: &mut egui::Ui, size: f32, t: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let center = rect.center();
    let r_base = size * 0.42;
    let rot = t * 1.9;
    let lobes = 8.0_f32;
    let amp = size * (0.055 + 0.02 * (t * 3.0).sin());
    let steps = 72;
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let a = std::f32::consts::TAU * (i as f32) / (steps as f32);
        let r = r_base + amp * (lobes * a).cos();
        let theta = a + rot;
        pts.push(Pos2::new(center.x + r * theta.cos(), center.y + r * theta.sin()));
    }
    ui.painter().add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

fn load_logo_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(LOGO_BYTES).ok()?.to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    Some(ctx.load_texture("installer_logo", color_img, egui::TextureOptions::LINEAR))
}

fn install_cjk_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyhbd.ttc",
        r"C:\Windows\Fonts\simhei.ttf",
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(path) {
            fonts.font_data.insert("cjk".into(), FontData::from_owned(bytes).into());
            fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "cjk".into());
            fonts.families.entry(FontFamily::Monospace).or_default().push("cjk".into());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(windows)]
fn apply_frameless_popup_style() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> isize;
        fn GetWindowLongW(hwnd: isize, nindex: i32) -> i32;
        fn SetWindowLongW(hwnd: isize, nindex: i32, dwnewlong: i32) -> i32;
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    }
    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, val: *const u32, size: u32) -> i32;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd == 0 {
            return;
        }
        const GWL_STYLE: i32 = -16;
        const WS_POPUP: i32 = 0x80000000_u32 as i32;
        const WS_VISIBLE: i32 = 0x10000000;
        const WS_MINIMIZEBOX: i32 = 0x00020000;
        const SWP_FRAMECHANGED: u32 = 0x0020;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        let _ = GetWindowLongW(hwnd, GWL_STYLE);
        SetWindowLongW(hwnd, GWL_STYLE, WS_POPUP | WS_VISIBLE | WS_MINIMIZEBOX);
        let donotround: u32 = 1;
        let _ = DwmSetWindowAttribute(hwnd, 33, &donotround, 4);
        let color_none: u32 = 0xFFFFFFFE;
        let _ = DwmSetWindowAttribute(hwnd, 34, &color_none, 4);
        SetWindowPos(hwnd, 0, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
    }
}

#[cfg(windows)]
fn hide_active_window() {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> isize;
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    }
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd != 0 {
            ShowWindow(hwnd, 0); // SW_HIDE
        }
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--uninstall") {
        run_uninstall();
        return Ok(());
    }

    let icon = image::load_from_memory(LOGO_BYTES).ok().map(|img| {
        let rgba = img.to_rgba8();
        egui::IconData {
            width: rgba.width(),
            height: rgba.height(),
            rgba: rgba.into_raw(),
        }
    });

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("安装 BiliDesk-M3")
        .with_inner_size([480.0, 500.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(true);
    if let Some(ic) = icon {
        viewport = viewport.with_icon(ic);
    }

    let options = eframe::NativeOptions {
        persist_window: false,
        viewport,
        centered: true,
        renderer: eframe::Renderer::Wgpu,
        wgpu_options: egui_wgpu::WgpuConfiguration {
            wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(egui_wgpu::WgpuSetupCreateNew {
                instance_descriptor: egui_wgpu::wgpu::InstanceDescriptor {
                    backends: egui_wgpu::wgpu::Backends::VULKAN | egui_wgpu::wgpu::Backends::DX12,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };

    eframe::run_native(
        "BiliDesk-M3 Setup",
        options,
        Box::new(|cc| Ok(Box::new(InstallerApp::new(cc)))),
    )
}
