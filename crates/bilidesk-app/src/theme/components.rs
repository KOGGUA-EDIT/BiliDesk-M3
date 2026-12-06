#![allow(dead_code)]

use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::time::Instant;

use egui::{
    Align2, Area, Color32, CornerRadius, CursorIcon, FontId, Id, LayerId, Mesh, Order, Painter,
    Pos2, Rect, ResizeDirection, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
    ViewportCommand, pos2, vec2,
};

use super::motion::{SpringSpec, lerp_color, spring, spring_with_velocity};
use super::tokens::{
    Md3Tokens, SHAPE_MD, SHAPE_SM, SPACE_2, STATE_FOCUS, STATE_HOVER, STATE_PRESS,
    TYPE_BODY_MEDIUM, TYPE_BODY_SMALL, TYPE_LABEL_LARGE, TYPE_LABEL_MEDIUM, font_medium,
};

/// Material Design 3 expanding circular click ripple (expands outward while fading opacity to 0).
#[derive(Clone, Copy)]
struct RippleState {
    origin: Pos2,
    started: Instant,
}

pub fn trigger_m3_ripple(ctx: &egui::Context, id: Id, origin: Pos2) {
    ctx.data_mut(|d| {
        d.insert_temp(
            id.with("m3_ripple"),
            RippleState {
                origin,
                started: Instant::now(),
            },
        );
    });
    ctx.request_repaint();
}

/// Clamp a 2D point strictly inside a rounded rectangle of corner radius `r`.
fn clamp_to_rounded_rect(p: Pos2, rect: Rect, r: f32) -> Pos2 {
    let r = r.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let x = p.x.clamp(rect.left(), rect.right());
    let y = p.y.clamp(rect.top(), rect.bottom());
    if r <= 0.5 {
        return pos2(x, y);
    }
    let corners = [
        (rect.left() + r, rect.top() + r, x < rect.left() + r && y < rect.top() + r),
        (rect.right() - r, rect.top() + r, x > rect.right() - r && y < rect.top() + r),
        (rect.left() + r, rect.bottom() - r, x < rect.left() + r && y > rect.bottom() - r),
        (rect.right() - r, rect.bottom() - r, x > rect.right() - r && y > rect.bottom() - r),
    ];
    for (cx, cy, in_corner) in corners {
        if in_corner {
            let dx = x - cx;
            let dy = y - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > r && dist > 1e-4 {
                let s = r / dist;
                return pos2(cx + dx * s, cy + dy * s);
            }
        }
    }
    pos2(x, y)
}

/// Exact analytical ray intersection from interior point `origin` along unit direction `(dx, dy)`
/// to the boundary of convex rounded rectangle `(rect, r)`. Guarantees monotonic polar radii ->
/// ZERO triangle folding, ZERO bright artifact pixels, ZERO jagged edges!
fn ray_rounded_rect_dist(origin: Pos2, dx: f32, dy: f32, rect: Rect, r: f32) -> f32 {
    let r = r.clamp(0.0, rect.width().min(rect.height()) * 0.5);
    let tx = if dx > 1e-6 {
        (rect.right() - origin.x) / dx
    } else if dx < -1e-6 {
        (rect.left() - origin.x) / dx
    } else {
        f32::INFINITY
    };
    let ty = if dy > 1e-6 {
        (rect.bottom() - origin.y) / dy
    } else if dy < -1e-6 {
        (rect.top() - origin.y) / dy
    } else {
        f32::INFINITY
    };
    let t_box = tx.min(ty).max(0.0);
    if r <= 0.5 || !t_box.is_finite() {
        return t_box;
    }
    let px = origin.x + dx * t_box;
    let py = origin.y + dy * t_box;
    let corner = if px < rect.left() + r && py < rect.top() + r {
        Some((rect.left() + r, rect.top() + r))
    } else if px > rect.right() - r && py < rect.top() + r {
        Some((rect.right() - r, rect.top() + r))
    } else if px < rect.left() + r && py > rect.bottom() - r {
        Some((rect.left() + r, rect.bottom() - r))
    } else if px > rect.right() - r && py > rect.bottom() - r {
        Some((rect.right() - r, rect.bottom() - r))
    } else {
        None
    };
    if let Some((cx, cy)) = corner {
        let ox = origin.x - cx;
        let oy = origin.y - cy;
        let b = ox * dx + oy * dy;
        let c = ox * ox + oy * oy - r * r;
        let disc = (b * b - c).max(0.0);
        let t_arc = (-b + disc.sqrt()).max(0.0);
        return t_arc.min(t_box);
    }
    t_box
}

pub fn paint_m3_ripple_rounded(
    ctx: &egui::Context,
    painter: &Painter,
    id: Id,
    clip_rect: Rect,
    corner_radius: f32,
    color: Color32,
) {
    let Some(st) = ctx.data_mut(|d| d.get_temp::<RippleState>(id.with("m3_ripple"))) else {
        return;
    };
    let dur = 0.40_f32;
    let elapsed = st.started.elapsed().as_secs_f32();
    if elapsed >= dur {
        ctx.data_mut(|d| d.remove::<RippleState>(id.with("m3_ripple")));
        return;
    }
    if clip_rect.width() <= 2.0 || clip_rect.height() <= 2.0 {
        return;
    }
    let t = (elapsed / dur).clamp(0.0, 1.0);
    let ease = 1.0 - (1.0 - t).powi(3);
    let inner_bounds = clip_rect.shrink(0.5);
    let center = clamp_to_rounded_rect(st.origin, inner_bounds, (corner_radius - 0.5).max(0.0));
    let max_r = clip_rect.center().distance(center) + clip_rect.size().length() * 0.55;
    let radius = 4.0 + max_r * ease;
    let alpha = ((1.0 - t).powf(1.35) * 0.24 * 255.0).round() as u8;
    if alpha > 0 {
        let col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        let col_zero = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 0);
        let feather_px = 1.6_f32;
        let r = corner_radius.clamp(0.0, clip_rect.width().min(clip_rect.height()) * 0.5);

        // Combine 72 uniform angles WITH exact polar angles aimed at all 4 rounded corners
        // and corner-arc subdivisions so ultra-wide/flat pills (e.g. 340x36) NEVER cut corners
        // diagonally or form weird diamond polygons!
        let mut angles: Vec<f32> = Vec::with_capacity(112);
        let uniform = 72usize;
        for i in 0..uniform {
            angles.push((i as f32 / uniform as f32) * TAU - PI);
        }
        let corner_arcs: [(f32, f32, f32, f32); 4] = [
            (clip_rect.right() - r, clip_rect.bottom() - r, 0.0, FRAC_PI_2),
            (clip_rect.left() + r, clip_rect.bottom() - r, FRAC_PI_2, PI),
            (clip_rect.left() + r, clip_rect.top() + r, -PI, -FRAC_PI_2),
            (clip_rect.right() - r, clip_rect.top() + r, -FRAC_PI_2, 0.0),
        ];
        for (cx, cy, a0, a1) in corner_arcs {
            for k in 0..=6 {
                let ca = a0 + (a1 - a0) * (k as f32 / 6.0);
                let px = cx + ca.cos() * r;
                let py = cy + ca.sin() * r;
                let dx = px - center.x;
                let dy = py - center.y;
                if dx * dx + dy * dy > 1.0 {
                    angles.push(dy.atan2(dx));
                }
            }
        }
        angles.sort_by(|a, b| a.total_cmp(b));
        angles.dedup_by(|a, b| (*a - *b).abs() < 0.004);
        let steps = angles.len();
        if steps < 3 {
            return;
        }

        let mut mesh = Mesh::default();
        // Vertex 0: interior origin
        mesh.colored_vertex(center, col);
        let mut r_edges = Vec::with_capacity(steps);
        let mut dirs = Vec::with_capacity(steps);
        for &a in &angles {
            let (dx, dy) = (a.cos(), a.sin());
            dirs.push((dx, dy));
            r_edges.push(ray_rounded_rect_dist(center, dx, dy, clip_rect, corner_radius));
        }
        // Vertices 1..=steps: inner solid perimeter strictly inside r_out <= r_edge
        for i in 0..steps {
            let (dx, dy) = dirs[i];
            let r_edge = r_edges[i];
            let r_out = (radius + feather_px).min(r_edge);
            let r_in = (r_out - feather_px * 1.4).max(0.0).min((radius - feather_px * 0.6).max(0.0));
            mesh.colored_vertex(pos2(center.x + dx * r_in, center.y + dy * r_in), col);
        }
        // Vertices (1+steps)..=(2*steps): outer AA feather perimeter strictly <= r_edge (alpha = 0)
        for i in 0..steps {
            let (dx, dy) = dirs[i];
            let r_edge = r_edges[i];
            let r_out = (radius + feather_px).min(r_edge);
            mesh.colored_vertex(pos2(center.x + dx * r_out, center.y + dy * r_out), col_zero);
        }
        for i in 0..steps {
            let i0 = 1 + i as u32;
            let i1 = 1 + ((i + 1) % steps) as u32;
            let o0 = 1 + steps as u32 + i as u32;
            let o1 = 1 + steps as u32 + ((i + 1) % steps) as u32;
            mesh.add_triangle(0, i0, i1);
            mesh.add_triangle(i0, o0, o1);
            mesh.add_triangle(i0, o1, i1);
        }
        painter.add(Shape::mesh(mesh));
    }
    ctx.request_repaint();
}

/// Material Design 3 Expressive Connected Toggle Button Group (NO slider pill!).
/// Unselected items are soft pill capsules (16px radius); selected item highlights with primary
/// container color, checkmark icon, and morphs smoothly into a crisp squircle (8px radius)!
pub fn m3_expressive_toggle_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    options: &[(T, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        for (idx, (val, label)) in options.iter().enumerate() {
            let selected = *current == *val;
            let sel_t = spring(
                ui.ctx(),
                id.with(("m3-etg", idx)),
                if selected { 1.0 } else { 0.0 },
                SpringSpec::EMPHASIZED_DECELERATE,
            )
            .clamp(0.0, 1.0);

            let font = FontId::new(12.5, font_medium());
            let galley = ui.painter().layout_no_wrap((*label).to_string(), font.clone(), Color32::WHITE);
            let check_w = 14.0 * sel_t;
            let btn_w = (galley.size().x + 24.0 + check_w).max(64.0);
            let btn_h = 30.0_f32;
            let (rect, resp) = ui.allocate_exact_size(vec2(btn_w, btn_h), Sense::click());
            if resp.clicked() && !selected {
                *current = *val;
                changed = true;
                let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
                trigger_m3_ripple(ui.ctx(), resp.id, origin);
            }

            // Shape Morphing: unselected pill (15px) <-> selected M3E rounded square (8px)!
            let radius = 15.0 - 7.0 * sel_t;
            let cr = CornerRadius::same(radius.round() as u8);
            let base_bg = lerp_color(tokens.surface_container_high, tokens.secondary_container, sel_t);
            let bg = if resp.hovered() {
                Md3Tokens::state_layer(base_bg, tokens.on_surface, STATE_HOVER)
            } else {
                base_bg
            };
            let fg = lerp_color(tokens.on_surface_variant, tokens.on_secondary_container, sel_t);

            ui.painter().rect_filled(rect, cr, bg);
            paint_m3_ripple_rounded(ui.ctx(), ui.painter(), resp.id, rect, radius, fg);

            let total_content_w = galley.size().x + if sel_t > 0.15 { 14.0 * sel_t } else { 0.0 };
            let start_x = rect.center().x - total_content_w * 0.5;
            if sel_t > 0.15 {
                let ck_col = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), (sel_t * 255.0) as u8);
                let cx = start_x + 5.0;
                let cy = rect.center().y;
                ui.painter().line_segment(
                    [pos2(cx - 3.5, cy), pos2(cx - 1.0, cy + 2.8)],
                    Stroke::new(1.6_f32, ck_col),
                );
                ui.painter().line_segment(
                    [pos2(cx - 1.0, cy + 2.8), pos2(cx + 3.8, cy - 2.8)],
                    Stroke::new(1.6_f32, ck_col),
                );
            }
            let text_x = start_x + if sel_t > 0.15 { 14.0 * sel_t } else { 0.0 };
            ui.painter().galley(
                pos2(text_x, rect.center().y - galley.size().y * 0.5),
                galley,
                fg,
            );
        }
    });
    changed
}

pub fn paint_m3_ripple(
    ctx: &egui::Context,
    painter: &Painter,
    id: Id,
    clip_rect: Rect,
    color: Color32,
) {
    paint_m3_ripple_rounded(ctx, painter, id, clip_rect, 12.0, color);
}

/// Crisp vector icons for original BiliDesk 4-item Navigation Rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RailIcon {
    Home,
    Dynamic,
    Mine,
    Settings,
}

