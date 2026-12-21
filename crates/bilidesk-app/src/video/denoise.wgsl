// Real-time GPU Video Denoising Shaders (WGSL) for BiliDesk-M3
//
// Open-source real-time GPU denoising algorithms:
// 1. Bilateral Filter (Tomasi & Manduchi — edge-preserving spatial × range Gaussian)
// 2. Non-Local Means / NLMeans (Buades et al. — patch-based L2 similarity)
// 3. Edge-Avoiding À-Trous Wavelet (Dammertz et al. — B3-spline sparse wavelet with edge-stopping)
// 4. 3x3 Luminance-Ordered Median Filter (9-tap sorting network for impulse / mosquito noise)

struct DenoiseUniforms {
    src_size: vec2<f32>,
    mode: u32,      // 1 = Bilateral, 2 = NLMeans, 3 = ATrous, 4 = Median
    strength: f32,  // 0.0 ..= 1.0
    alpha: f32,     // window composite opacity 0.0 ..= 1.0
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var u_tex: texture_2d<f32>;
@group(0) @binding(1) var u_sampler: sampler;
@group(0) @binding(2) var<uniform> u: DenoiseUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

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

fn sample_off(uv: vec2<f32>, off: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let p = clamp(uv + off * texel, vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSample(u_tex, u_sampler, p).rgb;
}

// 1. Edge-preserving 5x5 Bilateral Filter
fn denoise_bilateral(uv: vec2<f32>, texel: vec2<f32>, strength: f32) -> vec3<f32> {
    let center = sample_off(uv, vec2<f32>(0.0, 0.0), texel);
    let lc = luma(center);
    let sigma_s2 = 2.0 * 1.6 * 1.6;
    let sigma_r = mix(0.025, 0.22, strength);
    let inv_r2 = 1.0 / max(2.0 * sigma_r * sigma_r, 1e-5);

    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var dy: i32 = -2; dy <= 2; dy = dy + 1) {
        for (var dx: i32 = -2; dx <= 2; dx = dx + 1) {
            let off = vec2<f32>(f32(dx), f32(dy));
            let c = sample_off(uv, off, texel);
            let dl = luma(c) - lc;
            let dc = c - center;
            let dist2 = dot(off, off);
            let range2 = dl * dl + dot(dc, dc) * 0.25;
            let w = exp(-dist2 / sigma_s2 - range2 * inv_r2);
            sum += c * w;
            wsum += w;
        }
    }
    return sum / max(wsum, 1e-5);
}

// 2. Non-Local Means (3x3 search window, 3x3 patch L2 similarity)
fn denoise_nlmeans(uv: vec2<f32>, texel: vec2<f32>, strength: f32) -> vec3<f32> {
    let h = mix(0.02, 0.16, strength);
    let inv_h2 = 1.0 / max(h * h * 9.0, 1e-5);

    let p00 = sample_off(uv, vec2<f32>(-1.0, -1.0), texel);
    let p01 = sample_off(uv, vec2<f32>( 0.0, -1.0), texel);
    let p02 = sample_off(uv, vec2<f32>( 1.0, -1.0), texel);
    let p10 = sample_off(uv, vec2<f32>(-1.0,  0.0), texel);
    let p11 = sample_off(uv, vec2<f32>( 0.0,  0.0), texel);
    let p12 = sample_off(uv, vec2<f32>( 1.0,  0.0), texel);
    let p20 = sample_off(uv, vec2<f32>(-1.0,  1.0), texel);
    let p21 = sample_off(uv, vec2<f32>( 0.0,  1.0), texel);
    let p22 = sample_off(uv, vec2<f32>( 1.0,  1.0), texel);

    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var sy: i32 = -1; sy <= 1; sy = sy + 1) {
        for (var sx: i32 = -1; sx <= 1; sx = sx + 1) {
            let s_off = vec2<f32>(f32(sx) * 1.5, f32(sy) * 1.5);
            let center_s = sample_off(uv, s_off, texel);
            let q00 = sample_off(uv, s_off + vec2<f32>(-1.0, -1.0), texel) - p00;
            let q01 = sample_off(uv, s_off + vec2<f32>( 0.0, -1.0), texel) - p01;
            let q02 = sample_off(uv, s_off + vec2<f32>( 1.0, -1.0), texel) - p02;
            let q10 = sample_off(uv, s_off + vec2<f32>(-1.0,  0.0), texel) - p10;
            let q11 = center_s - p11;
            let q12 = sample_off(uv, s_off + vec2<f32>( 1.0,  0.0), texel) - p12;
            let q20 = sample_off(uv, s_off + vec2<f32>(-1.0,  1.0), texel) - p20;
            let q21 = sample_off(uv, s_off + vec2<f32>( 0.0,  1.0), texel) - p21;
            let q22 = sample_off(uv, s_off + vec2<f32>( 1.0,  1.0), texel) - p22;
            let d2 = dot(q00, q00) + dot(q01, q01) + dot(q02, q02)
                   + dot(q10, q10) + dot(q11, q11) + dot(q12, q12)
                   + dot(q20, q20) + dot(q21, q21) + dot(q22, q22);
            let w = exp(-d2 * inv_h2);
            sum += center_s * w;
            wsum += w;
        }
    }
    return sum / max(wsum, 1e-5);
}

