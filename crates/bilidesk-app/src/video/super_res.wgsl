// Real-time GPU Video Super-Resolution Shaders (WGSL) for BiliDesk-M3
//
// Algorithms adapted from open-source MIT-licensed GPU upscaling specifications:
// 1. AMD FidelityFX CAS (Contrast Adaptive Sharpening)
// 2. AMD FidelityFX FSR 1.0 (EASU Edge-Adaptive Spatial Upsampling + RCAS Robust Sharpening)
// 3. Anime4K (Gradient Line-Thinning / PushGrad + Directional Edge Reconstruction)

struct Uniforms {
    src_size: vec2<f32>,
    dst_size: vec2<f32>,
    mode: u32,      // 1 = CAS, 2 = FSR1, 3 = Anime4K
    sharpness: f32, // 0.0 ..= 2.0
    alpha: f32,     // window composite opacity 0.0 ..= 1.0
    _pad: f32,
};

@group(0) @binding(0) var u_tex: texture_2d<f32>;
@group(0) @binding(1) var u_sampler: sampler;
@group(0) @binding(2) var<uniform> u: Uniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// Fullscreen triangle covering NDC [-1, 1] -> UV [0, 1] with zero vertex buffer overhead
@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    var out: VsOut;
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn sample_clamped(uv: vec2<f32>) -> vec3<f32> {
    let clamped = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSample(u_tex, u_sampler, clamped).rgb;
}

fn fetch_texel(coord: vec2<i32>, dims: vec2<i32>) -> vec3<f32> {
    let c = clamp(coord, vec2<i32>(0), dims - vec2<i32>(1));
    return textureLoad(u_tex, c, 0).rgb;
}

// ============================================================================
// 1. AMD FidelityFX FSR 1.0 — EASU (12-tap Edge-Adaptive Spatial Upsampling)
// ============================================================================

fn easu_set(
    dir: ptr<function, vec2<f32>>,
    len: ptr<function, f32>,
    pp: vec2<f32>,
    bi_s: bool,
    bi_t: bool,
    bi_u: bool,
    bi_v: bool,
    l_a: f32,
    l_b: f32,
    l_c: f32,
    l_d: f32,
    l_e: f32,
) {
    var w = 0.0;
    if bi_s { w = (1.0 - pp.x) * (1.0 - pp.y); }
    if bi_t { w = pp.x * (1.0 - pp.y); }
    if bi_u { w = (1.0 - pp.x) * pp.y; }
    if bi_v { w = pp.x * pp.y; }

    let dc = l_d - l_c;
    let cb = l_c - l_b;
    var len_x = max(abs(dc), abs(cb));
    len_x = select(1.0 / len_x, 0.0, len_x < 1e-5);
    let dir_x = l_d - l_b;
    (*dir).x += dir_x * w;
    len_x = clamp(abs(dir_x) * len_x, 0.0, 1.0);
    len_x *= len_x;
    *len += len_x * w;

    let ec = l_e - l_c;
    let ca = l_c - l_a;
    var len_y = max(abs(ec), abs(ca));
    len_y = select(1.0 / len_y, 0.0, len_y < 1e-5);
    let dir_y = l_e - l_a;
    (*dir).y += dir_y * w;
    len_y = clamp(abs(dir_y) * len_y, 0.0, 1.0);
    len_y *= len_y;
    *len += len_y * w;
}

fn easu_tap(
    a_c: ptr<function, vec3<f32>>,
    a_w: ptr<function, f32>,
    off: vec2<f32>,
    dir: vec2<f32>,
    len: vec2<f32>,
    lob: f32,
    clp: f32,
    c: vec3<f32>,
) {
    // Rotate offset into local edge-aligned basis and stretch anisotropically
    let v = vec2<f32>(
        off.x * dir.x + off.y * dir.y,
        off.x * (-dir.y) + off.y * dir.x,
    ) * len;
    let d2 = min(dot(v, v), clp);
    // Fast Lanczos2 polynomial approximation from FidelityFX FSR 1.0
    var w_b = 0.4 * d2 - 1.0;
    var w_a = lob * d2 - 1.0;
    w_b *= w_b;
    w_a *= w_a;
    w_b = 1.5625 * w_b - 0.5625;
    let w = w_b * w_a;
    *a_c += c * w;
    *a_w += w;
}