fn draw_rail_icon(
    painter: &Painter,
    center: Pos2,
    icon: RailIcon,
    color: Color32,
    bg_cutout: Color32,
    filled: bool,
) {
    let s = Stroke::new(1.75_f32, color);
    let fill_col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 190);
    match icon {
        RailIcon::Home => {
            // Identical silhouette for both unselected and selected: stroke always present, fill inside when active
            let pts = vec![
                pos2(center.x, center.y - 7.4),
                pos2(center.x + 7.2, center.y - 1.2),
                pos2(center.x + 5.6, center.y - 1.2),
                pos2(center.x + 5.6, center.y + 6.6),
                pos2(center.x - 5.6, center.y + 6.6),
                pos2(center.x - 5.6, center.y - 1.2),
                pos2(center.x - 7.2, center.y - 1.2),
            ];
            if filled {
                // Fill roof triangle + house body with exact same outline
                painter.add(Shape::convex_polygon(
                    vec![
                        pos2(center.x, center.y - 7.4),
                        pos2(center.x + 7.2, center.y - 1.2),
                        pos2(center.x - 7.2, center.y - 1.2),
                    ],
                    fill_col,
                    Stroke::NONE,
                ));
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(center.x - 5.6, center.y - 1.2),
                        pos2(center.x + 5.6, center.y + 6.6),
                    ),
                    0.0,
                    fill_col,
                );
            }
            painter.add(Shape::closed_line(pts, s));
        }
        RailIcon::Dynamic => {
            // 4-point sparkle with identical outer contour; fill + stroke on active
            let pts = vec![
                pos2(center.x, center.y - 7.5),
                pos2(center.x + 2.3, center.y - 2.3),
                pos2(center.x + 7.5, center.y),
                pos2(center.x + 2.3, center.y + 2.3),
                pos2(center.x, center.y + 7.5),
                pos2(center.x - 2.3, center.y + 2.3),
                pos2(center.x - 7.5, center.y),
                pos2(center.x - 2.3, center.y - 2.3),
            ];
            if filled {
                let mut mesh = Mesh::default();
                mesh.colored_vertex(center, fill_col);
                for &p in &pts {
                    mesh.colored_vertex(p, fill_col);
                }
                let n = pts.len() as u32;
                for i in 0..n {
                    mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % n));
                }
                painter.add(Shape::mesh(mesh));
            }
            painter.add(Shape::closed_line(pts, s));
        }
        RailIcon::Mine => {
            // Identical head + shoulder capsule silhouette; fill + stroke when selected
            let head_c = pos2(center.x, center.y - 3.6);
            let body = Rect::from_center_size(pos2(center.x, center.y + 4.8), vec2(12.0, 6.2));
            let body_r = CornerRadius { nw: 6, ne: 6, sw: 2, se: 2 };
            if filled {
                painter.circle_filled(head_c, 3.4, fill_col);
                painter.rect_filled(body, body_r, fill_col);
            }
            painter.circle_stroke(head_c, 3.4, s);
            painter.rect_stroke(body, body_r, s, StrokeKind::Middle);
        }
        RailIcon::Settings => {
            // True 8-tooth precision gear (identical silhouette in both states; fill + stroke when active)
            let teeth = 8usize;
            let r_outer = 8.1_f32;
            let r_root = 5.9_f32;
            let r_hole = 2.6_f32;
            let mut outline = Vec::with_capacity(teeth * 4);
            for i in 0..teeth {
                let base = (i as f32) * (TAU / teeth as f32);
                let step = TAU / teeth as f32;
                let a0 = base - step * 0.24;
                let a1 = base - step * 0.14;
                let a2 = base + step * 0.14;
                let a3 = base + step * 0.24;
                outline.push(pos2(center.x + a0.cos() * r_root, center.y + a0.sin() * r_root));
                outline.push(pos2(center.x + a1.cos() * r_outer, center.y + a1.sin() * r_outer));
                outline.push(pos2(center.x + a2.cos() * r_outer, center.y + a2.sin() * r_outer));
                outline.push(pos2(center.x + a3.cos() * r_root, center.y + a3.sin() * r_root));
            }
            if filled {
                let mut mesh = Mesh::default();
                mesh.colored_vertex(center, fill_col);
                for &p in &outline {
                    mesh.colored_vertex(p, fill_col);
                }
                let n = outline.len() as u32;
                for i in 0..n {
                    mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % n));
                }
                painter.add(Shape::mesh(mesh));
                // Punch center hole with pill background color so gear ring stays crisp
                painter.circle_filled(center, r_hole, bg_cutout);
            }
            painter.add(Shape::closed_line(outline, Stroke::new(1.55_f32, color)));
            painter.circle_stroke(center, r_hole, Stroke::new(1.55_f32, color));
        }
    }
}

/// Comprehensive vector icon set for BiliDesk-Q (zero unsupported emoji -> zero '?').
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum M3Icon {
    Refresh,
    Sun,
    Moon,
    Mail,
    Filter,
    Play,
    Pause,
    Prev,
    Next,
    Back,
    Headphones,
    FillWindow,
    MiniWindow,
    Volume,
    VolumeMute,
    Fullscreen,
    FullscreenExit,
    Danmaku,
    Subtitle,
    Chapters,
    Speed,
    ThumbUp,
    ThumbDown,
    Triple,
    Coin,
    Star,
    WatchLater,
    Share,
    Download,
    Emote,
    Send,
    Equalizer,
    Home,
    History,
    Folder,
    Subscribe,
    Reply,
    ChatBubble,
    Trash,
    Link,
    Phone,
    Highlight,
    Copy,
    Close,
    MoreVert,
    ZoomIn,
    ZoomOut,
    ExternalLink,
    SingleWindow,
    MultiWindow,
    Image,
}

