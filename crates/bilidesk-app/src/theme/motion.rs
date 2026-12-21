#![allow(dead_code)]

use egui::{Color32, Context, Id};

/// Official Material Design 3 Motion Physics spring parameters (mass = 1.0).
#[derive(Debug, Clone, Copy)]
pub struct SpringSpec {
    pub damping: f32,
    pub stiffness: f32,
}

impl SpringSpec {
    /// Small interactive controls: switches, buttons, chips.
    pub const EXPRESSIVE_FAST_SPATIAL: Self = Self { damping: 0.6, stiffness: 800.0 };
    /// Shared sliding pill (navigation rail & segmented tabs).
    pub const EXPRESSIVE_SLIDE_PILL: Self = Self { damping: 0.68, stiffness: 680.0 };
    /// Playful bouncy indicator spring for Navigation Rail & sliding tabs.
    pub const EXPRESSIVE_BOUNCE_DOT: Self = Self { damping: 0.56, stiffness: 660.0 };
    /// Partial-screen transitions: search bar expand, panels.
    pub const EXPRESSIVE_DEFAULT_SPATIAL: Self = Self { damping: 0.82, stiffness: 380.0 };
    /// Startup container-transform expand.
    pub const SPLASH_EXPAND: Self = Self { damping: 0.94, stiffness: 340.0 };
    /// Dropdown reveal (Fast-Out Slow-In, almost no overshoot).
    pub const DROPDOWN_REVEAL: Self = Self { damping: 0.96, stiffness: 360.0 };
    /// Emphasized Decelerate for floating/hover popups (critically damped, ZERO bounce/overshoot!).
    pub const EMPHASIZED_DECELERATE: Self = Self { damping: 1.0, stiffness: 460.0 };
    /// State layers, color & opacity transitions (critically damped, never overshoots).
    pub const EXPRESSIVE_FAST_EFFECTS: Self = Self { damping: 1.0, stiffness: 3800.0 };
    pub const EXPRESSIVE_DEFAULT_EFFECTS: Self = Self { damping: 1.0, stiffness: 1600.0 };
}

#[derive(Debug, Clone, Copy)]
struct SpringState {
    value: f32,
    velocity: f32,
}

pub fn spring_reset(ctx: &Context, id: Id, value: f32, velocity: f32) {
    ctx.data_mut(|d| d.insert_temp(id, SpringState { value, velocity }));
}

pub fn spring_with_velocity(ctx: &Context, id: Id, target: f32, spec: SpringSpec) -> (f32, f32) {
    let raw_dt = ctx.input(|i| i.stable_dt);
    let mut state: SpringState = ctx.data_mut(|d| {
        d.get_temp::<SpringState>(id)
            .unwrap_or(SpringState { value: target, velocity: 0.0 })
    });
    let dt = raw_dt.clamp(0.0, 1.0 / 30.0);
    if dt <= 1e-5 {
        if (state.value - target).abs() >= 0.0005 || state.velocity.abs() >= 0.001 {
            ctx.request_repaint();
        }
        return (state.value, state.velocity);
    }

    let substeps = 4;
    let h = dt / (substeps as f32);
    let c = 2.0 * spec.damping * spec.stiffness.sqrt();

    let mut active = false;
    for _ in 0..substeps {
        let displacement = state.value - target;
        let accel = -spec.stiffness * displacement - c * state.velocity;
        state.velocity += accel * h;
        state.value += state.velocity * h;
    }

    if (state.value - target).abs() < 0.0005 && state.velocity.abs() < 0.001 {
        state.value = target;
        state.velocity = 0.0;
    } else {
        active = true;
    }

    ctx.data_mut(|d| d.insert_temp(id, state));
    if active {
        ctx.request_repaint();
    }
    (state.value, state.velocity)
}

pub fn spring(ctx: &Context, id: Id, target: f32, spec: SpringSpec) -> f32 {
    spring_with_velocity(ctx, id, target, spec).0
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
        (f32::from(a.a()) * inv + f32::from(b.a()) * t).round() as u8,
    )
}