fn fsr1_easu(uv: vec2<f32>) -> vec3<f32> {
    let dims_u = textureDimensions(u_tex, 0);
    let dims = vec2<i32>(dims_u);
    let src_f = vec2<f32>(dims_u);

    let pp = uv * src_f - vec2<f32>(0.5);
    let fp = floor(pp);
    let f = pp - fp;
    let base = vec2<i32>(fp);

    // 12-tap cross stencil:
    //     b c
    //   e f g h
    //   i j k l
    //     n o
    let b = fetch_texel(base + vec2<i32>( 0, -1), dims);
    let c = fetch_texel(base + vec2<i32>( 1, -1), dims);
    let e = fetch_texel(base + vec2<i32>(-1,  0), dims);
    let f_c = fetch_texel(base + vec2<i32>( 0,  0), dims);
    let g = fetch_texel(base + vec2<i32>( 1,  0), dims);
    let h = fetch_texel(base + vec2<i32>( 2,  0), dims);
    let i_c = fetch_texel(base + vec2<i32>(-1,  1), dims);
    let j = fetch_texel(base + vec2<i32>( 0,  1), dims);
    let k = fetch_texel(base + vec2<i32>( 1,  1), dims);
    let l = fetch_texel(base + vec2<i32>( 2,  1), dims);
    let n = fetch_texel(base + vec2<i32>( 0,  2), dims);
    let o = fetch_texel(base + vec2<i32>( 1,  2), dims);

    let l_b = luma(b);
    let l_c = luma(c);
    let l_e = luma(e);
    let l_f = luma(f_c);
    let l_g = luma(g);
    let l_h = luma(h);
    let l_i = luma(i_c);
    let l_j = luma(j);
    let l_k = luma(k);
    let l_l = luma(l);
    let l_n = luma(n);
    let l_o = luma(o);

    var dir = vec2<f32>(0.0);
    var len = 0.0;
    easu_set(&dir, &len, f, true,  false, false, false, l_b, l_e, l_f, l_g, l_j);
    easu_set(&dir, &len, f, false, true,  false, false, l_c, l_f, l_g, l_h, l_k);
    easu_set(&dir, &len, f, false, false, true,  false, l_f, l_i, l_j, l_k, l_n);
    easu_set(&dir, &len, f, false, false, false, true,  l_g, l_j, l_k, l_l, l_o);

    let dir_r = dot(dir, dir);
    let zro = dir_r < (1.0 / 32768.0);
    if zro {
        dir = vec2<f32>(1.0, 0.0);
    } else {
        dir = dir * inverseSqrt(dir_r);
    }

    len = len * 0.5;
    len *= len;
    let stretch = (dir.x * dir.x + dir.y * dir.y) / max(abs(dir.x), abs(dir.y));
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len;
    let clp = 1.0 / lob;

    // 4-corner anti-ringing clamp bounds
    let min4 = min(min(f_c, g), min(j, k));
    let max4 = max(max(f_c, g), max(j, k));

    var a_c = vec3<f32>(0.0);
    var a_w = 0.0;
    easu_tap(&a_c, &a_w, vec2<f32>( 0.0, -1.0) - f, dir, len2, lob, clp, b);
    easu_tap(&a_c, &a_w, vec2<f32>( 1.0, -1.0) - f, dir, len2, lob, clp, c);
    easu_tap(&a_c, &a_w, vec2<f32>(-1.0,  1.0) - f, dir, len2, lob, clp, i_c);
    easu_tap(&a_c, &a_w, vec2<f32>( 0.0,  1.0) - f, dir, len2, lob, clp, j);
    easu_tap(&a_c, &a_w, vec2<f32>( 0.0,  0.0) - f, dir, len2, lob, clp, f_c);
    easu_tap(&a_c, &a_w, vec2<f32>(-1.0,  0.0) - f, dir, len2, lob, clp, e);
    easu_tap(&a_c, &a_w, vec2<f32>( 1.0,  1.0) - f, dir, len2, lob, clp, k);
    easu_tap(&a_c, &a_w, vec2<f32>( 2.0,  1.0) - f, dir, len2, lob, clp, l);
    easu_tap(&a_c, &a_w, vec2<f32>( 2.0,  0.0) - f, dir, len2, lob, clp, h);
    easu_tap(&a_c, &a_w, vec2<f32>( 1.0,  0.0) - f, dir, len2, lob, clp, g);
    easu_tap(&a_c, &a_w, vec2<f32>( 1.0,  2.0) - f, dir, len2, lob, clp, o);
    easu_tap(&a_c, &a_w, vec2<f32>( 0.0,  2.0) - f, dir, len2, lob, clp, n);

    let result = a_c / max(a_w, 1e-5);
    return clamp(result, min4, max4);
}