pub fn draw_m3_icon(painter: &Painter, c: Pos2, icon: M3Icon, color: Color32, size: f32) {
    let u = size / 16.0;
    let s = Stroke::new((1.65 * u).clamp(1.2, 2.2), color);
    match icon {
        M3Icon::Refresh => {
            // Official Google Material Symbols `refresh` (24x24 viewBox):
            // 7px radius clockwise arc from ~17° (bottom-right) around bottom/left/top to -45° (top-right),
            // paired with the crisp filled triangle (20,4)-(20,11)-(13,11).
            let scale = size / 24.0;
            let r = 7.0 * scale;
            let arc_stroke = Stroke::new((2.0 * scale).clamp(1.3, 2.3), color);
            let start_a = 0.289_f32;
            let end_a = TAU - PI * 0.25;
            let pts: Vec<Pos2> = (0..=28)
                .map(|i| {
                    let a = start_a + (i as f32 / 28.0) * (end_a - start_a);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            painter.add(Shape::line(pts, arc_stroke));
            let tri = vec![
                pos2(c.x + 8.0 * scale, c.y - 8.0 * scale),
                pos2(c.x + 8.0 * scale, c.y - 1.0 * scale),
                pos2(c.x + 1.0 * scale, c.y - 1.0 * scale),
            ];
            painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        }
        M3Icon::Sun => {
            painter.circle_stroke(c, 3.4 * u, s);
            for i in 0..8 {
                let a = i as f32 * (TAU / 8.0);
                painter.line_segment(
                    [
                        pos2(c.x + a.cos() * 5.2 * u, c.y + a.sin() * 5.2 * u),
                        pos2(c.x + a.cos() * 7.2 * u, c.y + a.sin() * 7.2 * u),
                    ],
                    s,
                );
            }
        }
        M3Icon::Moon => {
            // Crescent arc
            let pts: Vec<Pos2> = (0..=16)
                .map(|i| {
                    let a = 0.55 + (i as f32 / 16.0) * (TAU * 0.64);
                    pos2(c.x + a.cos() * 6.0 * u, c.y + a.sin() * 6.0 * u)
                })
                .collect();
            let inner: Vec<Pos2> = (0..=12)
                .rev()
                .map(|i| {
                    let a = 1.05 + (i as f32 / 12.0) * (TAU * 0.48);
                    pos2(c.x + 2.6 * u + a.cos() * 4.8 * u, c.y - 1.4 * u + a.sin() * 4.8 * u)
                })
                .collect();
            let mut all = pts;
            all.extend(inner);
            painter.add(Shape::closed_line(all, s));
        }
        M3Icon::Mail => {
            let r = Rect::from_center_size(c, vec2(13.2 * u, 9.4 * u));
            painter.rect_stroke(r, CornerRadius::same((2.0 * u) as u8), s, StrokeKind::Middle);
            painter.add(Shape::line(
                vec![
                    pos2(r.left() + 1.0 * u, r.top() + 1.2 * u),
                    pos2(c.x, c.y + 0.8 * u),
                    pos2(r.right() - 1.0 * u, r.top() + 1.2 * u),
                ],
                s,
            ));
        }
        M3Icon::Filter => {
            let pts = vec![
                pos2(c.x - 6.4 * u, c.y - 5.2 * u),
                pos2(c.x + 6.4 * u, c.y - 5.2 * u),
                pos2(c.x + 1.6 * u, c.y + 0.4 * u),
                pos2(c.x + 1.6 * u, c.y + 6.0 * u),
                pos2(c.x - 1.6 * u, c.y + 4.4 * u),
                pos2(c.x - 1.6 * u, c.y + 0.4 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - 3.8 * u, c.y - 5.6 * u),
                    pos2(c.x + 5.6 * u, c.y),
                    pos2(c.x - 3.8 * u, c.y + 5.6 * u),
                ],
                color,
                Stroke::NONE,
            ));
        }
        M3Icon::Pause => {
            let w = 2.6 * u;
            let h = 10.6 * u;
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x - 2.8 * u, c.y), vec2(w, h)),
                CornerRadius::same(1),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x + 2.8 * u, c.y), vec2(w, h)),
                CornerRadius::same(1),
                color,
            );
        }
        M3Icon::Prev | M3Icon::Back => {
            painter.line_segment([pos2(c.x - 4.8 * u, c.y), pos2(c.x + 5.2 * u, c.y)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 0.5 * u, c.y - 4.4 * u),
                    pos2(c.x - 4.8 * u, c.y),
                    pos2(c.x - 0.5 * u, c.y + 4.4 * u),
                ],
                s,
            ));
        }
        M3Icon::Next => {
            painter.line_segment([pos2(c.x - 5.2 * u, c.y), pos2(c.x + 4.8 * u, c.y)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x + 0.5 * u, c.y - 4.4 * u),
                    pos2(c.x + 4.8 * u, c.y),
                    pos2(c.x + 0.5 * u, c.y + 4.4 * u),
                ],
                s,
            ));
        }
        M3Icon::Headphones => {
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = PI + (i as f32 / 14.0) * PI;
                    pos2(c.x + a.cos() * 5.6 * u, c.y + 0.8 * u + a.sin() * 5.6 * u)
                })
                .collect();
            painter.add(Shape::line(pts, s));
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x - 5.2 * u, c.y + 3.2 * u), vec2(2.8 * u, 5.2 * u)),
                CornerRadius::same(2),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pos2(c.x + 5.2 * u, c.y + 3.2 * u), vec2(2.8 * u, 5.2 * u)),
                CornerRadius::same(2),
                color,
            );
        }
        M3Icon::FillWindow => {
            let r = Rect::from_center_size(c, vec2(13.0 * u, 9.6 * u));
            painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
            painter.line_segment([pos2(c.x - 3.6 * u, c.y), pos2(c.x + 3.6 * u, c.y)], s);
            painter.line_segment([pos2(c.x + 1.6 * u, c.y - 2.0 * u), pos2(c.x + 3.6 * u, c.y)], s);
            painter.line_segment([pos2(c.x + 1.6 * u, c.y + 2.0 * u), pos2(c.x + 3.6 * u, c.y)], s);
        }
        M3Icon::MiniWindow => {
            let outer = Rect::from_center_size(c, vec2(13.2 * u, 9.8 * u));
            painter.rect_stroke(outer, CornerRadius::same(2), s, StrokeKind::Middle);
            let inner = Rect::from_min_max(
                pos2(c.x + 0.4 * u, c.y + 0.2 * u),
                pos2(outer.right() - 1.6 * u, outer.bottom() - 1.6 * u),
            );
            painter.rect_filled(inner, CornerRadius::same(1), color);
        }
        M3Icon::Volume => {
            let speaker = vec![
                pos2(c.x - 6.0 * u, c.y - 2.2 * u),
                pos2(c.x - 3.0 * u, c.y - 2.2 * u),
                pos2(c.x + 0.6 * u, c.y - 5.2 * u),
                pos2(c.x + 0.6 * u, c.y + 5.2 * u),
                pos2(c.x - 3.0 * u, c.y + 2.2 * u),
                pos2(c.x - 6.0 * u, c.y + 2.2 * u),
            ];
            painter.add(Shape::closed_line(speaker, s));
            // Sound wave arcs
            for rad in [3.2 * u, 5.6 * u] {
                let arc: Vec<Pos2> = (-4..=4)
                    .map(|k| {
                        let a = (k as f32 / 4.0) * 0.72;
                        pos2(c.x + 1.0 * u + a.cos() * rad, c.y + a.sin() * rad)
                    })
                    .collect();
                painter.add(Shape::line(arc, s));
            }
        }
        M3Icon::VolumeMute => {
            let speaker = vec![
                pos2(c.x - 6.0 * u, c.y - 2.2 * u),
                pos2(c.x - 3.0 * u, c.y - 2.2 * u),
                pos2(c.x + 0.4 * u, c.y - 5.2 * u),
                pos2(c.x + 0.4 * u, c.y + 5.2 * u),
                pos2(c.x - 3.0 * u, c.y + 2.2 * u),
                pos2(c.x - 6.0 * u, c.y + 2.2 * u),
            ];
            painter.add(Shape::closed_line(speaker, s));
            painter.line_segment([pos2(c.x + 2.4 * u, c.y - 2.6 * u), pos2(c.x + 6.2 * u, c.y + 2.6 * u)], s);
            painter.line_segment([pos2(c.x + 6.2 * u, c.y - 2.6 * u), pos2(c.x + 2.4 * u, c.y + 2.6 * u)], s);
        }
        M3Icon::Fullscreen => {
            let d = 5.4 * u;
            let l = 3.2 * u;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = pos2(c.x + sx * d, c.y + sy * d);
                painter.line_segment([corner, pos2(corner.x - sx * l, corner.y)], s);
                painter.line_segment([corner, pos2(corner.x, corner.y - sy * l)], s);
            }
        }
        M3Icon::FullscreenExit => {
            let d = 2.4 * u;
            let l = 3.4 * u;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = pos2(c.x + sx * d, c.y + sy * d);
                painter.line_segment([corner, pos2(corner.x + sx * l, corner.y)], s);
                painter.line_segment([corner, pos2(corner.x, corner.y + sy * l)], s);
            }
        }
        M3Icon::Danmaku => {
            let r = Rect::from_center_size(c, vec2(13.2 * u, 9.6 * u));
            painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
            painter.line_segment([pos2(c.x - 4.0 * u, c.y - 1.6 * u), pos2(c.x + 1.5 * u, c.y - 1.6 * u)], s);
            painter.line_segment([pos2(c.x - 1.5 * u, c.y + 1.8 * u), pos2(c.x + 4.2 * u, c.y + 1.8 * u)], s);
        }
        M3Icon::Subtitle => {
            // Crisp unmistakable "CC" closed-captions badge (clearly distinct from Danmaku!)
            let r = Rect::from_center_size(c, vec2(14.4 * u, 10.6 * u));
            painter.rect_stroke(r, CornerRadius::same((2.2 * u).round() as u8), s, StrokeKind::Middle);
            let cs = Stroke::new((1.5 * u).max(1.15), color);
            for cx_off in [-2.6 * u, 2.7 * u] {
                let cc = pos2(c.x + cx_off, c.y);
                let rx = 2.0 * u;
                let ry = 2.7 * u;
                let pts: Vec<Pos2> = (0..=10)
                    .map(|k| {
                        // C-shaped arc from 48° around left to 312°
                        let a = 0.84 + (k as f32 / 10.0) * (TAU - 1.68);
                        pos2(cc.x + a.cos() * rx, cc.y + a.sin() * ry)
                    })
                    .collect();
                painter.add(Shape::line(pts, cs));
            }
        }
        M3Icon::Chapters => {
            for dy in [-3.6 * u, 0.0, 3.6 * u] {
                painter.circle_filled(pos2(c.x - 4.8 * u, c.y + dy), 1.2 * u, color);
                painter.line_segment([pos2(c.x - 1.8 * u, c.y + dy), pos2(c.x + 5.6 * u, c.y + dy)], s);
            }
        }
        M3Icon::Speed => {
            let pts: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = PI + (i as f32 / 14.0) * PI;
                    pos2(c.x + a.cos() * 6.0 * u, c.y + 2.2 * u + a.sin() * 6.0 * u)
                })
                .collect();
            painter.add(Shape::line(pts, s));
            painter.line_segment([pos2(c.x, c.y + 2.2 * u), pos2(c.x + 3.4 * u, c.y - 2.4 * u)], s);
            painter.circle_filled(pos2(c.x, c.y + 2.2 * u), 1.4 * u, color);
        }
        M3Icon::ThumbUp => {
            let pts = vec![
                pos2(c.x - 5.2 * u, c.y - 0.5 * u),
                pos2(c.x - 2.2 * u, c.y - 0.5 * u),
                pos2(c.x - 0.2 * u, c.y - 5.8 * u),
                pos2(c.x + 1.8 * u, c.y - 5.4 * u),
                pos2(c.x + 1.4 * u, c.y - 1.0 * u),
                pos2(c.x + 5.6 * u, c.y - 1.0 * u),
                pos2(c.x + 4.4 * u, c.y + 5.4 * u),
                pos2(c.x - 5.2 * u, c.y + 5.4 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::ThumbDown => {
            let pts = vec![
                pos2(c.x - 5.2 * u, c.y + 0.5 * u),
                pos2(c.x - 2.2 * u, c.y + 0.5 * u),
                pos2(c.x - 0.2 * u, c.y + 5.8 * u),
                pos2(c.x + 1.8 * u, c.y + 5.4 * u),
                pos2(c.x + 1.4 * u, c.y + 1.0 * u),
                pos2(c.x + 5.6 * u, c.y + 1.0 * u),
                pos2(c.x + 4.4 * u, c.y - 5.4 * u),
                pos2(c.x - 5.2 * u, c.y - 5.4 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Triple => {
            // Crisp bolt / triple energy icon
            let pts = vec![
                pos2(c.x + 0.8 * u, c.y - 6.6 * u),
                pos2(c.x - 4.4 * u, c.y + 0.6 * u),
                pos2(c.x - 0.4 * u, c.y + 0.6 * u),
                pos2(c.x - 1.2 * u, c.y + 6.6 * u),
                pos2(c.x + 4.4 * u, c.y - 0.8 * u),
                pos2(c.x + 0.4 * u, c.y - 0.8 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Coin => {
            painter.circle_stroke(c, 5.8 * u, s);
            painter.line_segment([pos2(c.x, c.y - 3.0 * u), pos2(c.x, c.y + 3.0 * u)], s);
            painter.line_segment([pos2(c.x - 2.2 * u, c.y - 1.2 * u), pos2(c.x + 2.2 * u, c.y - 1.2 * u)], s);
        }
        M3Icon::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let a = -PI * 0.5 + i as f32 * (TAU / 10.0);
                let r = if i % 2 == 0 { 6.2 * u } else { 2.8 * u };
                pts.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
            }
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::WatchLater => {
            painter.circle_stroke(c, 5.8 * u, s);
            painter.line_segment([c, pos2(c.x, c.y - 3.4 * u)], s);
            painter.line_segment([c, pos2(c.x + 2.8 * u, c.y + 1.2 * u)], s);
        }
        M3Icon::Share => {
            let p1 = pos2(c.x + 3.8 * u, c.y - 4.2 * u);
            let p2 = pos2(c.x - 4.2 * u, c.y);
            let p3 = pos2(c.x + 3.8 * u, c.y + 4.2 * u);
            painter.line_segment([p2, p1], s);
            painter.line_segment([p2, p3], s);
            for p in [p1, p2, p3] {
                painter.circle_filled(p, 1.8 * u, color);
            }
        }
        M3Icon::Download => {
            painter.line_segment([pos2(c.x, c.y - 5.4 * u), pos2(c.x, c.y + 2.6 * u)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 3.4 * u, c.y - 0.6 * u),
                    pos2(c.x, c.y + 2.8 * u),
                    pos2(c.x + 3.4 * u, c.y - 0.6 * u),
                ],
                s,
            ));
            painter.line_segment([pos2(c.x - 5.0 * u, c.y + 5.4 * u), pos2(c.x + 5.0 * u, c.y + 5.4 * u)], s);
        }
        M3Icon::Emote => {
            painter.circle_stroke(c, 5.8 * u, s);
            painter.circle_filled(pos2(c.x - 2.0 * u, c.y - 1.4 * u), 1.0 * u, color);
            painter.circle_filled(pos2(c.x + 2.0 * u, c.y - 1.4 * u), 1.0 * u, color);
            let smile: Vec<Pos2> = (-4..=4)
                .map(|k| {
                    let a = PI * 0.5 + (k as f32 / 4.0) * 0.85;
                    pos2(c.x + a.cos() * 3.0 * u, c.y + 0.6 * u + a.sin() * 2.6 * u)
                })
                .collect();
            painter.add(Shape::line(smile, s));
        }
        M3Icon::Send => {
            let pts = vec![
                pos2(c.x - 5.8 * u, c.y - 4.6 * u),
                pos2(c.x + 6.0 * u, c.y),
                pos2(c.x - 5.8 * u, c.y + 4.6 * u),
                pos2(c.x - 3.0 * u, c.y),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Equalizer => {
            let w = 2.0 * u;
            let bars = [(-3.6 * u, 7.2 * u), (0.0, 11.0 * u), (3.6 * u, 5.6 * u)];
            for (dx, h) in bars {
                let r = Rect::from_min_max(
                    pos2(c.x + dx - w * 0.5, c.y + 5.5 * u - h),
                    pos2(c.x + dx + w * 0.5, c.y + 5.5 * u),
                );
                painter.rect_filled(r, CornerRadius::same(1), color);
            }
        }
        M3Icon::Home => {
            let pts = vec![
                pos2(c.x, c.y - 6.4 * u),
                pos2(c.x + 6.4 * u, c.y - 0.8 * u),
                pos2(c.x + 4.8 * u, c.y - 0.8 * u),
                pos2(c.x + 4.8 * u, c.y + 5.8 * u),
                pos2(c.x - 4.8 * u, c.y + 5.8 * u),
                pos2(c.x - 4.8 * u, c.y - 0.8 * u),
                pos2(c.x - 6.4 * u, c.y - 0.8 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::History => {
            // Clock with counter-clockwise arrow arc
            let r = 5.4 * u;
            let pts: Vec<Pos2> = (0..=18)
                .map(|i| {
                    let a = -PI * 0.65 + (i as f32 / 18.0) * (TAU * 0.82);
                    pos2(c.x + a.cos() * r, c.y + a.sin() * r)
                })
                .collect();
            painter.add(Shape::line(pts, s));
            painter.line_segment([c, pos2(c.x, c.y - 3.0 * u)], s);
            painter.line_segment([c, pos2(c.x + 2.6 * u, c.y + 1.4 * u)], s);
            // Small arrow tip near top-left
            let tip = pos2(c.x + (-PI * 0.65).cos() * r, c.y + (-PI * 0.65).sin() * r);
            painter.line_segment([tip, pos2(tip.x - 2.6 * u, tip.y - 0.8 * u)], s);
            painter.line_segment([tip, pos2(tip.x + 0.6 * u, tip.y - 2.8 * u)], s);
        }
        M3Icon::Folder => {
            let pts = vec![
                pos2(c.x - 6.2 * u, c.y - 4.8 * u),
                pos2(c.x - 1.4 * u, c.y - 4.8 * u),
                pos2(c.x + 0.2 * u, c.y - 3.0 * u),
                pos2(c.x + 6.2 * u, c.y - 3.0 * u),
                pos2(c.x + 6.2 * u, c.y + 5.0 * u),
                pos2(c.x - 6.2 * u, c.y + 5.0 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Subscribe => {
            // Bookmark / subscription ribbon
            let pts = vec![
                pos2(c.x - 4.6 * u, c.y - 5.8 * u),
                pos2(c.x + 4.6 * u, c.y - 5.8 * u),
                pos2(c.x + 4.6 * u, c.y + 6.0 * u),
                pos2(c.x, c.y + 2.8 * u),
                pos2(c.x - 4.6 * u, c.y + 6.0 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Reply => {
            // Curved reply arrow pointing left
            let head = pos2(c.x - 5.6 * u, c.y - 1.2 * u);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 2.0 * u, c.y - 4.8 * u),
                    head,
                    pos2(c.x - 2.0 * u, c.y + 2.4 * u),
                ],
                s,
            ));
            painter.add(Shape::line(
                vec![
                    head,
                    pos2(c.x + 1.8 * u, c.y - 1.2 * u),
                    pos2(c.x + 5.2 * u, c.y + 1.0 * u),
                    pos2(c.x + 5.6 * u, c.y + 4.8 * u),
                ],
                s,
            ));
        }
        M3Icon::ChatBubble => {
            // Rounded speech bubble with bottom-left tail
            let pts = vec![
                pos2(c.x - 5.6 * u, c.y - 4.6 * u),
                pos2(c.x + 5.6 * u, c.y - 4.6 * u),
                pos2(c.x + 6.4 * u, c.y - 3.6 * u),
                pos2(c.x + 6.4 * u, c.y + 2.4 * u),
                pos2(c.x + 5.6 * u, c.y + 3.4 * u),
                pos2(c.x - 1.2 * u, c.y + 3.4 * u),
                pos2(c.x - 4.6 * u, c.y + 6.0 * u),
                pos2(c.x - 4.2 * u, c.y + 3.4 * u),
                pos2(c.x - 5.6 * u, c.y + 3.4 * u),
                pos2(c.x - 6.4 * u, c.y + 2.4 * u),
                pos2(c.x - 6.4 * u, c.y - 3.6 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
            painter.circle_filled(pos2(c.x - 2.6 * u, c.y - 0.6 * u), 0.9 * u, color);
            painter.circle_filled(pos2(c.x, c.y - 0.6 * u), 0.9 * u, color);
            painter.circle_filled(pos2(c.x + 2.6 * u, c.y - 0.6 * u), 0.9 * u, color);
        }
        M3Icon::Trash => {
            // Lid + handle
            painter.line_segment([pos2(c.x - 5.6 * u, c.y - 3.8 * u), pos2(c.x + 5.6 * u, c.y - 3.8 * u)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 2.2 * u, c.y - 3.8 * u),
                    pos2(c.x - 1.6 * u, c.y - 5.8 * u),
                    pos2(c.x + 1.6 * u, c.y - 5.8 * u),
                    pos2(c.x + 2.2 * u, c.y - 3.8 * u),
                ],
                s,
            ));
            // Bin body
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 4.4 * u, c.y - 3.6 * u),
                    pos2(c.x - 3.6 * u, c.y + 5.8 * u),
                    pos2(c.x + 3.6 * u, c.y + 5.8 * u),
                    pos2(c.x + 4.4 * u, c.y - 3.6 * u),
                ],
                s,
            ));
            // Vertical slats
            painter.line_segment([pos2(c.x - 1.4 * u, c.y - 1.2 * u), pos2(c.x - 1.2 * u, c.y + 3.6 * u)], s);
            painter.line_segment([pos2(c.x + 1.4 * u, c.y - 1.2 * u), pos2(c.x + 1.2 * u, c.y + 3.6 * u)], s);
        }
        M3Icon::Link => {
            let r1 = Rect::from_center_size(pos2(c.x - 2.6 * u, c.y), vec2(6.6 * u, 4.4 * u));
            let r2 = Rect::from_center_size(pos2(c.x + 2.6 * u, c.y), vec2(6.6 * u, 4.4 * u));
            painter.rect_stroke(r1, CornerRadius::same((2.2 * u) as u8), s, StrokeKind::Middle);
            painter.rect_stroke(r2, CornerRadius::same((2.2 * u) as u8), s, StrokeKind::Middle);
            painter.line_segment([pos2(c.x - 2.2 * u, c.y), pos2(c.x + 2.2 * u, c.y)], s);
        }
        M3Icon::Phone => {
            let r = Rect::from_center_size(c, vec2(8.0 * u, 12.0 * u));
            painter.rect_stroke(r, CornerRadius::same((2.0 * u) as u8), s, StrokeKind::Middle);
            painter.circle_filled(pos2(c.x, c.y + 3.8 * u), 0.9 * u, color);
        }
        M3Icon::Highlight => {
            // Sparkle star for key highlight
            let pts = vec![
                pos2(c.x, c.y - 6.0 * u),
                pos2(c.x + 1.8 * u, c.y - 1.8 * u),
                pos2(c.x + 6.0 * u, c.y),
                pos2(c.x + 1.8 * u, c.y + 1.8 * u),
                pos2(c.x, c.y + 6.0 * u),
                pos2(c.x - 1.8 * u, c.y + 1.8 * u),
                pos2(c.x - 6.0 * u, c.y),
                pos2(c.x - 1.8 * u, c.y - 1.8 * u),
            ];
            painter.add(Shape::closed_line(pts, s));
        }
        M3Icon::Copy => {
            let back = Rect::from_center_size(pos2(c.x - 1.6 * u, c.y - 1.6 * u), vec2(7.6 * u, 9.0 * u));
            let front = Rect::from_center_size(pos2(c.x + 1.8 * u, c.y + 1.6 * u), vec2(7.6 * u, 9.0 * u));
            painter.rect_stroke(back, CornerRadius::same((1.5 * u) as u8), s, StrokeKind::Middle);
            painter.rect_stroke(front, CornerRadius::same((1.5 * u) as u8), s, StrokeKind::Middle);
        }
        M3Icon::Close => {
            painter.line_segment([pos2(c.x - 4.2 * u, c.y - 4.2 * u), pos2(c.x + 4.2 * u, c.y + 4.2 * u)], s);
            painter.line_segment([pos2(c.x + 4.2 * u, c.y - 4.2 * u), pos2(c.x - 4.2 * u, c.y + 4.2 * u)], s);
        }
        M3Icon::MoreVert => {
            let r = (1.35 * u).max(1.2);
            painter.circle_filled(pos2(c.x, c.y - 4.4 * u), r, color);
            painter.circle_filled(pos2(c.x, c.y), r, color);
            painter.circle_filled(pos2(c.x, c.y + 4.4 * u), r, color);
        }
        M3Icon::ZoomIn => {
            let center = pos2(c.x - 1.2 * u, c.y - 1.2 * u);
            painter.circle_stroke(center, 4.4 * u, s);
            painter.line_segment([pos2(center.x - 2.0 * u, center.y), pos2(center.x + 2.0 * u, center.y)], s);
            painter.line_segment([pos2(center.x, center.y - 2.0 * u), pos2(center.x, center.y + 2.0 * u)], s);
            painter.line_segment([pos2(c.x + 2.0 * u, c.y + 2.0 * u), pos2(c.x + 5.6 * u, c.y + 5.6 * u)], s);
        }
        M3Icon::ZoomOut => {
            let center = pos2(c.x - 1.2 * u, c.y - 1.2 * u);
            painter.circle_stroke(center, 4.4 * u, s);
            painter.line_segment([pos2(center.x - 2.0 * u, center.y), pos2(center.x + 2.0 * u, center.y)], s);
            painter.line_segment([pos2(c.x + 2.0 * u, c.y + 2.0 * u), pos2(c.x + 5.6 * u, c.y + 5.6 * u)], s);
        }
        M3Icon::ExternalLink => {
            let bx = Rect::from_min_max(pos2(c.x - 5.4 * u, c.y - 2.2 * u), pos2(c.x + 2.4 * u, c.y + 5.4 * u));
            painter.add(Shape::line(
                vec![
                    pos2(bx.right(), c.y + 0.6 * u),
                    pos2(bx.right(), bx.bottom()),
                    pos2(bx.left(), bx.bottom()),
                    pos2(bx.left(), bx.top()),
                    pos2(c.x - 0.6 * u, bx.top()),
                ],
                s,
            ));
            painter.line_segment([pos2(c.x - 0.8 * u, c.y + 0.8 * u), pos2(c.x + 5.4 * u, c.y - 5.4 * u)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x + 1.4 * u, c.y - 5.4 * u),
                    pos2(c.x + 5.4 * u, c.y - 5.4 * u),
                    pos2(c.x + 5.4 * u, c.y - 1.4 * u),
                ],
                s,
            ));
        }
        M3Icon::SingleWindow => {
            let outer = Rect::from_center_size(c, vec2(12.4 * u, 9.6 * u));
            painter.rect_stroke(outer, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.line_segment(
                [pos2(outer.left() + 0.8 * u, outer.top() + 2.8 * u), pos2(outer.right() - 0.8 * u, outer.top() + 2.8 * u)],
                Stroke::new((1.25 * u).clamp(1.0, 1.8), color),
            );
            let inner = Rect::from_min_max(
                pos2(outer.left() + 2.2 * u, outer.top() + 4.3 * u),
                pos2(outer.right() - 2.2 * u, outer.bottom() - 2.0 * u),
            );
            painter.rect_filled(
                inner,
                CornerRadius::same(1),
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 145),
            );
        }
        M3Icon::MultiWindow => {
            let back = Rect::from_min_size(pos2(c.x - 2.2 * u, c.y - 5.2 * u), vec2(8.6 * u, 6.8 * u));
            let front = Rect::from_min_size(pos2(c.x - 6.2 * u, c.y - 1.6 * u), vec2(8.6 * u, 6.8 * u));
            painter.add(Shape::line(
                vec![
                    pos2(back.left(), front.top()),
                    back.left_top(),
                    back.right_top(),
                    back.right_bottom(),
                    pos2(front.right(), back.bottom()),
                ],
                s,
            ));
            painter.rect_stroke(front, CornerRadius::same(2), s, StrokeKind::Inside);
        }
        M3Icon::Image => {
            let bx = Rect::from_center_size(c, vec2(12.4 * u, 10.4 * u));
            painter.rect_stroke(bx, CornerRadius::same(2), s, StrokeKind::Inside);
            painter.circle_filled(pos2(bx.left() + 3.6 * u, bx.top() + 3.4 * u), 1.15 * u, color);
            painter.add(Shape::line(
                vec![
                    pos2(bx.left() + 1.6 * u, bx.bottom() - 2.0 * u),
                    pos2(bx.left() + 4.8 * u, bx.center().y + 0.2 * u),
                    pos2(bx.center().x + 0.6 * u, bx.bottom() - 2.6 * u),
                    pos2(bx.right() - 3.6 * u, bx.center().y - 1.2 * u),
                    pos2(bx.right() - 1.4 * u, bx.bottom() - 2.0 * u),
                ],
                Stroke::new((1.35 * u).clamp(1.0, 1.8), color),
            ));
        }
    }
}

/// Compact borderless icon button with M3 hover state + click ripple.
pub fn m3_icon_button(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    icon: M3Icon,
    active: bool,
    size: f32,
    tip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if resp.clicked() {
        let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
        trigger_m3_ripple(ui.ctx(), resp.id, origin);
    }
    let ctx = ui.ctx();
    let hov = spring(
        ctx,
        resp.id.with("ihov"),
        if resp.is_pointer_button_down_on() {
            STATE_PRESS
        } else if resp.hovered() {
            STATE_HOVER
        } else {
            0.0
        },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let base_bg = if active {
        tokens.primary_container
    } else {
        Color32::TRANSPARENT
    };
    let fg = if active {
        tokens.primary
    } else {
        tokens.on_surface_variant
    };
    let bg = if hov > 0.002 {
        let under = if base_bg == Color32::TRANSPARENT {
            tokens.surface_container_high
        } else {
            base_bg
        };
        Md3Tokens::state_layer(under, tokens.on_surface, hov)
    } else {
        base_bg
    };
    let r_f = (size * 0.35).round();
    let r = CornerRadius::same(r_f as u8);
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, r, bg);
    }
    paint_m3_ripple_rounded(ctx, ui.painter(), resp.id, rect, r_f, tokens.primary);
    draw_m3_icon(ui.painter(), rect.center(), icon, fg, (size * 0.52).clamp(13.0, 20.0));
    resp.on_hover_text(tip)
}

/// Pill button with leading vector icon + optional label + M3 ripple.
pub fn m3_icon_text_button(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    icon: M3Icon,
    label: &str,
    active: bool,
    tip: &str,
) -> Response {
    let font = FontId::new(TYPE_LABEL_MEDIUM, font_medium());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let h = 32.0;
    let w = (galley.size().x + 36.0).max(58.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.clicked() {
        let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
        trigger_m3_ripple(ui.ctx(), resp.id, origin);
    }
    let ctx = ui.ctx();
    let hov = spring(
        ctx,
        resp.id.with("ithov"),
        if resp.is_pointer_button_down_on() {
            STATE_PRESS
        } else if resp.hovered() {
            STATE_HOVER
        } else {
            0.0
        },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let (base_bg, fg) = if active {
        (tokens.primary_container, tokens.primary)
    } else {
        (tokens.surface_container, tokens.on_surface)
    };
    let bg = if hov > 0.002 {
        Md3Tokens::state_layer(base_bg, fg, hov)
    } else {
        base_bg
    };
    let r_f = h * 0.5;
    let r = CornerRadius::same(r_f as u8);
    ui.painter().rect_filled(rect, r, bg);
    paint_m3_ripple_rounded(ctx, ui.painter(), resp.id, rect, r_f, fg);
    let mut jump_y = 0.0_f32;
    let mut icon_scale = 1.0_f32;
    if icon == M3Icon::ThumbUp {
        let now = ctx.input(|i| i.time);
        let prev = ctx.data(|d| d.get_temp::<bool>(resp.id.with("like-prev")));
        ctx.data_mut(|d| d.insert_temp(resp.id.with("like-prev"), active));
        if (active && prev == Some(false)) || (resp.clicked() && !active) {
            ctx.data_mut(|d| d.insert_temp(resp.id.with("like-pop-t"), now));
        }
        if let Some(t0) = ctx.data(|d| d.get_temp::<f64>(resp.id.with("like-pop-t"))) {
            let elapsed = (now - t0) as f32;
            if (0.0..0.36).contains(&elapsed) {
                let p = elapsed / 0.36;
                let wave = (p * std::f32::consts::PI).sin();
                jump_y = -4.2 * wave * (1.0 - 0.35 * p);
                icon_scale = 1.0 + 0.34 * wave * (1.0 - 0.30 * p);
                ctx.request_repaint();
            }
        }
    }

    draw_m3_icon(
        ui.painter(),
        pos2(rect.left() + 15.0, rect.center().y + 0.5 + jump_y),
        icon,
        fg,
        14.0 * icon_scale,
    );
    ui.painter().galley(
        pos2(rect.left() + 27.0, rect.center().y - galley.size().y * 0.5 - 0.3),
        galley,
        fg,
    );
    resp.on_hover_text(tip)
}

pub fn draw_search_icon(painter: &Painter, center: Pos2, color: Color32) {
    let s = Stroke::new(1.8_f32, color);
    let c = pos2(center.x - 1.5, center.y - 1.5);
    painter.circle_stroke(c, 5.4, s);
    painter.line_segment([pos2(c.x + 3.9, c.y + 3.9), pos2(c.x + 7.6, c.y + 7.6)], s);
}

/// Icon-only nav rail item geometry (no text labels -> narrower rail).
const RAIL_ITEM: f32 = 48.0;
const RAIL_GAP: f32 = 8.0;
const RAIL_RADIUS: u8 = 16;

/// M3 Navigation Rail with a single bouncy vertical sliding pill indicator (4-layer paint order).
/// Items are icon-only; the third tuple element (label) is used as the hover Tooltip text.
pub fn m3_nav_rail<T: Copy + PartialEq>(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    items: &[(T, RailIcon, &str)],
    current: &mut T,
) -> bool {
    let ctx = ui.ctx().clone();
    let mut rects = Vec::with_capacity(items.len());
    let mut responses = Vec::with_capacity(items.len());
    let mut changed = false;

    for &(val, _, label) in items.iter() {
        // 图标-only 导航项：48x48 圆角胶囊，文字标签改为悬停 Tooltip
        let (rect, resp) = ui.allocate_exact_size(vec2(RAIL_ITEM, RAIL_ITEM), Sense::click());
        let resp = resp.on_hover_text(label);
        if resp.clicked() {
            if *current != val {
                *current = val;
            }
            changed = true;
        }
        rects.push(rect);
        responses.push(resp);
        ui.add_space(RAIL_GAP);
    }

    if rects.is_empty() {
        return false;
    }

    let selected_idx = items.iter().position(|(v, _, _)| *v == *current).unwrap_or(0);
    let target_y = rects[selected_idx].center().y;
    let (pill_y, vel_y) = spring_with_velocity(
        &ctx,
        Id::new("bili-rail-pill-y"),
        target_y,
        SpringSpec::EXPRESSIVE_BOUNCE_DOT,
    );

    let painter = ui.painter();

    // Layer 2: translucent hover for unselected items ONLY
    for (i, (&(val, _, _), (rect, resp))) in
        items.iter().zip(rects.iter().zip(responses.iter())).enumerate()
    {
        let selected = val == *current;
        let hov = spring(
            &ctx,
            Id::new("bili-rail-hov").with(i),
            if resp.hovered() && !selected { STATE_HOVER } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        if hov > 0.002 {
            let col = Color32::from_rgba_unmultiplied(
                tokens.on_surface.r(),
                tokens.on_surface.g(),
                tokens.on_surface.b(),
                (hov * 255.0).round() as u8,
            );
            painter.rect_filled(*rect, CornerRadius::same(RAIL_RADIUS), col);
        }
    }

    // Layer 3: shared bouncy sliding active pill (subtle elastic stretch)
    let stretch = (vel_y.abs() * 0.012).clamp(0.0, 8.0);
    let pill_rect = Rect::from_center_size(
        pos2(rects[selected_idx].center().x, pill_y),
        vec2(
            (RAIL_ITEM - stretch * 0.25).max(RAIL_ITEM - 8.0),
            RAIL_ITEM + stretch,
        ),
    );
    painter.rect_filled(pill_rect, CornerRadius::same(RAIL_RADIUS), tokens.primary_container);

    // Layer 4: crisp icons (no text labels — names are shown via hover Tooltip)
    // + rounded ripple (symmetrical top/bottom breathing margin!)
    for (i, (&(val, icon, _), rect)) in items.iter().zip(rects.iter()).enumerate() {
        let selected = val == *current;
        let sel_fx = spring(
            &ctx,
            Id::new("bili-rail-fx").with(i),
            if selected { 1.0 } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        let fg = lerp_color(tokens.on_surface_variant, tokens.primary, sel_fx);
        let cutout = lerp_color(tokens.surface_container_low, tokens.primary_container, sel_fx);
        draw_rail_icon(painter, rect.center(), icon, fg, cutout, selected);
    }

    changed
}

/// M3 Expressive Sliding Segmented Control — replaces ALL segmented bars with a bouncy sliding pill.
pub fn m3_sliding_tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    items: &[(T, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    if items.is_empty() {
        return false;
    }

    let ctx = ui.ctx().clone();
    let font = FontId::new(tokens.fs(TYPE_LABEL_LARGE), font_medium());
    let item_h = (34.0 * tokens.font_scale.max(1.0)).round();
    let pad = 3.0;
    let gap = 2.0;

    let widths: Vec<f32> = items
        .iter()
        .map(|&(_, label)| {
            let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
            (galley.size().x + 28.0).max(58.0)
        })
        .collect();
    let total_w: f32 =
        widths.iter().sum::<f32>() + gap * (items.len().saturating_sub(1) as f32) + pad * 2.0;
    let total_h = item_h + pad * 2.0;

    let (track_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());

    let mut rects = Vec::with_capacity(items.len());
    let mut responses = Vec::with_capacity(items.len());
    let mut cursor_x = track_rect.left() + pad;
    for (i, (&(val, _), &w)) in items.iter().zip(widths.iter()).enumerate() {
        let r = Rect::from_min_size(pos2(cursor_x, track_rect.top() + pad), vec2(w, item_h));
        let resp = ui.interact(r, id.with(("seg", i)), Sense::click());
        if resp.clicked() {
            if *current != val {
                *current = val;
                changed = true;
            }
        }
        rects.push(r);
        responses.push(resp);
        cursor_x += w + gap;
    }

    let selected_idx = items.iter().position(|(v, _)| *v == *current).unwrap_or(0);
    let active_rect = rects[selected_idx];

    let target_rel_x = active_rect.center().x - track_rect.left();
    let target_w = active_rect.width();
    let (pill_rel_x, vel_x) = spring_with_velocity(
        &ctx,
        id.with("pill_x"),
        target_rel_x,
        SpringSpec::EXPRESSIVE_SLIDE_PILL,
    );
    let pill_w = spring(&ctx, id.with("pill_w"), target_w, SpringSpec::EXPRESSIVE_SLIDE_PILL);

    let painter = ui.painter();

    // Layer 1: borderless tonal pill track
    painter.rect_filled(
        track_rect,
        CornerRadius::same((total_h * 0.5).round() as u8),
        tokens.surface_container,
    );

    // Layer 2: unselected hover state layer
    for (i, (&(val, _), (rect, resp))) in
        items.iter().zip(rects.iter().zip(responses.iter())).enumerate()
    {
        let selected = val == *current;
        let hov = spring(
            &ctx,
            id.with(("hov", i)),
            if resp.is_pointer_button_down_on() && !selected {
                STATE_PRESS
            } else if resp.hovered() && !selected {
                STATE_HOVER
            } else {
                0.0
            },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        if hov > 0.002 {
            let col = Color32::from_rgba_unmultiplied(
                tokens.on_surface.r(),
                tokens.on_surface.g(),
                tokens.on_surface.b(),
                (hov * 255.0).round() as u8,
            );
            painter.rect_filled(*rect, CornerRadius::same((item_h * 0.5).round() as u8), col);
        }
    }

    // Layer 3: shared sliding active pill with subtle elastic squash-and-stretch
    let stretch = (vel_x.abs() * 0.011).clamp(0.0, 9.0);
    let draw_w = (pill_w + stretch).max(24.0);
    let draw_h = (item_h - stretch * 0.18).clamp(item_h - 3.0, item_h);
    let pill_rect = Rect::from_center_size(
        pos2(track_rect.left() + pill_rel_x, track_rect.center().y),
        vec2(draw_w, draw_h),
    );
    painter.rect_filled(
        pill_rect,
        CornerRadius::same((draw_h * 0.5).round() as u8),
        tokens.primary_container,
    );

    // Layer 4: labels (no ripple on sliding pill tabs)
    for (i, (&(val, label), rect)) in items.iter().zip(rects.iter()).enumerate() {
        let selected = val == *current;
        let sel_fx = spring(
            &ctx,
            id.with(("fx", i)),
            if selected { 1.0 } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        let fg = lerp_color(tokens.on_surface_variant, tokens.on_primary_container, sel_fx);
        painter.text(rect.center(), Align2::CENTER_CENTER, label, font.clone(), fg);
    }

    changed
}

/// M3 Expressive Horizontal Sliding Icon Tabs (matching left rail rhythm, zero ripple).
pub fn m3_sliding_icon_tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    items: &[(T, M3Icon, &str)],
    current: &mut T,
) -> bool {
    let mut changed = false;
    if items.is_empty() {
        return false;
    }

    let ctx = ui.ctx().clone();
    let font = FontId::new(TYPE_LABEL_LARGE, font_medium());
    let item_h = 38.0;
    let pad = 4.0;
    let gap = 4.0;

    let widths: Vec<f32> = items
        .iter()
        .map(|&(_, _, label)| {
            let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
            (galley.size().x + 48.0).max(96.0)
        })
        .collect();
    let total_w: f32 =
        widths.iter().sum::<f32>() + gap * (items.len().saturating_sub(1) as f32) + pad * 2.0;
    let total_h = item_h + pad * 2.0;

    let (track_rect, _) = ui.allocate_exact_size(vec2(total_w, total_h), Sense::hover());

    let mut rects = Vec::with_capacity(items.len());
    let mut responses = Vec::with_capacity(items.len());
    let mut cursor_x = track_rect.left() + pad;
    for (i, (&(val, _, _), &w)) in items.iter().zip(widths.iter()).enumerate() {
        let r = Rect::from_min_size(pos2(cursor_x, track_rect.top() + pad), vec2(w, item_h));
        let resp = ui.interact(r, id.with(("iseg", i)), Sense::click());
        if resp.clicked() {
            if *current != val {
                *current = val;
                changed = true;
            }
        }
        rects.push(r);
        responses.push(resp);
        cursor_x += w + gap;
    }

    let selected_idx = items.iter().position(|(v, _, _)| *v == *current).unwrap_or(0);
    let active_rect = rects[selected_idx];

    let target_rel_x = active_rect.center().x - track_rect.left();
    let target_w = active_rect.width();
    let (pill_rel_x, vel_x) = spring_with_velocity(
        &ctx,
        id.with("ipill_x"),
        target_rel_x,
        SpringSpec::EXPRESSIVE_SLIDE_PILL,
    );
    let pill_w = spring(&ctx, id.with("ipill_w"), target_w, SpringSpec::EXPRESSIVE_SLIDE_PILL);

    let painter = ui.painter();
    painter.rect_filled(
        track_rect,
        CornerRadius::same((total_h * 0.5).round() as u8),
        tokens.surface_container,
    );

    for (i, (&(val, _, _), (rect, resp))) in
        items.iter().zip(rects.iter().zip(responses.iter())).enumerate()
    {
        let selected = val == *current;
        let hov = spring(
            &ctx,
            id.with(("ihov", i)),
            if resp.is_pointer_button_down_on() && !selected {
                STATE_PRESS
            } else if resp.hovered() && !selected {
                STATE_HOVER
            } else {
                0.0
            },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        if hov > 0.002 {
            let col = Color32::from_rgba_unmultiplied(
                tokens.on_surface.r(),
                tokens.on_surface.g(),
                tokens.on_surface.b(),
                (hov * 255.0).round() as u8,
            );
            painter.rect_filled(*rect, CornerRadius::same((item_h * 0.5).round() as u8), col);
        }
    }

    let stretch = (vel_x.abs() * 0.011).clamp(0.0, 9.0);
    let draw_w = (pill_w + stretch).max(32.0);
    let draw_h = (item_h - stretch * 0.16).clamp(item_h - 3.0, item_h);
    let pill_rect = Rect::from_center_size(
        pos2(track_rect.left() + pill_rel_x, track_rect.center().y),
        vec2(draw_w, draw_h),
    );
    painter.rect_filled(
        pill_rect,
        CornerRadius::same((draw_h * 0.5).round() as u8),
        tokens.primary_container,
    );

    for (i, (&(val, icon, label), rect)) in items.iter().zip(rects.iter()).enumerate() {
        let selected = val == *current;
        let sel_fx = spring(
            &ctx,
            id.with(("ifx", i)),
            if selected { 1.0 } else { 0.0 },
            SpringSpec::EXPRESSIVE_FAST_EFFECTS,
        );
        let fg = lerp_color(tokens.on_surface_variant, tokens.primary, sel_fx);
        let galley = painter.layout_no_wrap(label.to_string(), font.clone(), fg);
        let icon_sz = 15.0;
        let spacing = 6.0;
        let content_w = icon_sz + spacing + galley.size().x;
        let start_x = rect.center().x - content_w * 0.5;
        draw_m3_icon(painter, pos2(start_x + icon_sz * 0.5, rect.center().y), icon, fg, icon_sz);
        painter.text(
            pos2(start_x + icon_sz + spacing, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            fg,
        );
    }

    changed
}

/// Collapsible border-expanding Search Pill:
/// - Collapsed: shows ONLY the magnifying glass icon button (`38x38`).
/// - Clicking expands smoothly outward from its right edge (`38 -> 340`).
/// - Magnifying glass icon sits at the FAR RIGHT of the expanded box.
/// - Press Enter or click magnifying glass to submit; Esc to collapse.
pub fn m3_expandable_search_bar(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    query: &mut String,
    expanded: &mut bool,
) -> Option<String> {
    m3_expandable_search_bar_anchored(
        ui,
        tokens,
        id,
        query,
        expanded,
        "搜索视频、直播、番剧、UP 主或 BV 号...",
        340.0,
        None,
    )
    .0
}

pub fn m3_expandable_search_bar_with_hint(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    query: &mut String,
    expanded: &mut bool,
    hint: &str,
    expanded_w: f32,
) -> Option<String> {
    m3_expandable_search_bar_anchored(ui, tokens, id, query, expanded, hint, expanded_w, None).0
}

pub fn m3_expandable_search_bar_anchored(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    query: &mut String,
    expanded: &mut bool,
    hint: &str,
    expanded_w: f32,
    keep_open_rect: Option<Rect>,
) -> (Option<String>, Rect) {
    let ctx = ui.ctx().clone();
    let exp_t = spring(
        &ctx,
        id.with("exp"),
        if *expanded { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_DEFAULT_SPATIAL,
    );

    let collapsed_w = 38.0_f32;
    let cur_w = (collapsed_w + (expanded_w - collapsed_w) * exp_t.clamp(0.0, 1.04)).clamp(collapsed_w, expanded_w + 10.0);
    let h = 38.0_f32;

    let (pill_rect, _) = ui.allocate_exact_size(vec2(cur_w, h), Sense::hover());
    let r = CornerRadius::same((h * 0.5) as u8);

    // Right-aligned magnifying glass button (always anchored at the far right of the pill!)
    let icon_rect = Rect::from_min_max(
        pos2(pill_rect.right() - h, pill_rect.top()),
        pill_rect.max,
    );
    let icon_resp = ui.interact(icon_rect, id.with("mag_btn"), Sense::click());

    let hov_a = spring(
        &ctx,
        id.with("hov"),
        if icon_resp.hovered() { STATE_HOVER } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let bg = if hov_a > 0.002 {
        Md3Tokens::state_layer(tokens.surface_container_high, tokens.on_surface, hov_a)
    } else {
        tokens.surface_container_high
    };

    // Borderless tonal pill fill (optional subtle focus border only when expanded)
    ui.painter().rect_filled(pill_rect, r, bg);
    if exp_t > 0.15 {
        let a = ((exp_t - 0.15) / 0.85).clamp(0.0, 1.0);
        let stroke_col = Color32::from_rgba_unmultiplied(
            tokens.primary.r(),
            tokens.primary.g(),
            tokens.primary.b(),
            (a * 165.0) as u8,
        );
        ui.painter().rect_stroke(pill_rect, r, Stroke::new(1.5_f32, stroke_col), StrokeKind::Inside);
    }

    let mut submitted = None;

    // TextEdit inside the left portion of the expanding pill (vertically centered!)
    if exp_t > 0.25 {
        let line_h = 22.0_f32;
        let cy = pill_rect.center().y;
        let text_rect = Rect::from_min_max(
            pos2(pill_rect.left() + 16.0, cy - line_h * 0.5),
            pos2((pill_rect.right() - h - 2.0).max(pill_rect.left() + 24.0), cy + line_h * 0.5),
        );
        let edit_id = id.with("input");
        let resp = ui
            .scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
                ui.set_clip_rect(text_rect);
                ui.centered_and_justified(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(query)
                            .id(edit_id)
                            .frame(false)
                            .vertical_align(egui::Align::Center)
                            .font(FontId::proportional(TYPE_BODY_MEDIUM))
                            .hint_text(hint),
                    )
                })
                .inner
            })
            .inner;

        // Auto-focus when just expanded
        if *expanded && exp_t > 0.4 && exp_t < 0.85 && !resp.has_focus() {
            resp.request_focus();
        }
        // NOTE: egui singleline TextEdit surrenders focus on Enter, so check BOTH `lost_focus()` and `has_focus()`!
        if (resp.lost_focus() || resp.has_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let trimmed = query.trim().to_string();
            if !trimmed.is_empty() {
                submitted = Some(trimmed);
            }
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *expanded = false;
        }
    }

    // Collapse when clicking anywhere outside the search pill (and optional history dropdown)!
    if *expanded
        && !icon_resp.clicked()
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(ptr) = ctx.pointer_latest_pos()
        && !pill_rect.contains(ptr)
        && !keep_open_rect.is_some_and(|kr| kr.contains(ptr))
    {
        *expanded = false;
    }

    // Draw magnifying glass icon on the FAR RIGHT
    let icon_col = if *expanded { tokens.primary } else { tokens.on_surface_variant };
    draw_search_icon(ui.painter(), icon_rect.center(), icon_col);

    if icon_resp.clicked() {
        if !*expanded {
            *expanded = true;
        } else if !query.trim().is_empty() {
            submitted = Some(query.trim().to_string());
        } else {
            *expanded = false;
        }
    }

    (submitted, pill_rect)
}

/// Material Design 3 Expressive Slider (thick rounded track + gap + vertical pill handle + stop dot).
pub fn m3_slider_f32(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    label: Option<&str>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);

    if let Some(lbl) = label {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(lbl).size(TYPE_BODY_SMALL).color(tokens.on_surface_variant));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let txt = if suffix.is_empty() {
                    format!("{:.0}", *value)
                } else {
                    format!("{:.0}{}", *value, suffix)
                };
                ui.label(egui::RichText::new(txt).size(TYPE_LABEL_MEDIUM).color(tokens.primary));
            });
        });
    }

    let w = ui.available_width().max(80.0);
    let total_h = 28.0;
    let (rect, mut resp) = ui.allocate_exact_size(vec2(w, total_h), Sense::click_and_drag());

    let pad_x = 6.0;
    let track_left = rect.left() + pad_x;
    let track_right = rect.right() - pad_x;
    let track_w = (track_right - track_left).max(1.0);

    if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
        if let Some(pos) = resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos()) {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let next = min + t * span;
            if (next - *value).abs() > 1e-6 {
                *value = next;
                resp.mark_changed();
            }
        }
    }

    let ctx = ui.ctx();
    let active_t = spring(
        ctx,
        resp.id.with("sl_act"),
        if resp.dragged() || resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_SPATIAL,
    );
    let hover_t = spring(
        ctx,
        resp.id.with("sl_hov"),
        if resp.hovered() { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );

    let frac = ((*value - min) / span).clamp(0.0, 1.0);
    let handle_x = track_left + track_w * frac;
    let cy = rect.center().y;

    let painter = ui.painter();
    let track_h = 12.0;
    let track_top = cy - track_h * 0.5;
    let track_bot = cy + track_h * 0.5;
    let gap = 5.0;

    let active_end = (handle_x - gap).max(track_left);
    if active_end - track_left > 2.0 {
        let active_rect = Rect::from_min_max(pos2(track_left, track_top), pos2(active_end, track_bot));
        let active_col = if hover_t > 0.01 {
            Md3Tokens::state_layer(tokens.primary, tokens.on_primary, hover_t * STATE_HOVER)
        } else {
            tokens.primary
        };
        painter.rect_filled(active_rect, CornerRadius { nw: 6, sw: 6, ne: 2, se: 2 }, active_col);
    }

    let inactive_start = (handle_x + gap).min(track_right);
    if track_right - inactive_start > 2.0 {
        let inactive_rect = Rect::from_min_max(pos2(inactive_start, track_top), pos2(track_right, track_bot));
        painter.rect_filled(
            inactive_rect,
            CornerRadius { nw: 2, sw: 2, ne: 6, se: 6 },
            tokens.surface_container_highest,
        );
        painter.circle_filled(pos2(track_right - 5.0, cy), 2.0, tokens.primary);
    }

    let handle_w = (4.2 - 1.6 * active_t).clamp(2.2, 5.0);
    let handle_h = (24.0 + 3.0 * active_t).clamp(22.0, 28.0);
    let handle_rect = Rect::from_center_size(pos2(handle_x, cy), vec2(handle_w, handle_h));
    painter.rect_filled(handle_rect, CornerRadius::same(3), tokens.primary);

    resp
}

pub fn m3_slider_u32(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    label: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
) -> bool {
    let mut f = *value as f32;
    let resp = m3_slider_f32(
        ui,
        tokens,
        Some(label),
        &mut f,
        (*range.start() as f32)..=(*range.end() as f32),
        suffix,
    );
    let next = f.round() as u32;
    if resp.changed() && next != *value {
        *value = next;
        true
    } else {
        false
    }
}

/// Material Design 3 Expressive Switch (52x30dp track, balanced left/right breathing margin).
pub fn m3_switch(ui: &mut Ui, tokens: &Md3Tokens, on: &mut bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(52.0, 30.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }

    let ctx = ui.ctx();
    let target = if *on { 1.0 } else { 0.0 };
    let pos_t = spring(ctx, resp.id.with("sw_pos"), target, SpringSpec::EXPRESSIVE_FAST_SPATIAL);
    let col_t = spring(ctx, resp.id.with("sw_col"), target, SpringSpec::EXPRESSIVE_FAST_EFFECTS);
    let press_t = spring(
        ctx,
        resp.id.with("sw_prs"),
        if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_SPATIAL,
    );

    let painter = ui.painter();
    let radius = CornerRadius::same(15);
    let track_bg = lerp_color(tokens.surface_container_highest, tokens.primary, col_t);
    painter.rect_filled(rect, radius, track_bg);

    let thumb_x = (rect.left() + 15.0) + (rect.width() - 30.0) * pos_t;
    let thumb_r = (8.0 + 3.0 * col_t + 1.5 * press_t).clamp(7.0, 12.5);
    let thumb_col = lerp_color(tokens.outline, tokens.on_primary, col_t);
    painter.circle_filled(pos2(thumb_x, rect.center().y), thumb_r, thumb_col);
    resp
}

pub fn m3_switch_row(ui: &mut Ui, tokens: &Md3Tokens, title: &str, value: &mut bool) -> bool {
    let mut changed = false;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width().max(200.0), 38.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.label(egui::RichText::new(title).size(TYPE_BODY_MEDIUM).color(tokens.on_surface));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if m3_switch(ui, tokens, value).clicked() {
                    changed = true;
                }
            });
        },
    );
    changed
}