fn b3_weight(i: i32) -> f32 {
    if i == 0 || i == 4 { return 0.0625; }
    if i == 1 || i == 3 { return 0.25; }
    return 0.375;
}

// 3. Edge-Avoiding À-Trous Wavelet Filter (B3-spline 5x5 sparse kernel)
fn denoise_atrous(uv: vec2<f32>, texel: vec2<f32>, strength: f32) -> vec3<f32> {
    let center = sample_off(uv, vec2<f32>(0.0, 0.0), texel);
    let phi = mix(0.002, 0.06, strength * strength);
    let step_w = 2.0;

    var sum = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var j: i32 = 0; j < 5; j = j + 1) {
        let kj = b3_weight(j);
        let dy = f32(j - 2) * step_w;
        for (var i: i32 = 0; i < 5; i = i + 1) {
            let ki = b3_weight(i);
            let dx = f32(i - 2) * step_w;
            let c = sample_off(uv, vec2<f32>(dx, dy), texel);
            let diff = c - center;
            let dist2 = dot(diff, diff);
            let edge_w = exp(-dist2 / max(phi, 1e-5));
            let w = ki * kj * edge_w;
            sum += c * w;
            wsum += w;
        }
    }
    return sum / max(wsum, 1e-5);
}

fn cswap(a: ptr<function, vec4<f32>>, b: ptr<function, vec4<f32>>) {
    if (*b).w < (*a).w {
        let t = *a;
        *a = *b;
        *b = t;
    }
}

// 4. 3x3 Luminance-Ordered Median Filter (9-tap constant-index sorting network)
fn denoise_median(uv: vec2<f32>, texel: vec2<f32>, strength: f32) -> vec3<f32> {
    let c0 = sample_off(uv, vec2<f32>(-1.0, -1.0), texel);
    let c1 = sample_off(uv, vec2<f32>( 0.0, -1.0), texel);
    let c2 = sample_off(uv, vec2<f32>( 1.0, -1.0), texel);
    let c3 = sample_off(uv, vec2<f32>(-1.0,  0.0), texel);
    let c4 = sample_off(uv, vec2<f32>( 0.0,  0.0), texel);
    let c5 = sample_off(uv, vec2<f32>( 1.0,  0.0), texel);
    let c6 = sample_off(uv, vec2<f32>(-1.0,  1.0), texel);
    let c7 = sample_off(uv, vec2<f32>( 0.0,  1.0), texel);
    let c8 = sample_off(uv, vec2<f32>( 1.0,  1.0), texel);

    var v0 = vec4<f32>(c0, luma(c0));
    var v1 = vec4<f32>(c1, luma(c1));
    var v2 = vec4<f32>(c2, luma(c2));
    var v3 = vec4<f32>(c3, luma(c3));
    var v4 = vec4<f32>(c4, luma(c4));
    var v5 = vec4<f32>(c5, luma(c5));
    var v6 = vec4<f32>(c6, luma(c6));
    var v7 = vec4<f32>(c7, luma(c7));
    var v8 = vec4<f32>(c8, luma(c8));

    // Standard 9-element median sorting network (19 compare-exchange ops)
    cswap(&v1, &v2); cswap(&v4, &v5); cswap(&v7, &v8);
    cswap(&v0, &v1); cswap(&v3, &v4); cswap(&v6, &v7);
    cswap(&v1, &v2); cswap(&v4, &v5); cswap(&v7, &v8);
    cswap(&v0, &v3); cswap(&v3, &v6); cswap(&v0, &v3);
    cswap(&v1, &v4); cswap(&v4, &v7); cswap(&v1, &v4);
    cswap(&v2, &v5); cswap(&v5, &v8); cswap(&v2, &v5);
    cswap(&v1, &v3); cswap(&v5, &v7);
    cswap(&v2, &v6); cswap(&v4, &v6); cswap(&v2, &v4);
    cswap(&v2, &v3); cswap(&v5, &v6);
    cswap(&v3, &v4); cswap(&v4, &v5);

    return mix(c4, v4.rgb, clamp(strength, 0.0, 1.0));
}

// 5. Smart Compression Deblock + Chroma-Artifact Removal (targets H.264/HEVC 8x8 blocks & color banding)
fn rgb_to_ycbcr(c: vec3<f32>) -> vec3<f32> {
    let y  = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let cb = (c.b - y) / 1.8556;
    let cr = (c.r - y) / 1.5748;
    return vec3<f32>(y, cb, cr);
}