// ============================================================================
// 2. Anime4K Pass 1 — Gradient Push / Line Thinning + Edge-Preserving Upscale
// ============================================================================

fn anime4k_pass1(uv: vec2<f32>) -> vec3<f32> {
    // Start from sharp EASU edge-adaptive upscale so 720p/1080p curves stay razor-smooth
    let base = fsr1_easu(uv);

    let px = 1.0 / max(u.src_size, vec2<f32>(1.0));
    let tl = sample_clamped(uv + vec2<f32>(-px.x, -px.y));
    let tc = sample_clamped(uv + vec2<f32>(  0.0, -px.y));
    let tr = sample_clamped(uv + vec2<f32>( px.x, -px.y));
    let ml = sample_clamped(uv + vec2<f32>(-px.x,   0.0));
    let mr = sample_clamped(uv + vec2<f32>( px.x,   0.0));
    let bl = sample_clamped(uv + vec2<f32>(-px.x,  px.y));
    let bc = sample_clamped(uv + vec2<f32>(  0.0,  px.y));
    let br = sample_clamped(uv + vec2<f32>( px.x,  px.y));

    let l_tl = luma(tl); let l_tc = luma(tc); let l_tr = luma(tr);
    let l_ml = luma(ml); let l_mc = luma(base); let l_mr = luma(mr);
    let l_bl = luma(bl); let l_bc = luma(bc); let l_br = luma(br);

    // Sobel gradient (Anime4K edge normal direction)
    let gx = (l_tr + 2.0 * l_mr + l_br) - (l_tl + 2.0 * l_ml + l_bl);
    let gy = (l_bl + 2.0 * l_bc + l_br) - (l_tl + 2.0 * l_tc + l_tr);
    let g_mag = clamp(sqrt(gx * gx + gy * gy), 0.0, 1.0);

    // Thin dark anime outlines by pushing bright neighbors slightly inward along strong gradients
    let max_n = max(max(tc, bc), max(ml, mr));
    let min_n = min(min(tc, bc), min(ml, mr));
    let l_max = max(max(l_tc, l_bc), max(l_ml, l_mr));
    let l_min = min(min(l_tc, l_bc), min(l_ml, l_mr));

    // Line-thinning factor: only activates on strong line edges, preserves flat cel shading & skin tones
    let thin_strength = clamp(0.14 + 0.28 * clamp(u.sharpness, 0.0, 2.0), 0.0, 0.72) * smoothstep(0.08, 0.45, g_mag);
    let is_dark_edge = step(l_mc, (l_max + l_min) * 0.5);
    let pushed = mix(
        mix(base, max_n, thin_strength * 0.55),
        mix(base, min_n, thin_strength * 0.65),
        is_dark_edge,
    );

    // Anti-ringing clamp against local neighborhood extrema
    let lo = min(base, min(min(tl, tr), min(bl, br)));
    let hi = max(base, max(max(tl, tr), max(bl, br)));
    return clamp(pushed, lo, hi);
}