/// Borderless M3 Card Container (16dp radius, pure tonal elevation).
pub fn m3_card(ui: &mut Ui, tokens: &Md3Tokens, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .fill(tokens.surface_container_low)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::same(16))
        .show(ui, add_contents);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum M3BtnVariant {
    Filled,
    Tonal,
    Text,
}

pub fn m3_button(ui: &mut Ui, tokens: &Md3Tokens, label: &str, variant: M3BtnVariant) -> Response {
    let font = FontId::new(tokens.fs(TYPE_LABEL_LARGE), font_medium());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let h_pad = if variant == M3BtnVariant::Text { 12.0 } else { 18.0 };
    let h = (36.0 * tokens.font_scale.max(1.0)).round();
    let w = (galley.size().x + h_pad * 2.0).max(56.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.clicked() {
        let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
        trigger_m3_ripple(ui.ctx(), resp.id, origin);
    }

    let ctx = ui.ctx();
    let press_t = spring(
        ctx,
        resp.id.with("prs"),
        if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_SPATIAL,
    );
    let state_a = spring(
        ctx,
        resp.id.with("st"),
        if resp.is_pointer_button_down_on() {
            STATE_PRESS
        } else if resp.has_focus() {
            STATE_FOCUS
        } else if resp.hovered() {
            STATE_HOVER
        } else {
            0.0
        },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );

    let (base_bg, fg) = match variant {
        M3BtnVariant::Filled => (tokens.primary, tokens.on_primary),
        M3BtnVariant::Tonal => (tokens.secondary_container, tokens.on_secondary_container),
        M3BtnVariant::Text => (Color32::TRANSPARENT, tokens.primary),
    };
    let bg = if state_a > 0.002 {
        let under = if base_bg == Color32::TRANSPARENT { tokens.surface_container } else { base_bg };
        Md3Tokens::state_layer(under, fg, state_a)
    } else {
        base_bg
    };

    let pill_r = h * 0.5;
    let r_f = (pill_r + (10.0 - pill_r) * press_t).clamp(6.0, pill_r).round();
    let r = CornerRadius::same(r_f as u8);
    let draw_rect = rect.shrink(press_t.clamp(-0.2, 1.0));
    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(draw_rect, r, bg);
    }
    paint_m3_ripple_rounded(ctx, ui.painter(), resp.id, draw_rect, r_f, fg);
    ui.painter().text(draw_rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp
}

pub fn m3_filter_chip(ui: &mut Ui, tokens: &Md3Tokens, label: &str, selected: bool) -> Response {
    let font = FontId::new(tokens.fs(TYPE_LABEL_MEDIUM), font_medium());
    let galley = ui.painter().layout_no_wrap(label.to_string(), font.clone(), Color32::WHITE);
    let w = (galley.size().x + 24.0).max(52.0);
    let h = (32.0 * tokens.font_scale.max(1.0)).round();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.clicked() {
        let origin = resp.interact_pointer_pos().unwrap_or(rect.center());
        trigger_m3_ripple(ui.ctx(), resp.id, origin);
    }

    let ctx = ui.ctx();
    let sel_t = spring(ctx, resp.id.with("sel"), if selected { 1.0 } else { 0.0 }, SpringSpec::EXPRESSIVE_FAST_EFFECTS);
    let hov = spring(
        ctx,
        resp.id.with("hov"),
        if resp.hovered() { STATE_HOVER } else { 0.0 },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let base_bg = lerp_color(tokens.surface_container, tokens.primary_container, sel_t);
    let fg = lerp_color(tokens.on_surface_variant, tokens.on_primary_container, sel_t);
    let bg = if hov > 0.002 { Md3Tokens::state_layer(base_bg, fg, hov) } else { base_bg };
    let r_f = (SHAPE_SM + sel_t * 4.0).round();
    ui.painter().rect_filled(rect, CornerRadius::same(r_f as u8), bg);
    paint_m3_ripple_rounded(ctx, ui.painter(), resp.id, rect, r_f, fg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp
}

/// Capsule-back reveal dropdown (AlphaInverted capsule mask, zero borders, zero overflow).
pub fn m3_reveal_dropdown(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    id: Id,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let mut open = ctx.data_mut(|d| d.get_temp::<bool>(id.with("open")).unwrap_or(false));
    let w = ui.available_width().clamp(160.0, 320.0);
    let trigger_h = 36.0;

    let (trigger_rect, trigger_resp) = ui.allocate_exact_size(vec2(w, trigger_h), Sense::click());
    if trigger_resp.clicked() {
        open = !open;
    }

    let hov_a = spring(
        &ctx,
        id.with("hov"),
        if trigger_resp.is_pointer_button_down_on() {
            STATE_PRESS
        } else if trigger_resp.hovered() || open {
            STATE_HOVER
        } else {
            0.0
        },
        SpringSpec::EXPRESSIVE_FAST_EFFECTS,
    );
    let trigger_bg = Md3Tokens::state_layer(tokens.surface_container_high, tokens.on_surface, hov_a);
    let trigger_r = CornerRadius::same((trigger_h * 0.5) as u8);
    ui.painter().rect_filled(trigger_rect, trigger_r, trigger_bg);
    let current = options.get(selected).copied().unwrap_or("请选择");
    ui.painter().text(
        trigger_rect.left_center() + vec2(14.0, 0.0),
        Align2::LEFT_CENTER,
        current,
        FontId::proportional(TYPE_BODY_MEDIUM),
        tokens.on_surface,
    );

    let open_t = spring(&ctx, id.with("t"), if open { 1.0 } else { 0.0 }, SpringSpec::DROPDOWN_REVEAL);
    let mut picked = None;

    if open_t > 0.005 {
        let item_h = 34.0;
        let pad = 6.0;
        let gap = 6.0;
        let panel_h = (options.len().max(1) as f32) * item_h + pad * 2.0;

        let clip_top = trigger_rect.center().y;
        let clip_rect = Rect::from_min_max(
            pos2(trigger_rect.left() - 2.0, clip_top),
            pos2(trigger_rect.right() + 2.0, trigger_rect.bottom() + gap + panel_h + 12.0),
        );
        let start_y = trigger_rect.center().y - panel_h;
        let end_y = trigger_rect.bottom() + gap;
        let panel_y = start_y + (end_y - start_y) * open_t;
        let panel_rect = Rect::from_min_size(pos2(trigger_rect.left(), panel_y), vec2(w, panel_h));

        let area_resp = Area::new(id.with("popup"))
            .order(Order::Foreground)
            .constrain(false)
            .interactable(open && open_t > 0.5)
            .fixed_pos(panel_rect.min)
            .show(&ctx, |ui| {
                ui.set_clip_rect(clip_rect);
                ui.set_opacity(((open_t - 0.05) / 0.95).clamp(0.0, 1.0));
                ui.painter().rect_filled(panel_rect, CornerRadius::same(16), tokens.surface_container_highest);

                ui.scope_builder(egui::UiBuilder::new().max_rect(panel_rect.shrink(pad)), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_clip_rect(clip_rect);
                    for (i, opt) in options.iter().enumerate() {
                        let is_sel = i == selected;
                        let (r, r_resp) = ui.allocate_exact_size(vec2(ui.available_width(), item_h), Sense::click());
                        if is_sel {
                            ui.painter().rect_filled(r, CornerRadius::same(SHAPE_MD as u8), tokens.secondary_container);
                        } else if r_resp.hovered() {
                            let bg = Md3Tokens::state_layer(tokens.surface_container_highest, tokens.on_surface, STATE_HOVER);
                            ui.painter().rect_filled(r, CornerRadius::same(SHAPE_MD as u8), bg);
                        }
                        let fg = if is_sel { tokens.on_secondary_container } else { tokens.on_surface };
                        ui.painter().text(
                            r.left_center() + vec2(12.0, 0.0),
                            Align2::LEFT_CENTER,
                            *opt,
                            FontId::proportional(TYPE_BODY_MEDIUM),
                            fg,
                        );
                        if r_resp.clicked() {
                            picked = Some(i);
                            open = false;
                        }
                    }
                });
            });

        // Capsule cover repaint on Tooltip layer
        let cap_painter = ctx.layer_painter(LayerId::new(Order::Tooltip, id.with("cap")));
        cap_painter.rect_filled(trigger_rect, trigger_r, trigger_bg);
        cap_painter.text(
            trigger_rect.left_center() + vec2(14.0, 0.0),
            Align2::LEFT_CENTER,
            current,
            FontId::proportional(TYPE_BODY_MEDIUM),
            tokens.on_surface,
        );

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        } else if !trigger_resp.clicked()
            && ctx.input(|i| i.pointer.any_pressed())
            && let Some(ptr) = ctx.pointer_latest_pos()
            && !area_resp.response.rect.contains(ptr)
            && !trigger_rect.contains(ptr)
        {
            open = false;
        }
    }

    ctx.data_mut(|d| d.insert_temp(id.with("open"), open));
    picked
}

/// M3 Expressive 7-shape Morphing Polygon Loader (used in startup splash & loading states).
pub fn draw_m3_polygon_loader(
    ctx: &egui::Context,
    painter: &Painter,
    id: Id,
    center: Pos2,
    base_r: f32,
    elapsed: f32,
    color: Color32,
) {
    // Track per-instance start & last-seen time: if unmounted for >0.25s (e.g. switching videos),
    // reset t0 AND spring state to 0.0 so the loader NEVER races at warp speed!
    let (t0, reset_spring) = ctx.data_mut(|d| {
        let key_t0 = id.with("poly_t0");
        let key_last = id.with("poly_last_t");
        let prev_t0 = d.get_temp::<f32>(key_t0);
        let prev_last = d.get_temp::<f32>(key_last);
        let stale = match (prev_t0, prev_last) {
            (Some(t0), Some(last)) => elapsed < t0 || (elapsed - last) > 0.25 || (elapsed - t0) > 3600.0,
            _ => true,
        };
        d.insert_temp(key_last, elapsed);
        if stale {
            d.insert_temp(key_t0, elapsed);
            (elapsed, true)
        } else {
            (prev_t0.unwrap_or(elapsed), false)
        }
    });
    if reset_spring {
        crate::theme::spring_reset(ctx, id, 0.0, 0.0);
    }
    let rel = (elapsed - t0).max(0.0);
    let target_step = (rel / 0.65).floor();
    let step = spring(ctx, id, target_step, SpringSpec { damping: 0.6, stiffness: 200.0 });
    let base_idx = step.floor();
    let local_t = (step - base_idx).clamp(-0.25, 1.25);
    let idx0 = (base_idx.rem_euclid(5.0) as usize) % 5;
    let idx1 = (idx0 + 1) % 5;
    let rot = rel * 0.45 + step * (PI * 0.5);

    let steps = 96usize;
    let mut mesh = Mesh::default();
    let mut outline = Vec::with_capacity(steps);
    mesh.colored_vertex(center, color);
    for i in 0..steps {
        let theta = (i as f32 / steps as f32) * TAU;
        let r0 = preset_radius(idx0, theta);
        let r1 = preset_radius(idx1, theta);
        let r = base_r * (r0 + (r1 - r0) * local_t);
        let a = theta + rot;
        let p = pos2(center.x + a.cos() * r, center.y + a.sin() * r);
        mesh.colored_vertex(p, color);
        outline.push(p);
    }
    for i in 0..steps {
        mesh.add_triangle(0, 1 + i as u32, 1 + ((i + 1) % steps) as u32);
    }
    painter.add(Shape::mesh(mesh));
    // Feathering anti-aliased closed stroke along exact perimeter to eliminate jagged edges!
    painter.add(Shape::closed_line(outline, Stroke::new(1.3_f32, color)));
}

/// 清爽低瓣数 5 形态极坐标半径（4 瓣四叶草 ↔ 圆润五边形 ↔ 胶囊 ↔ 6 瓣软花 ↔ 柔和椭圆）
fn preset_radius(idx: usize, theta: f32) -> f32 {
    match idx {
        0 => 0.94 + 0.20 * (theta * 4.0).cos(), // 4 瓣四叶草
        1 => 0.96 + 0.09 * (theta * 5.0).cos(), // 圆润五边形
        2 => {
            // 胶囊 Pill
            let (c, s) = (theta.cos(), theta.sin());
            1.0 / (c * c / 1.39 + s * s / 0.52).sqrt().max(0.2)
        }
        3 => 0.95 + 0.14 * (theta * 6.0).cos(), // 6 瓣软花
        _ => {
            // 柔和斜椭圆 Oval
            let a = theta - 0.45;
            1.0 / (a.cos().powi(2) / 1.25 + a.sin().powi(2) / 0.67).sqrt().max(0.2)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowChromeAction {
    None,
    Minimize,
    ToggleMaximize,
    Close,
}

/// Custom frameless M3 Window Controls (strictly Minimize / Maximize / Close left-to-right!).
/// `id_salt` isolates hover springs between main window (`"main"`) and player viewport (`"player"`).
pub fn draw_window_controls(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    is_maximized: bool,
    id_salt: &str,
) -> WindowChromeAction {
    let mut action = WindowChromeAction::None;
    let btn_w = 34.0_f32;
    let btn_h = 30.0_f32;
    let gap = 4.0_f32;
    let total_w = btn_w * 3.0 + gap * 2.0;
    let buttons = [
        (WindowChromeAction::Minimize, "最小化"),
        (
            WindowChromeAction::ToggleMaximize,
            if is_maximized { "还原" } else { "最大化" },
        ),
        (WindowChromeAction::Close, "关闭"),
    ];
    let ctx = ui.ctx().clone();

    // Explicit left_to_right container so outer right_to_left layouts NEVER reverse button order!
    ui.allocate_ui_with_layout(
        vec2(total_w, 38.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (i, (act, tip)) in buttons.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(btn_w, btn_h), Sense::click());
                let is_close = *act == WindowChromeAction::Close;
                let btn_id = Id::new(("m3-win-btn", id_salt, i));
                if resp.clicked() {
                    let origin = resp.interact_pointer_pos().unwrap_or(r.center());
                    trigger_m3_ripple(&ctx, btn_id, origin);
                }
                let hov = spring(
                    &ctx,
                    btn_id,
                    if resp.is_pointer_button_down_on() {
                        1.0
                    } else if resp.hovered() {
                        0.7
                    } else {
                        0.0
                    },
                    SpringSpec::EXPRESSIVE_FAST_EFFECTS,
                );
                if hov > 0.01 {
                    let bg = if is_close {
                        lerp_color(Color32::TRANSPARENT, tokens.error_container, hov)
                    } else {
                        Color32::from_rgba_unmultiplied(
                            tokens.on_surface.r(),
                            tokens.on_surface.g(),
                            tokens.on_surface.b(),
                            (hov * 0.14 * 255.0).round() as u8,
                        )
                    };
                    ui.painter().rect_filled(r, CornerRadius::same(14), bg);
                }
                paint_m3_ripple(
                    &ctx,
                    ui.painter(),
                    btn_id,
                    r,
                    if is_close { tokens.error } else { tokens.on_surface },
                );
                let fg = if is_close && hov > 0.25 {
                    lerp_color(tokens.on_surface_variant, tokens.on_error_container, hov)
                } else {
                    lerp_color(tokens.on_surface_variant, tokens.on_surface, hov)
                };
                let s = Stroke::new(1.5_f32, fg);
                let c = r.center();
                match act {
                    WindowChromeAction::Minimize => {
                        ui.painter()
                            .line_segment([pos2(c.x - 5.0, c.y + 1.0), pos2(c.x + 5.0, c.y + 1.0)], s);
                    }
                    WindowChromeAction::ToggleMaximize => {
                        if is_maximized {
                            let front = Rect::from_center_size(pos2(c.x - 1.2, c.y + 1.2), vec2(8.0, 8.0));
                            ui.painter().rect_stroke(front, CornerRadius::same(2), s, StrokeKind::Middle);
                            ui.painter()
                                .line_segment([pos2(c.x - 2.0, c.y - 4.2), pos2(c.x + 4.4, c.y - 4.2)], s);
                            ui.painter()
                                .line_segment([pos2(c.x + 4.4, c.y - 4.2), pos2(c.x + 4.4, c.y + 2.2)], s);
                        } else {
                            let sq = Rect::from_center_size(c, vec2(9.0, 9.0));
                            ui.painter().rect_stroke(sq, CornerRadius::same(2), s, StrokeKind::Middle);
                        }
                    }
                    WindowChromeAction::Close => {
                        ui.painter()
                            .line_segment([pos2(c.x - 4.5, c.y - 4.5), pos2(c.x + 4.5, c.y + 4.5)], s);
                        ui.painter()
                            .line_segment([pos2(c.x + 4.5, c.y - 4.5), pos2(c.x - 4.5, c.y + 4.5)], s);
                    }
                    WindowChromeAction::None => {}
                }
                if resp.on_hover_text(*tip).clicked() {
                    action = *act;
                }
            }
        },
    );
    action
}

/// 8-way frameless window edge resize handles using `ViewportCommand::BeginResize`.
pub fn handle_frameless_resize(ctx: &egui::Context, win_rect: Rect, is_maximized: bool) {
    if is_maximized {
        return;
    }
    let Some(pos) = ctx.pointer_latest_pos() else { return };
    let m = 6.0_f32;
    let left = pos.x <= win_rect.left() + m;
    let right = pos.x >= win_rect.right() - m;
    let top = pos.y <= win_rect.top() + m;
    let bottom = pos.y >= win_rect.bottom() - m;

    let dir = match (left, right, top, bottom) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, _, _, _) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, _, _) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };

    if let Some((resize_dir, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}

/// Bilibili native 5-button action bar icons (matching user's screenshot: solid ThumbUp / Coin / Star / Cache Folder / Share Arrow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BiliActionIcon {
    Like,
    Coin,
    Favorite,
    Cache,
    Share,
    MoreMenu,
}