fn ycbcr_to_rgb(ycc: vec3<f32>) -> vec3<f32> {
    let y = ycc.x;
    let cb = ycc.y;
    let cr = ycc.z;
    let r = y + 1.5748 * cr;
    let b = y + 1.8556 * cb;
    let g = (y - 0.2126 * r - 0.0722 * b) / 0.7152;
    return clamp(vec3<f32>(r, g, b), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn deblock_chroma_clean(uv: vec2<f32>, texel: vec2<f32>, strength: f32) -> vec3<f32> {
    let center_rgb = sample_off(uv, vec2<f32>(0.0, 0.0), texel);
    let c_ycc = rgb_to_ycbcr(center_rgb);

    // Detect proximity to 8x8 macroblock edges to boost cross-seam smoothing
    let px = uv * u.src_size;
    let mod8 = px - floor(px / 8.0) * 8.0;
    let on_seam_x = (mod8.x < 1.5 || mod8.x > 6.5);
    let on_seam_y = (mod8.y < 1.5 || mod8.y > 6.5);
    let seam_boost = select(1.0, 1.55, on_seam_x || on_seam_y);

    // Separate luma & chroma range thresholds:
    // Luma keeps real textures sharp; Chroma has wider tolerance to erase 4:2:0 color blocks!
    let sigma_y = mix(0.018, 0.065, strength) * seam_boost;
    let sigma_c = mix(0.045, 0.140, strength);
    let inv_y2 = 1.0 / max(2.0 * sigma_y * sigma_y, 1e-5);
    let inv_c2 = 1.0 / max(2.0 * sigma_c * sigma_c, 1e-5);
    let inv_s2 = 1.0 / (2.0 * 2.1 * 2.1);

    var sum_y = 0.0;
    var wsum_y = 0.0;
    var sum_cbcr = vec2<f32>(0.0);
    var wsum_c = 0.0;

    // 5x5 sparse-plus-dense tap pattern for fast real-time deblocking + debanding
    for (var dy: i32 = -2; dy <= 2; dy = dy + 1) {
        for (var dx: i32 = -2; dx <= 2; dx = dx + 1) {
            // Skip far corners to keep 21-tap budget fast
            if abs(dx) == 2 && abs(dy) == 2 {
                continue;
            }
            let off = vec2<f32>(f32(dx), f32(dy));
            // Use 1.5x stride on outer ring to bridge 8px block plateaus
            let stride = select(1.0, 1.5, abs(dx) == 2 || abs(dy) == 2);
            let s_rgb = sample_off(uv, off * stride, texel);
            let s_ycc = rgb_to_ycbcr(s_rgb);

            let dy_val = s_ycc.x - c_ycc.x;
            let dc_val = s_ycc.yz - c_ycc.yz;
            let dist2 = dot(off * stride, off * stride);

            let ws = exp(-dist2 * inv_s2);
            let wy = ws * exp(-(dy_val * dy_val) * inv_y2);
            // Chroma weight is guided by both luma edge-stopping (don't bleed across object edges)
            // and wider chroma range tolerance (smooth out 4:2:0 color blocks in flat areas)
            let wc = ws * exp(-(dy_val * dy_val) * (inv_y2 * 0.45) - dot(dc_val, dc_val) * inv_c2);

            sum_y += s_ycc.x * wy;
            wsum_y += wy;
            sum_cbcr += s_ycc.yz * wc;
            wsum_c += wc;
        }
    }

    let clean_y = sum_y / max(wsum_y, 1e-5);
    let clean_cbcr = sum_cbcr / max(wsum_c, 1e-5);
    return ycbcr_to_rgb(vec3<f32>(clean_y, clean_cbcr.x, clean_cbcr.y));
}

fn run_denoise(uv: vec2<f32>) -> vec3<f32> {
    let texel = 1.0 / max(u.src_size, vec2<f32>(1.0));
    let s = clamp(u.strength, 0.0, 1.0);
    if s <= 0.001 {
        return textureSample(u_tex, u_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
    }
    if u.mode == 1u {
        return denoise_bilateral(uv, texel, s);
    } else if u.mode == 2u {
        return denoise_nlmeans(uv, texel, s);
    } else if u.mode == 3u {
        return denoise_atrous(uv, texel, s);
    } else if u.mode == 4u {
        return denoise_median(uv, texel, s);
    } else if u.mode == 5u {
        return deblock_chroma_clean(uv, texel, s);
    }
    return textureSample(u_tex, u_sampler, clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))).rgb;
}

@fragment
fn fs_denoise(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(clamp(run_denoise(in.uv), vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

@fragment
fn fs_denoise_present(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(clamp(run_denoise(in.uv), vec3<f32>(0.0), vec3<f32>(1.0)), u.alpha);
}