// ============================================================================
// Pass 1 Fragment Entry (renders into intermediate full-resolution texture)
// ============================================================================
@fragment
fn fs_pass1(in: VsOut) -> @location(0) vec4<f32> {
    var rgb: vec3<f32>;
    if u.mode == 3u {
        rgb = anime4k_pass1(in.uv);
    } else {
        rgb = fsr1_easu(in.uv);
    }
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

// ============================================================================
// 3. AMD FidelityFX CAS (Contrast Adaptive Sharpening)
// ============================================================================
fn cas_filter(uv: vec2<f32>) -> vec3<f32> {
    let dims_f = vec2<f32>(textureDimensions(u_tex, 0));
    let px = 1.0 / max(dims_f, vec2<f32>(1.0));

    let a = sample_clamped(uv + vec2<f32>(-px.x, -px.y));
    let b = sample_clamped(uv + vec2<f32>(  0.0, -px.y));
    let c = sample_clamped(uv + vec2<f32>( px.x, -px.y));
    let d = sample_clamped(uv + vec2<f32>(-px.x,   0.0));
    let e = sample_clamped(uv);
    let f = sample_clamped(uv + vec2<f32>( px.x,   0.0));
    let g = sample_clamped(uv + vec2<f32>(-px.x,  px.y));
    let h = sample_clamped(uv + vec2<f32>(  0.0,  px.y));
    let i = sample_clamped(uv + vec2<f32>( px.x,  px.y));

    // Soft min and max (cross + full 3x3 average for anti-aliasing)
    var mn = min(min(min(d, e), min(f, b)), h);
    let mn2 = min(mn, min(min(a, c), min(g, i)));
    mn += mn2;

    var mx = max(max(max(d, e), max(f, b)), h);
    let mx2 = max(mx, max(max(a, c), max(g, i)));
    mx += mx2;

    let rcp_mx = vec3<f32>(1.0) / max(mx, vec3<f32>(1e-5));
    var amp = clamp(min(mn, vec3<f32>(2.0) - mx) * rcp_mx, vec3<f32>(0.0), vec3<f32>(1.0));
    amp = sqrt(amp);

    // Peak sharpness range: -1/8 (gentle) to -1/5 (100%) to -1/4.18 (200% high boost)
    let s = clamp(u.sharpness, 0.0, 2.0);
    let denom = select(mix(8.0, 5.0, s), mix(5.0, 4.18, s - 1.0), s > 1.0);
    let peak = -1.0 / denom;
    let w = amp * peak;
    let rcp_w = vec3<f32>(1.0) / (vec3<f32>(1.0) + 4.0 * w);

    let out_rgb = ((b + d + f + h) * w + e) * rcp_w;
    return clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// ============================================================================
// 4. AMD FidelityFX FSR 1.0 — RCAS (Robust Contrast-Adaptive Sharpening)
// ============================================================================
fn fsr1_rcas(uv: vec2<f32>, boost: f32) -> vec3<f32> {
    let dims_u = textureDimensions(u_tex, 0);
    let dims = vec2<i32>(dims_u);
    let coord = vec2<i32>(uv * vec2<f32>(dims_u));

    let b = fetch_texel(coord + vec2<i32>( 0, -1), dims);
    let d = fetch_texel(coord + vec2<i32>(-1,  0), dims);
    let e = fetch_texel(coord, dims);
    let f = fetch_texel(coord + vec2<i32>( 1,  0), dims);
    let h = fetch_texel(coord + vec2<i32>( 0,  1), dims);

    let b_l = luma(b);
    let d_l = luma(d);
    let e_l = luma(e);
    let f_l = luma(f);
    let h_l = luma(h);

    // Noise detection to avoid amplifying video compression artifacts / film grain
    var nz = 0.25 * (b_l + d_l + f_l + h_l) - e_l;
    let range_l = max(max(max(b_l, d_l), max(e_l, f_l)), h_l)
                - min(min(min(b_l, d_l), min(e_l, f_l)), h_l);
    nz = clamp(abs(nz) / max(range_l, 1e-5), 0.0, 1.0);
    nz = -0.5 * nz + 1.0;

    // Min and max of 4 cross neighbors
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));

    let hit_min = mn4 / max(4.0 * mx4, vec3<f32>(1e-5));
    let hit_max = (vec3<f32>(1.0) - mx4) / max(4.0 * mn4 - vec3<f32>(4.0), vec3<f32>(-1e-5));
    let lobe_rgb = max(-hit_min, hit_max);
    let s = clamp(u.sharpness * boost, 0.0, 2.2);
    let extra = max(s - 1.0, 0.0);
    let limit = mix(0.25 - (1.0 / 16.0), 0.232, clamp(extra, 0.0, 1.0));
    let sharp_val = mix(0.25, 1.0, clamp(s, 0.0, 1.0));
    var lobe = max(-limit, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0)) * sharp_val;
    lobe *= mix(nz, 1.0, clamp(extra * 0.45, 0.0, 0.45));

    let rcp_l = 1.0 / (4.0 * lobe + 1.0);
    var out_rgb = (lobe * (b + d + f + h) + e) * rcp_l;
    if extra > 0.01 {
        let blur = 0.25 * (b + d + f + h);
        let detail = e - blur;
        out_rgb = out_rgb + detail * (0.45 * extra) * nz;
    }
    return clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// ============================================================================
// Pass 2 Fragment Entry (presents directly into egui swapchain RenderPass)
// ============================================================================
@fragment
fn fs_pass2(in: VsOut) -> @location(0) vec4<f32> {
    var rgb: vec3<f32>;
    if u.mode == 1u {
        rgb = cas_filter(in.uv);
    } else if u.mode == 3u {
        // Anime4K Pass 2: crisp high-definition line contrast restoration with anti-noise guard
        rgb = fsr1_rcas(in.uv, 1.18);
    } else {
        // FSR 1.0 Pass 2: RCAS over EASU-upscaled intermediate texture
        rgb = fsr1_rcas(in.uv, 1.0);
    }
    return vec4<f32>(rgb, u.alpha);
}