pub fn draw_bili_action_icon(
    painter: &Painter,
    c: Pos2,
    icon: BiliActionIcon,
    color: Color32,
    bg_cutout: Color32,
    size: f32,
) {
    let u = size / 22.0;
    match icon {
        BiliActionIcon::Like => {
            // Solid Bilibili thumbs-up: left cuff bar + raised thumb + palm
            let cuff = Rect::from_min_max(
                pos2(c.x - 8.2 * u, c.y - 1.2 * u),
                pos2(c.x - 5.0 * u, c.y + 7.2 * u),
            );
            painter.rect_filled(cuff, CornerRadius::same((1.6 * u).max(1.0) as u8), color);
            let palm = vec![
                pos2(c.x - 3.6 * u, c.y - 1.2 * u),
                pos2(c.x - 0.6 * u, c.y - 8.2 * u),
                pos2(c.x + 1.8 * u, c.y - 8.2 * u),
                pos2(c.x + 2.4 * u, c.y - 6.2 * u),
                pos2(c.x + 1.4 * u, c.y - 2.0 * u),
                pos2(c.x + 7.4 * u, c.y - 2.0 * u),
                pos2(c.x + 8.4 * u, c.y - 0.6 * u),
                pos2(c.x + 6.8 * u, c.y + 6.8 * u),
                pos2(c.x + 5.2 * u, c.y + 7.4 * u),
                pos2(c.x - 3.6 * u, c.y + 7.4 * u),
            ];
            let mut mesh = Mesh::default();
            mesh.colored_vertex(pos2(c.x + 1.0 * u, c.y + 2.2 * u), color);
            for &p in &palm {
                mesh.colored_vertex(p, color);
            }
            let n = palm.len() as u32;
            for i in 0..n {
                mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % n));
            }
            painter.add(Shape::mesh(mesh));
            painter.add(Shape::closed_line(palm, Stroke::new(1.1 * u, color)));
        }
        BiliActionIcon::Coin => {
            // Solid coin circle with cutout Bilibili '币' glyph inside!
            painter.circle_filled(c, 8.6 * u, color);
            let s = Stroke::new((1.7 * u).max(1.2), bg_cutout);
            // Top bar of 币
            painter.line_segment([pos2(c.x - 4.2 * u, c.y - 4.0 * u), pos2(c.x + 4.2 * u, c.y - 4.0 * u)], s);
            // Center vertical stem
            painter.line_segment([pos2(c.x, c.y - 4.0 * u), pos2(c.x, c.y + 5.2 * u)], s);
            // Arch legs on left & right
            let arch: Vec<Pos2> = (0..=10)
                .map(|i| {
                    let a = PI + (i as f32 / 10.0) * PI;
                    pos2(c.x + a.cos() * 4.0 * u, c.y + 1.0 * u + a.sin() * 2.8 * u)
                })
                .collect();
            painter.add(Shape::line(arch, s));
            painter.line_segment([pos2(c.x - 4.0 * u, c.y + 1.0 * u), pos2(c.x - 4.0 * u, c.y + 3.8 * u)], s);
            painter.line_segment([pos2(c.x + 4.0 * u, c.y + 1.0 * u), pos2(c.x + 4.0 * u, c.y + 3.8 * u)], s);
        }
        BiliActionIcon::Favorite => {
            // Solid rounded 5-point star
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let a = -PI * 0.5 + i as f32 * (TAU / 10.0);
                let r = if i % 2 == 0 { 9.0 * u } else { 4.3 * u };
                pts.push(pos2(c.x + a.cos() * r, c.y + a.sin() * r));
            }
            let mut mesh = Mesh::default();
            mesh.colored_vertex(c, color);
            for &p in &pts {
                mesh.colored_vertex(p, color);
            }
            for i in 0..10u32 {
                mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % 10));
            }
            painter.add(Shape::mesh(mesh));
            painter.add(Shape::closed_line(pts, Stroke::new(1.2 * u, color)));
        }
        BiliActionIcon::Cache => {
            // Solid folder with cutout download arrow inside!
            let tab = Rect::from_min_max(
                pos2(c.x - 8.4 * u, c.y - 6.8 * u),
                pos2(c.x - 1.4 * u, c.y - 3.6 * u),
            );
            painter.rect_filled(tab, CornerRadius::same((2.2 * u) as u8), color);
            let body = Rect::from_min_max(
                pos2(c.x - 8.4 * u, c.y - 4.6 * u),
                pos2(c.x + 8.4 * u, c.y + 6.8 * u),
            );
            painter.rect_filled(body, CornerRadius::same((3.0 * u) as u8), color);
            let s = Stroke::new((1.8 * u).max(1.2), bg_cutout);
            painter.line_segment([pos2(c.x, c.y - 2.0 * u), pos2(c.x, c.y + 3.6 * u)], s);
            painter.add(Shape::line(
                vec![
                    pos2(c.x - 2.8 * u, c.y + 1.0 * u),
                    pos2(c.x, c.y + 3.8 * u),
                    pos2(c.x + 2.8 * u, c.y + 1.0 * u),
                ],
                s,
            ));
        }
        BiliActionIcon::Share => {
            // Solid curved forward-share arrow
            let pts = vec![
                pos2(c.x + 8.6 * u, c.y - 1.2 * u),
                pos2(c.x + 1.8 * u, c.y - 7.4 * u),
                pos2(c.x + 1.8 * u, c.y - 3.8 * u),
                pos2(c.x - 3.6 * u, c.y - 3.2 * u),
                pos2(c.x - 7.8 * u, c.y + 1.4 * u),
                pos2(c.x - 8.2 * u, c.y + 6.6 * u),
                pos2(c.x - 4.6 * u, c.y + 2.6 * u),
                pos2(c.x + 1.8 * u, c.y + 1.8 * u),
                pos2(c.x + 1.8 * u, c.y + 5.0 * u),
            ];
            let mut mesh = Mesh::default();
            mesh.colored_vertex(pos2(c.x + 1.0 * u, c.y - 0.8 * u), color);
            for &p in &pts {
                mesh.colored_vertex(p, color);
            }
            let n = pts.len() as u32;
            for i in 0..n {
                mesh.add_triangle(0, 1 + i, 1 + ((i + 1) % n));
            }
            painter.add(Shape::mesh(mesh));
            painter.add(Shape::closed_line(pts, Stroke::new(1.1 * u, color)));
        }
        BiliActionIcon::MoreMenu => {
            // Collapsible hamburger menu (three crisp horizontal rounded bars `≡`)
            let half_w = 7.2 * u;
            let h = (2.1 * u).max(1.6);
            let r = (h * 0.5).round().max(1.0) as u8;
            for dy in [-5.0 * u, 0.0, 5.0 * u] {
                let bar = Rect::from_center_size(pos2(c.x, c.y + dy), vec2(half_w * 2.0, h));
                painter.rect_filled(bar, CornerRadius::same(r), color);
            }
        }
    }
}

/// Crisp filled regular equilateral play triangle (正三角形) for video card view counts.
pub fn draw_hollow_play_triangle(painter: &Painter, c: Pos2, size: f32, color: Color32) {
    let side = size * 0.90;
    let half_base = side * 0.5;
    let alt = side * 0.8660254;
    let pts = vec![
        pos2(c.x - alt / 3.0, c.y - half_base),
        pos2(c.x + alt * 2.0 / 3.0, c.y),
        pos2(c.x - alt / 3.0, c.y + half_base),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Crisp YouTube-style circular checkmark badge next to followed UP names.
pub fn draw_followed_check_badge(painter: &Painter, c: Pos2, radius: f32, fill: Color32, check_col: Color32) {
    painter.circle_filled(c, radius, fill);
    let r = radius;
    let pts = vec![
        pos2(c.x - r * 0.44, c.y + r * 0.02),
        pos2(c.x - r * 0.10, c.y + r * 0.36),
        pos2(c.x + r * 0.48, c.y - r * 0.32),
    ];
    painter.add(Shape::line(pts, Stroke::new((r * 0.28).max(1.25), check_col)));
}

/// Work around `egui 0.31.1`'s Windows Chinese Pinyin IME bugs:
/// 1) `TextEdit` drops `ImeEvent::Commit` after `Preedit("")` because `secondary != ime_cursor_range.secondary`
///    (causing typed Chinese text to silently disappear!).
/// 2) Pressing `Enter` during Pinyin composition makes `TextEdit::singleline` surrender focus BEFORE commit,
///    freezing preedit apostrophes like `w's'ba'x` inside the buffer!
///
/// Converting `ImeEvent::Commit(s)` -> `[ImeEvent::Preedit(""), ImeEvent::Disabled, Event::Text(s)]`
/// and suppressing `Key::Enter` while IME is composing guarantees 100% reliable Chinese/Pinyin input
/// across every `TextEdit` in the entire application.
pub fn sanitize_ime_events(ctx: &egui::Context) {
    let key = Id::new("bili_ime_composing_state");
    let was_composing = ctx.data_mut(|d| d.get_temp::<bool>(key).unwrap_or(false));
    let mut composing = was_composing;

    ctx.input_mut(|input| {
        let mut has_ime_activity = was_composing;
        let mut saw_preedit_clear = false;
        let mut out = Vec::with_capacity(input.events.len() + 2);

        for ev in input.events.drain(..) {
            match ev {
                egui::Event::Ime(egui::ImeEvent::Preedit(ref s)) => {
                    has_ime_activity = true;
                    if s.is_empty() {
                        composing = false;
                        saw_preedit_clear = true;
                    } else {
                        composing = true;
                        saw_preedit_clear = false;
                    }
                    out.push(ev);
                }
                egui::Event::Ime(egui::ImeEvent::Commit(committed)) => {
                    has_ime_activity = true;
                    composing = false;
                    if !saw_preedit_clear {
                        out.push(egui::Event::Ime(egui::ImeEvent::Preedit(String::new())));
                    }
                    out.push(egui::Event::Ime(egui::ImeEvent::Disabled));
                    if !committed.is_empty() && committed != "\n" && committed != "\r" {
                        out.push(egui::Event::Text(committed));
                    }
                    saw_preedit_clear = true;
                }
                egui::Event::Ime(egui::ImeEvent::Disabled) => {
                    composing = false;
                    out.push(ev);
                }
                egui::Event::Key {
                    key: egui::Key::Enter,
                    ..
                } if has_ime_activity => {
                    // Swallow Enter that belongs to the Pinyin IME candidate/letter confirmation
                }
                other => out.push(other),
            }
        }
        input.events = out;
    });

    ctx.data_mut(|d| d.insert_temp(key, composing));
}

/// Compact 12px danmaku/comment-box icon for video card stats.
pub fn draw_mini_danmaku_icon(painter: &Painter, c: Pos2, color: Color32) {
    let r = Rect::from_center_size(c, vec2(12.0, 9.0));
    let s = Stroke::new(1.1_f32, color);
    painter.rect_stroke(r, CornerRadius::same(2), s, StrokeKind::Middle);
    painter.line_segment([pos2(c.x - 3.2, c.y - 1.3), pos2(c.x + 1.0, c.y - 1.3)], s);
    painter.line_segment([pos2(c.x - 1.2, c.y + 1.5), pos2(c.x + 3.2, c.y + 1.5)], s);
}

/// Build an egui `LayoutJob` that highlights every occurrence of search terms (case-insensitive,
/// whitespace-separated) in `highlight_color` instead of plain text color.
pub fn build_highlighted_layout_job(
    text: &str,
    keyword: &str,
    font: FontId,
    base_color: Color32,
    highlight_color: Color32,
    wrap_width: f32,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let terms: Vec<String> = keyword
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if terms.is_empty() || text.is_empty() {
        job.append(text, 0.0, egui::TextFormat::simple(font, base_color));
        return job;
    }

    // Match by character index so UTF-8 / CJK boundaries are always exact.
    let chars: Vec<char> = text.chars().collect();
    let lower_chars: Vec<char> = chars.iter().flat_map(|c| c.to_lowercase()).collect();
    // Map simple 1-to-1 lowercase when lengths match; fall back safely if Unicode expansion occurs.
    if lower_chars.len() != chars.len() {
        job.append(text, 0.0, egui::TextFormat::simple(font, base_color));
        return job;
    }
    let mut marks = vec![false; chars.len()];
    for term in &terms {
        let tchars: Vec<char> = term.chars().collect();
        let tlen = tchars.len();
        if tlen == 0 || tlen > lower_chars.len() {
            continue;
        }
        for i in 0..=(lower_chars.len() - tlen) {
            if lower_chars[i..i + tlen] == tchars[..] {
                for m in &mut marks[i..i + tlen] {
                    *m = true;
                }
            }
        }
    }

    let mut run_start = 0usize;
    while run_start < chars.len() {
        let flag = marks[run_start];
        let mut run_end = run_start + 1;
        while run_end < chars.len() && marks[run_end] == flag {
            run_end += 1;
        }
        let seg: String = chars[run_start..run_end].iter().collect();
        let col = if flag { highlight_color } else { base_color };
        job.append(&seg, 0.0, egui::TextFormat::simple(font.clone(), col));
        run_start = run_end;
    }
    job
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HighlightKind {
    Link,
    Bvid,
    Phone,
    Contact,
    KeyPoint,
}

#[derive(Debug, Clone)]
pub struct ExtractedHighlight {
    pub kind: HighlightKind,
    pub label: &'static str,
    pub display: String,
    pub payload: String,
}

/// 清洗候选标题：去掉首尾空白与前导符号，长度必须短且不含 URL。
fn clean_link_caption(raw: &str) -> Option<String> {
    let mut t = raw.trim();
    // 循环剥掉前导符号与空白（处理 "- 【官网】" 这类多层前缀）
    loop {
        let t2 = t
            .trim_start_matches(|c: char| {
                matches!(c, '-' | '•' | '*' | '·' | '【' | '[' | '「' | '>' | '#' | '~' | '+' | '|' | '(' | '（')
            })
            .trim();
        if t2 == t {
            break;
        }
        t = t2;
    }
    let t = t
        .trim_end_matches(|c: char| matches!(c, '】' | ']' | '」' | ':' | '：' | '-' | ' '))
        .trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("http") || lower.contains("www.") || lower.contains("b23.tv")
    {
        return None;
    }
    if t.chars().count() > 20 {
        return None;
    }
    Some(t.to_string())
}

/// 回溯提取 URL 之前同一行（或紧邻上一行）冒号前的短标题，作为链接胶囊的前置标签。
/// 规则保守：同一行取最后一个冒号前的片段（冒号与 URL 之间只能是空白或极短连接词），
/// 取不到则看紧邻上一行（该行不得含 URL、长度需合理）；都取不到则不加标签。
fn extract_link_caption(text: &str, url_start: usize) -> Option<String> {
    let prefix = &text[..url_start.min(text.len())];
    let line_start = prefix.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let same_line = &prefix[line_start..];

    if let Some(ci) = same_line.rfind(|c: char| c == ':' || c == '：') {
        let colon_len = same_line[ci..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        let head = &same_line[..ci];
        let between = same_line[ci + colon_len..].trim();
        // 冒号后到 URL 之间只允许空白或极短连接词，避免误取远处的冒号
        if between.chars().count() <= 4 {
            if let Some(cap) = clean_link_caption(head) {
                return Some(cap);
            }
        }
    }

    if line_start == 0 {
        return None;
    }
    let prev_end = line_start - 1;
    let prev_start = text[..prev_end].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let prev_line = &text[prev_start..prev_end];
    let lower = prev_line.to_ascii_lowercase();
    if lower.contains("://") || lower.contains("http") || lower.contains("www.") || lower.contains("b23.tv")
    {
        return None;
    }
    clean_link_caption(prev_line)
}

/// Extract URLs, BV video IDs, phone numbers, emails/WeChat/QQ contacts, and `【重点】` callouts
/// from video descriptions or comments so they can be shown in dedicated callout boxes.
pub fn extract_text_highlights(text: &str) -> Vec<ExtractedHighlight> {
    use regex::Regex;
    use std::sync::OnceLock;

    static RE_URL: OnceLock<Regex> = OnceLock::new();
    static RE_BV: OnceLock<Regex> = OnceLock::new();
    static RE_PHONE: OnceLock<Regex> = OnceLock::new();
    static RE_EMAIL: OnceLock<Regex> = OnceLock::new();
    static RE_CONTACT: OnceLock<Regex> = OnceLock::new();
    static RE_BRACKET: OnceLock<Regex> = OnceLock::new();

    let re_url = RE_URL.get_or_init(|| {
        Regex::new(r#"(?i)(?:https?://|b23\.tv/)[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]+"#).unwrap()
    });
    let re_bv = RE_BV.get_or_init(|| Regex::new(r"\b(BV1[0-9A-Za-z]{9})\b").unwrap());
    let re_phone = RE_PHONE.get_or_init(|| {
        Regex::new(r"(?:^|[^\d])((?:1[3-9]\d{9})|(?:400|800)[-\s]?\d{3}[-\s]?\d{4}|(?:0\d{2,3}-\d{7,8}))(?:[^\d]|$)").unwrap()
    });
    let re_email = RE_EMAIL
        .get_or_init(|| Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}").unwrap());
    let re_contact = RE_CONTACT.get_or_init(|| {
        Regex::new(r"(?i)(?:微信|vx|wx|qq群?|企鹅群?|商务合作|联系)[:：\s+]*([A-Za-z0-9_\-]{5,24})").unwrap()
    });
    let re_bracket = RE_BRACKET.get_or_init(|| Regex::new(r"【([^】\n]{3,36})】").unwrap());

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for m in re_url.find_iter(text) {
        let raw = m.as_str().trim_end_matches(|c: char| matches!(c, ')' | ']' | '，' | '。' | ',' | '.' | '!' | '！' | ';'));
        if raw.len() < 8 {
            continue;
        }
        let full = if raw.starts_with("http://") || raw.starts_with("https://") {
            raw.to_string()
        } else {
            format!("https://{}", raw)
        };
        // 回溯提取「标题：链接」结构里的前置标题，显示在链接胶囊最前面
        let caption = extract_link_caption(text, m.start());
        let display = match &caption {
            Some(cap) => format!("{} \u{00B7} {}", cap, raw),
            None => raw.to_string(),
        };
        // 同一个链接重复出现时标签各自独立提取 -> 以 (URL, 标签) 组合去重
        let dedup_key = match &caption {
            Some(cap) => format!("{}|{}", full, cap),
            None => full.clone(),
        };
        if seen.insert(dedup_key) {
            out.push(ExtractedHighlight {
                kind: HighlightKind::Link,
                label: "链接",
                display,
                payload: full,
            });
        }
    }

    for cap in re_bv.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let bv = m.as_str().to_string();
            if seen.insert(bv.clone()) {
                out.push(ExtractedHighlight {
                    kind: HighlightKind::Bvid,
                    label: "关联视频",
                    display: bv.clone(),
                    payload: bv,
                });
            }
        }
    }

    for cap in re_phone.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let num = m.as_str().trim().to_string();
            if seen.insert(num.clone()) {
                out.push(ExtractedHighlight {
                    kind: HighlightKind::Phone,
                    label: "电话",
                    display: num.clone(),
                    payload: num,
                });
            }
        }
    }

    for m in re_email.find_iter(text) {
        let mail = m.as_str().to_string();
        if seen.insert(mail.clone()) {
            out.push(ExtractedHighlight {
                kind: HighlightKind::Contact,
                label: "邮箱",
                display: mail.clone(),
                payload: mail,
            });
        }
    }

    for cap in re_contact.captures_iter(text) {
        let whole = cap.get(0).map(|m| m.as_str().trim()).unwrap_or("");
        let id = cap.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        if !id.is_empty() && seen.insert(id.to_string()) {
            out.push(ExtractedHighlight {
                kind: HighlightKind::Contact,
                label: "联系方式",
                display: whole.to_string(),
                payload: id.to_string(),
            });
        }
    }

    for cap in re_bracket.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let kp = m.as_str().trim().to_string();
            if !kp.is_empty() && seen.insert(kp.clone()) {
                out.push(ExtractedHighlight {
                    kind: HighlightKind::KeyPoint,
                    label: "重点",
                    display: kp.clone(),
                    payload: kp,
                });
            }
        }
    }

    // 上限从 6 提到 12：简介里链接常常很多，截断会让后面的「标题 · 链接」标签丢失
    out.truncate(12);
    out
}

/// Render extracted links, phone numbers, contacts, BV references, and key points inside
/// dedicated M3 tonal callout boxes with one-click open / play / copy actions.
pub fn render_extracted_highlights(
    ui: &mut Ui,
    tokens: &Md3Tokens,
    text: &str,
    on_open_bvid: &mut Option<String>,
    on_toast: &mut Option<String>,
) {
    let items = extract_text_highlights(text);
    if items.is_empty() {
        return;
    }
    ui.add_space(6.0);
    let accent = tokens.primary;
    let box_bg = Md3Tokens::state_layer(tokens.surface_container, accent, 0.08);
    let border_col = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 72);

    egui::Frame::NONE
        .fill(box_bg)
        .stroke(Stroke::new(1.0, border_col))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(120.0);
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            let row_h = (tokens.fs(12.0) * 1.45 + 6.0).max(24.0);
            let badge_font = FontId::new(tokens.fs(10.5), font_medium());
            let text_font = FontId::proportional(tokens.fs(12.0));
            let btn_sz = 24.0_f32;

            for (idx, item) in items.iter().enumerate() {
                let icon = match item.kind {
                    HighlightKind::Link => M3Icon::Link,
                    HighlightKind::Bvid => M3Icon::Play,
                    HighlightKind::Phone => M3Icon::Phone,
                    HighlightKind::Contact => M3Icon::Mail,
                    HighlightKind::KeyPoint => M3Icon::Highlight,
                };
                let (row_rect, _) = ui.allocate_exact_size(vec2(inner_w, row_h), Sense::hover());
                let cy = row_rect.center().y;

                // 1. Left icon
                draw_m3_icon(ui.painter(), pos2(row_rect.left() + 7.0, cy), icon, accent, 12.5);

                // 2. Category tonal badge
                let bg_galley = ui.painter().layout_no_wrap(
                    item.label.to_string(),
                    badge_font.clone(),
                    tokens.on_primary_container,
                );
                let badge_w = bg_galley.size().x + 10.0;
                let badge_h = (bg_galley.size().y + 4.0).min(row_h - 2.0);
                let badge_rect = Rect::from_min_size(
                    pos2(row_rect.left() + 20.0, cy - badge_h * 0.5),
                    vec2(badge_w, badge_h),
                );
                ui.painter().rect_filled(badge_rect, CornerRadius::same(5), tokens.primary_container);
                ui.painter().galley(
                    pos2(badge_rect.left() + 5.0, cy - bg_galley.size().y * 0.5),
                    bg_galley,
                    tokens.on_primary_container,
                );

                // 3. Far-right action button strictly reserved BEFORE laying out middle text!
                let btn_rect = Rect::from_min_size(
                    pos2(row_rect.right() - btn_sz, cy - btn_sz * 0.5),
                    vec2(btn_sz, btn_sz),
                );
                let action_tip = match item.kind {
                    HighlightKind::Link => "复制链接",
                    HighlightKind::Bvid => "播放视频",
                    _ => "复制内容",
                };
                let act_icon = match item.kind {
                    HighlightKind::Bvid => M3Icon::Play,
                    _ => M3Icon::Copy,
                };
                let btn_resp = ui.interact(btn_rect, ui.id().with(("hl_act", idx, &item.payload)), Sense::click());
                if btn_resp.hovered() {
                    ui.painter().rect_filled(
                        btn_rect,
                        CornerRadius::same((btn_sz * 0.5) as u8),
                        Color32::from_rgba_unmultiplied(
                            tokens.on_surface.r(),
                            tokens.on_surface.g(),
                            tokens.on_surface.b(),
                            22,
                        ),
                    );
                }
                draw_m3_icon(ui.painter(), btn_rect.center(), act_icon, tokens.on_surface_variant, 13.0);
                if btn_resp.on_hover_text(action_tip).clicked() {
                    match item.kind {
                        HighlightKind::Bvid => {
                            *on_open_bvid = Some(item.payload.clone());
                        }
                        _ => {
                            ui.ctx().copy_text(item.payload.clone());
                            *on_toast = Some(format!("已复制: {}", item.payload));
                        }
                    }
                }

                // 4. Middle text strictly bounded to [badge_rect.right() + 7, btn_rect.left() - 8] -> guaranteed `…` with ZERO overlap!
                // Never use selectable Label (which forces I-beam text-edit cursor); keep default arrow cursor
                // and highlight hovered text to 100% pure white.
                let text_left = badge_rect.right() + 7.0;
                let text_right = (btn_rect.left() - 8.0).max(text_left + 20.0);
                let text_rect = Rect::from_min_max(pos2(text_left, row_rect.top()), pos2(text_right, row_rect.bottom()));
                let lbl_resp = ui.interact(
                    text_rect,
                    ui.id().with(("hl_txt", idx, &item.payload)),
                    Sense::click(),
                );
                let hovered = lbl_resp.hovered();
                let text_col = if hovered {
                    Color32::WHITE
                } else if matches!(item.kind, HighlightKind::Link | HighlightKind::Bvid) {
                    accent
                } else {
                    tokens.on_surface
                };
                let mut job = egui::text::LayoutJob::single_section(
                    item.display.clone(),
                    egui::TextFormat::simple(text_font.clone(), text_col),
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: (text_rect.width() - 2.0).max(16.0),
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let galley = ui.painter().layout_job(job);
                if hovered && !tokens.is_dark {
                    let pill = Rect::from_min_size(
                        pos2(text_rect.left() - 3.0, cy - galley.size().y * 0.5 - 2.0),
                        vec2((galley.size().x + 6.0).min(text_rect.width() + 4.0), galley.size().y + 4.0),
                    );
                    ui.painter().rect_filled(pill, CornerRadius::same(4), accent);
                }
                ui.painter().with_clip_rect(text_rect).galley(
                    pos2(text_rect.left(), cy - galley.size().y * 0.5),
                    galley,
                    text_col,
                );
                if lbl_resp.on_hover_text(&item.payload).clicked() {
                    match item.kind {
                        HighlightKind::Link => {
                            let _ = open::that(&item.payload);
                        }
                        HighlightKind::Bvid => {
                            *on_open_bvid = Some(item.payload.clone());
                        }
                        _ => {
                            ui.ctx().copy_text(item.payload.clone());
                            *on_toast = Some(format!("已复制{}: {}", item.label, item.payload));
                        }
                    }
                }
            }
        });
}
