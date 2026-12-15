//! Shared embedded QOI artwork, seamless painterly terrain textures, and sprite blitters.
//! Every asset decodes lazily once into RAM and keeps the binary fully self-contained.

use std::sync::LazyLock;
use tiny_skia::Pixmap;

pub(crate) struct RgbaImage {
    pub width: usize,
    pub height: usize,
    /// Premultiplied RGBA pixels (`width * height * 4`).
    pub rgba: Vec<u8>,
}

pub(crate) struct RawImage {
    pub width: usize,
    pub height: usize,
    /// Straight (un-premultiplied) RGBA pixels (`width * height * 4`).
    pub rgba: Vec<u8>,
    /// Lowest opaque pixel row (`alpha > 28`) per column, or `0` if fully transparent.
    /// Precomputed once at decode time for pixel-exact grounded contact & silhouette shadows.
    pub bottom_y: Vec<u16>,
}

pub(crate) struct Texture {
    pub width: usize,
    pub height: usize,
    w_mask: usize,
    h_mask: usize,
    pow2: bool,
    /// Packed RGB pixels (`width * height * 3`) for fast periodic world sampling.
    pub rgb: Vec<u8>,
    pub mean: [f32; 3],
}

impl RgbaImage {
    pub(crate) fn qoi(bytes: &[u8]) -> Self {
        let (width, height, rgba) = decode_qoi(bytes, true);
        Self { width, height, rgba }
    }
}

impl RawImage {
    pub(crate) fn qoi(bytes: &[u8]) -> Self {
        let (width, height, rgba) = decode_qoi(bytes, false);
        let mut bottom_y = vec![0u16; width];
        for x in 0..width {
            for y in (0..height).rev() {
                if rgba[(y * width + x) * 4 + 3] > 28 {
                    bottom_y[x] = y as u16;
                    break;
                }
            }
        }
        Self { width, height, rgba, bottom_y }
    }
}

impl Texture {
    pub(crate) fn qoi(bytes: &[u8]) -> Self {
        let (width, height, rgba) = decode_qoi(bytes, false);
        let mut rgb = Vec::with_capacity(width * height * 3);
        let mut sum = [0u64; 3];
        for px in rgba.chunks_exact(4) {
            rgb.push(px[0]);
            rgb.push(px[1]);
            rgb.push(px[2]);
            sum[0] += u64::from(px[0]);
            sum[1] += u64::from(px[1]);
            sum[2] += u64::from(px[2]);
        }
        let n = (width * height).max(1) as f32;
        let mean = [sum[0] as f32 / n, sum[1] as f32 / n, sum[2] as f32 / n];
        let pow2 = width.is_power_of_two() && height.is_power_of_two();
        Self {
            width,
            height,
            w_mask: width.wrapping_sub(1),
            h_mask: height.wrapping_sub(1),
            pow2,
            rgb,
            mean,
        }
    }

    /// Periodic bilinear RGB sample in texture pixel coordinates `(u, v)`.
    #[inline]
    pub(crate) fn sample_f32(&self, u: f32, v: f32) -> [f32; 3] {
        let (w, h) = (self.width as i32, self.height as i32);
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let fx = u - x0 as f32;
        let fy = v - y0 as f32;
        let ix0 = x0.rem_euclid(w) as usize;
        let iy0 = y0.rem_euclid(h) as usize;
        let ix1 = (ix0 + 1) % self.width;
        let iy1 = (iy0 + 1) % self.height;
        let at = |x: usize, y: usize| {
            let i = (y * self.width + x) * 3;
            [
                f32::from(self.rgb[i]),
                f32::from(self.rgb[i + 1]),
                f32::from(self.rgb[i + 2]),
            ]
        };
        let a = at(ix0, iy0);
        let b = at(ix1, iy0);
        let c = at(ix0, iy1);
        let d = at(ix1, iy1);
        let mut out = [0.0; 3];
        for ch in 0..3 {
            let top = a[ch] + (b[ch] - a[ch]) * fx;
            let bot = c[ch] + (d[ch] - c[ch]) * fx;
            out[ch] = top + (bot - top) * fy;
        }
        out
    }

    /// Fast periodic nearest sample as `[u8; 3]`.
    #[inline]
    pub(crate) fn sample_u8(&self, x: i32, y: i32) -> [u8; 3] {
        let (ix, iy) = if self.pow2 {
            ((x as usize) & self.w_mask, (y as usize) & self.h_mask)
        } else {
            (
                x.rem_euclid(self.width as i32) as usize,
                y.rem_euclid(self.height as i32) as usize,
            )
        };
        let i = (iy * self.width + ix) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// Zero-mean painterly detail offset `sample(u, v) - mean`, ideal for
    /// modulating seasonal or elevation-shaded surfaces without shifting hue.
    #[inline]
    pub(crate) fn detail(&self, u: f32, v: f32) -> [f32; 3] {
        let s = self.sample_f32(u, v);
        [s[0] - self.mean[0], s[1] - self.mean[1], s[2] - self.mean[2]]
    }
}

/// Decode a QOI byte slice into either premultiplied or straight RGBA.
pub(crate) fn decode_qoi(bytes: &[u8], premul: bool) -> (usize, usize, Vec<u8>) {
    fn take<const N: usize>(input: &mut &[u8]) -> [u8; N] {
        let (bytes, rest) = input.split_at(N);
        *input = rest;
        bytes.try_into().unwrap()
    }
    let mut input = bytes.strip_prefix(b"qoif").expect("valid QOI header");
    let width = u32::from_be_bytes(take(&mut input)) as usize;
    let height = u32::from_be_bytes(take(&mut input)) as usize;
    let _format = take::<2>(&mut input);
    let mut rgba = Vec::with_capacity(width * height * 4);
    let mut cache = [[0u8; 4]; 64];
    let mut pixel = [0u8, 0, 0, 255];
    while rgba.len() < width * height * 4 {
        let [byte] = take(&mut input);
        let mut count = 1usize;
        match byte {
            0xfe => pixel[..3].copy_from_slice(&take::<3>(&mut input)),
            0xff => pixel = take(&mut input),
            0x00..=0x3f => pixel = cache[byte as usize],
            0x40..=0x7f => {
                for (c, shift) in pixel[..3].iter_mut().zip([4, 2, 0]) {
                    *c = c.wrapping_add((byte >> shift & 3).wrapping_sub(2));
                }
            }
            0x80..=0xbf => {
                let [diff] = take(&mut input);
                let g = (byte & 63).wrapping_sub(32);
                pixel[0] = pixel[0].wrapping_add(g).wrapping_add((diff >> 4).wrapping_sub(8));
                pixel[1] = pixel[1].wrapping_add(g);
                pixel[2] = pixel[2].wrapping_add(g).wrapping_add((diff & 15).wrapping_sub(8));
            }
            _ => count += (byte & 63) as usize,
        }
        let [r, g, b, a] = pixel.map(usize::from);
        cache[(r * 3 + g * 5 + b * 7 + a * 11) % 64] = pixel;
        let mut sample = pixel;
        if premul && a < 255 {
            for c in &mut sample[..3] {
                *c = ((usize::from(*c) * a + 127) / 255) as u8;
            }
        }
        for _ in 0..count {
            rgba.extend_from_slice(&sample);
        }
    }
    assert_eq!(rgba.len(), width * height * 4);
    assert_eq!(input, b"\0\0\0\0\0\0\0\x01");
    (width, height, rgba)
}

/// Composite a straight-RGBA sprite into a premultiplied `tiny_skia::Pixmap`
/// using bilinear sampling, centered horizontally at `cx` with bottom at `foot_y`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_sprite(
    dst: &mut Pixmap,
    src: &RawImage,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
) {
    if dest_w <= 1.0 || dest_h <= 1.0 {
        return;
    }
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let x0 = (cx - dest_w * 0.5).floor() as i32;
    let y0 = (foot_y - dest_h).floor() as i32;
    let x1 = (cx + dest_w * 0.5).ceil() as i32;
    let y1 = foot_y.ceil() as i32;
    let cx0 = x0.max(0);
    let cy0 = y0.max(0);
    let cx1 = x1.min(dw);
    let cy1 = y1.min(dh);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let inv_w = src.width as f32 / dest_w;
    let inv_h = src.height as f32 / dest_h;
    let sw = src.width;
    let sh = src.height;
    let data = dst.data_mut();
    let pitch = dw as usize;

    for py in cy0..cy1 {
        let sv = ((py as f32 + 0.5) - (foot_y - dest_h)) * inv_h - 0.5;
        let iy0 = (sv.floor() as i32).clamp(0, sh as i32 - 1) as usize;
        let iy1 = (iy0 + 1).min(sh - 1);
        let fy = (sv - sv.floor()).clamp(0.0, 1.0);
        let row_dst = py as usize * pitch;
        for px in cx0..cx1 {
            let mut su = ((px as f32 + 0.5) - (cx - dest_w * 0.5)) * inv_w - 0.5;
            if flip_x {
                su = (sw as f32 - 1.0) - su;
            }
            let ix0 = (su.floor() as i32).clamp(0, sw as i32 - 1) as usize;
            let ix1 = (ix0 + 1).min(sw - 1);
            let fx = (su - su.floor()).clamp(0.0, 1.0);

            let p00 = (iy0 * sw + ix0) * 4;
            let p10 = (iy0 * sw + ix1) * 4;
            let p01 = (iy1 * sw + ix0) * 4;
            let p11 = (iy1 * sw + ix1) * 4;
            let s = &src.rgba;
            let bilerp = |ch: usize| {
                let top = f32::from(s[p00 + ch]) + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                let bot = f32::from(s[p01 + ch]) + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let a = bilerp(3);
            if a < 1.0 {
                continue;
            }
            let mut r = bilerp(0) * tint[0];
            let mut g = bilerp(1) * tint[1];
            let mut b = bilerp(2) * tint[2];
            if snow > 0.0 {
                // Soft winter frost dusting on upper sunlit pixels
                let upper = (1.0 - (sv / sh as f32).clamp(0.0, 1.0)).powf(1.5);
                let luma = (r * 0.3 + g * 0.59 + b * 0.11) / 255.0;
                let frost = (snow * upper * (0.35 + 0.65 * luma)).clamp(0.0, 0.72);
                r = r + (226.0 - r) * frost;
                g = g + (235.0 - g) * frost;
                b = b + (234.0 - b) * frost;
            }
            let sa = a.round().clamp(0.0, 255.0) as u8;
            let af = f32::from(sa) * (1.0 / 255.0);
            let sr = (r.clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sg = (g.clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let sb = (b.clamp(0.0, 255.0) * af).floor().min(f32::from(sa)) as u8;
            let di = (row_dst + px as usize) * 4;
            if sa == 255 {
                data[di..di + 4].copy_from_slice(&[sr, sg, sb, 255]);
            } else {
                let inv = 255 - u16::from(sa);
                let na = sa.saturating_add(((u16::from(data[di + 3]) * inv + 127) / 255) as u8);
                data[di] = sr.saturating_add(((u16::from(data[di]) * inv + 127) / 255) as u8).min(na);
                data[di + 1] = sg.saturating_add(((u16::from(data[di + 1]) * inv + 127) / 255) as u8).min(na);
                data[di + 2] = sb.saturating_add(((u16::from(data[di + 2]) * inv + 127) / 255) as u8).min(na);
                data[di + 3] = na;
            }
        }
    }
}

/// Stamp a single cell `[cell_x .. cell_x + cell_w]` from a horizontal sprite atlas
/// into a premultiplied `tiny_skia::Pixmap`, centered at `cx` with foot at `foot_y`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_cell(
    dst: &mut Pixmap,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    stamp_atlas_cell_clipped(
        dst,
        src,
        cell_x,
        cell_w,
        cx,
        foot_y,
        dest_w,
        dest_h,
        tint,
        snow,
        flip_x,
        (0, 0, dw, dh),
    );
}

#[inline(always)]
fn fast_floor(x: f32) -> i32 {
    let i = x as i32;
    i - i32::from(x < i as f32)
}

/// Parameters for an isometric ground-projected silhouette cast shadow + contour contact AO.
#[derive(Clone, Copy)]
pub(crate) struct ShadowSpec {
    /// Horizontal shadow projection per unit height (`+x` = East).
    pub shear_x: f32,
    /// Vertical shadow squash per unit height (`-y` = North-East along ground plane).
    pub squash_y: f32,
    /// Isometric foundation rise from front center to side corners (0.0 for trees/poles, ~0.22 for buildings).
    pub iso_slope: f32,
    /// Peak cast shadow opacity (`0..=255`).
    pub alpha: u8,
    /// Contour-hugging ground-contact AO opacity (`0..=255`).
    pub contact_alpha: u8,
    /// Soft vertical feather radius in physical pixels for ground-contact AO.
    pub contact_px: f32,
    /// Shadow tint RGB (e.g. warm olive-charcoal on grass, cool slate-blue on snow).
    pub rgb: [u8; 3],
}

impl ShadowSpec {
    /// Compute the exact screen bounding box `(x0, y0, x1, y1)` touched by this shadow.
    #[inline]
    pub(crate) fn bounds(&self, cx: f32, foot_y: f32, dest_w: f32, dest_h: f32) -> (f32, f32, f32, f32) {
        let half_w = dest_w * 0.5;
        let x0 = cx - half_w - 2.0;
        let x1 = cx + half_w + dest_h * self.shear_x + 2.0;
        let y0 = foot_y - dest_h * self.squash_y - half_w * self.iso_slope - 2.0;
        let y1 = foot_y + self.contact_px + 2.0;
        (x0, y0, x1, y1)
    }
}

/// Stamp an isometric silhouette cast shadow + contour-hugging ground contact AO
/// into a `tiny_skia::Pixmap` (for cached unit/livestock sprites).
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_shadow(
    dst: &mut Pixmap,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    flip_x: bool,
    spec: ShadowSpec,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    stamp_atlas_shadow_band_rgba(
        dst.data_mut(),
        dw as usize,
        0,
        dh,
        src,
        cell_x,
        cell_w,
        cx,
        foot_y,
        dest_w,
        dest_h,
        flip_x,
        spec,
        (0, 0, dw, dh),
        false,
    );
}

/// Stamp a true silhouette-projected directional cast shadow + tight contour-matched
/// ground contact ambient occlusion into a horizontal RGBA row band `y in [y_offset .. y_offset + band_h)`.
///
/// When `opaque_dst` is true (campaign terrain Pixmap), blends directly over opaque pixels
/// with fast multiply-tint. When false (transparent sprite Pixmap), writes premultiplied RGBA
/// so the sprite can later be alpha-composited onto the canvas.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_shadow_band_rgba(
    data: &mut [u8],
    pitch: usize,
    y_offset: i32,
    band_h: i32,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    flip_x: bool,
    spec: ShadowSpec,
    clip: (i32, i32, i32, i32),
    opaque_dst: bool,
) {
    if (spec.alpha == 0 && spec.contact_alpha == 0)
        || dest_w <= 1.0
        || dest_h <= 1.0
        || cell_w == 0
        || cell_x + cell_w > src.width
    {
        return;
    }
    let dw = pitch as i32;
    let sw = src.width;
    let sh = src.height;
    let inv_w = cell_w as f32 / dest_w;
    let inv_h = sh as f32 / dest_h;
    let scale_y = dest_h / sh as f32;
    let y_origin = foot_y - dest_h;
    let x_origin = cx - dest_w * 0.5;
    let s = &src.rgba;

    // Find this cell's lowest opaque row so the shadow touches the exact sprite base with zero gap!
    let mut cell_max_y = 0u16;
    for &by in &src.bottom_y[cell_x..cell_x + cell_w] {
        if by > cell_max_y {
            cell_max_y = by;
        }
    }
    if cell_max_y == 0 {
        return;
    }
    let front_gy = y_origin + (f32::from(cell_max_y) + 0.5) * scale_y;
    let sr_tint = u16::from(spec.rgb[0]);
    let sg_tint = u16::from(spec.rgb[1]);
    let sb_tint = u16::from(spec.rgb[2]);

    // Helper: blend shadow opacity `sa` (0..=255) into destination pixel `di`.
    let blend_px = |data: &mut [u8], di: usize, sa: u16| {
        if sa == 0 {
            return;
        }
        if opaque_dst {
            let inv = 255 - sa;
            data[di] = ((sr_tint * sa + u16::from(data[di]) * inv + 127) / 255) as u8;
            data[di + 1] = ((sg_tint * sa + u16::from(data[di + 1]) * inv + 127) / 255) as u8;
            data[di + 2] = ((sb_tint * sa + u16::from(data[di + 2]) * inv + 127) / 255) as u8;
        } else {
            let sa_u = sa.min(255) as u8;
            let pr = ((sr_tint * sa + 127) / 255) as u8;
            let pg = ((sg_tint * sa + 127) / 255) as u8;
            let pb = ((sb_tint * sa + 127) / 255) as u8;
            let inv = 255 - u16::from(sa_u);
            let na = sa_u.saturating_add(((u16::from(data[di + 3]) * inv + 127) / 255) as u8);
            data[di] = pr.saturating_add(((u16::from(data[di]) * inv + 127) / 255) as u8).min(na);
            data[di + 1] = pg.saturating_add(((u16::from(data[di + 1]) * inv + 127) / 255) as u8).min(na);
            data[di + 2] = pb.saturating_add(((u16::from(data[di + 2]) * inv + 127) / 255) as u8).min(na);
            data[di + 3] = na;
        }
    };

    // -----------------------------------------------------------------------
    // 1. Directional Isometric Silhouette Cast Shadow (exact 2-branch inverse!)
    // -----------------------------------------------------------------------
    if spec.alpha > 0 && spec.squash_y > 0.05 {
        let half_w = dest_w * 0.5;
        let max_v = dest_h * 0.96;
        let sx0 = fast_floor(cx - half_w).max(clip.0).max(0);
        let sx1 = (fast_floor(cx + half_w + max_v * spec.shear_x) + 1).min(clip.2).min(dw);
        let sy0 = fast_floor(front_gy - max_v * spec.squash_y - half_w * spec.iso_slope)
            .max(clip.1)
            .max(y_offset);
        let sy1 = (fast_floor(front_gy) + 1).min(clip.3).min(y_offset + band_h);

        let det_pos = (spec.squash_y - spec.shear_x * spec.iso_slope).max(0.05);
        let inv_det_pos = 1.0 / det_pos;
        let inv_det_neg = 1.0 / (spec.squash_y + spec.shear_x * spec.iso_slope);
        let inv_squash = 1.0 / spec.squash_y;
        let inv_dest_h = 1.0 / dest_h;
        let max_a = f32::from(spec.alpha);
        let cw_i = cell_w as i32;
        let sh_i = sh as i32;

        if sx0 < sx1 && sy0 < sy1 {
            for py in sy0..sy1 {
                let dy = front_gy - (py as f32 + 0.5);
                if dy < 0.0 {
                    continue;
                }
                let row_dst = (py - y_offset) as usize * pitch;
                for px in sx0..sx1 {
                    let dx = (px as f32 + 0.5) - cx;
                    let (u_rel, v_above, base_y_u) = if dx * spec.squash_y >= dy * spec.shear_x {
                        let u = (dx * spec.squash_y - dy * spec.shear_x) * inv_det_pos;
                        let by = front_gy - u * spec.iso_slope;
                        (u, (by - (py as f32 + 0.5)) * inv_squash, by)
                    } else {
                        let u = (dx * spec.squash_y - dy * spec.shear_x) * inv_det_neg;
                        let by = front_gy + u * spec.iso_slope;
                        (u, (by - (py as f32 + 0.5)) * inv_squash, by)
                    };
                    if v_above < 0.0 || u_rel < -half_w || u_rel > half_w {
                        continue;
                    }
                    let src_py = base_y_u - v_above;
                    let sv = (src_py - y_origin) * inv_h;
                    let iy = fast_floor(sv);
                    if iy < 0 || iy >= sh_i {
                        continue;
                    }
                    let mut su = (u_rel + half_w) * inv_w;
                    if flip_x {
                        su = (cell_w as f32 - 1.0) - su;
                    }
                    let lx = fast_floor(su);
                    if lx < 0 || lx >= cw_i {
                        continue;
                    }
                    // 2-tap vertical anti-alias of the sprite's silhouette alpha for soft shadow edges
                    let a0 = s[(iy as usize * sw + cell_x + lx as usize) * 4 + 3];
                    let iy2 = (iy as usize + 1).min(sh - 1);
                    let a1 = s[(iy2 * sw + cell_x + lx as usize) * 4 + 3];
                    let a_avg = (u16::from(a0) + u16::from(a1)) >> 1;
                    if a_avg < 12 {
                        continue;
                    }
                    // Slightly soften shadow opacity with height so tips diffuse naturally
                    let h_frac = (v_above * inv_dest_h).clamp(0.0, 1.0);
                    let fade = 1.0 - 0.36 * h_frac;
                    let sa = ((max_a * fade * f32::from(a_avg)) * (1.0 / 255.0)) as u16;
                    blend_px(data, (row_dst + px as usize) * 4, sa);
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // 2. Contour-Matched Ground Contact AO (hugs actual wall/rock/trunk base!)
    // -----------------------------------------------------------------------
    if spec.contact_alpha > 0 && spec.contact_px >= 1.0 {
        let ax0 = fast_floor(x_origin).max(clip.0).max(0);
        let ax1 = (fast_floor(x_origin + dest_w) + 1).min(clip.2).min(dw);
        // Only apply ground contact AO to columns that actually reach the ground plane
        // (prevents overhanging tree branches or eaves from getting contact AO in mid-air).
        let max_ground_rise = if spec.iso_slope > 0.10 {
            (sh as f32 * 0.28) as u16
        } else {
            (sh as f32 * 0.14) as u16
        };
        let min_grounded_y = cell_max_y.saturating_sub(max_ground_rise);
        let inv_r = 1.0 / spec.contact_px;
        let max_ca = f32::from(spec.contact_alpha);

        for px in ax0..ax1 {
            let mut su = ((px as f32 + 0.5) - x_origin) * inv_w;
            if flip_x {
                su = (cell_w as f32 - 1.0) - su;
            }
            let lx = fast_floor(su);
            if lx < 0 || lx >= cell_w as i32 {
                continue;
            }
            let by = src.bottom_y[cell_x + lx as usize];
            if by < min_grounded_y {
                continue;
            }
            let gy = y_origin + (f32::from(by) + 0.5) * scale_y;
            let py0 = fast_floor(gy - 1.0).max(clip.1).max(y_offset);
            let py1 = (fast_floor(gy + spec.contact_px) + 1).min(clip.3).min(y_offset + band_h);
            for py in py0..py1 {
                let d = ((py as f32 + 0.5) - gy).max(0.0) * inv_r;
                if d >= 1.0 {
                    continue;
                }
                let fall = (1.0 - d) * (1.0 - d);
                let sa = (max_ca * fall) as u16;
                let di = ((py - y_offset) as usize * pitch + px as usize) * 4;
                blend_px(data, di, sa);
            }
        }
    }
}

/// Stamp a single cell `[cell_x .. cell_x + cell_w]` from a horizontal sprite atlas
/// into a premultiplied `tiny_skia::Pixmap`, clipped strictly to `(clip_x0, clip_y0, clip_x1, clip_y1)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_cell_clipped(
    dst: &mut Pixmap,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
    clip: (i32, i32, i32, i32),
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    stamp_atlas_cell_band_rgba(
        dst.data_mut(),
        dw as usize,
        0,
        dh,
        src,
        cell_x,
        cell_w,
        cx,
        foot_y,
        dest_w,
        dest_h,
        tint,
        snow,
        flip_x,
        clip,
    );
}

/// Stamp a single atlas cell into a horizontal row band `y in [y_offset .. y_offset + band_h)`
/// of a premultiplied RGBA buffer with stride `pitch` pixels, clipped strictly to `clip`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_cell_band_rgba(
    data: &mut [u8],
    pitch: usize,
    y_offset: i32,
    band_h: i32,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
    clip: (i32, i32, i32, i32),
) {
    if dest_w <= 1.0 || dest_h <= 1.0 || cell_w == 0 || cell_x + cell_w > src.width {
        return;
    }
    let dw = pitch as i32;
    let x0 = fast_floor(cx - dest_w * 0.5);
    let y0 = fast_floor(foot_y - dest_h);
    let x1 = fast_floor(cx + dest_w * 0.5) + 1;
    let y1 = fast_floor(foot_y) + 1;
    let cx0 = x0.max(clip.0).max(0);
    let cy0 = y0.max(clip.1).max(y_offset);
    let cx1 = x1.min(clip.2).min(dw);
    let cy1 = y1.min(clip.3).min(y_offset + band_h);
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let inv_w = cell_w as f32 / dest_w;
    let inv_h = src.height as f32 / dest_h;
    let sw = src.width;
    let sh = src.height;
    let s = &src.rgba;
    let x_origin = cx - dest_w * 0.5;
    let y_origin = foot_y - dest_h;
    let su_step = if flip_x { -inv_w } else { inv_w };
    let su_start_raw = ((cx0 as f32 + 0.5) - x_origin) * inv_w - 0.5;
    let su_start = if flip_x { (cell_w as f32 - 1.0) - su_start_raw } else { su_start_raw };
    let max_lx = cell_w as i32 - 1;
    let max_ly = sh as i32 - 1;
    let tint_r = (tint[0] * 256.0) as u32;
    let tint_g = (tint[1] * 256.0) as u32;
    let tint_b = (tint[2] * 256.0) as u32;
    let has_snow = snow > 0.0;

    for py in cy0..cy1 {
        let sv = ((py as f32 + 0.5) - y_origin) * inv_h - 0.5;
        let iy0_i = fast_floor(sv);
        let fy_q = ((sv - iy0_i as f32).clamp(0.0, 1.0) * 256.0) as u32;
        let ify_q = 256 - fy_q;
        let iy0 = iy0_i.clamp(0, max_ly) as usize;
        let iy1 = (iy0 + 1).min(sh - 1);
        let row0 = iy0 * sw + cell_x;
        let row1 = iy1 * sw + cell_x;
        let row_dst = (py - y_offset) as usize * pitch;
        let snow_upper = if has_snow {
            snow * (1.0 - (sv / sh as f32).clamp(0.0, 1.0)).powf(1.45)
        } else {
            0.0
        };
        let mut su = su_start;
        for px in cx0..cx1 {
            let lx0_i = fast_floor(su);
            let fx_q = ((su - lx0_i as f32).clamp(0.0, 1.0) * 256.0) as u32;
            let lx0 = lx0_i.clamp(0, max_lx) as usize;
            let lx1 = (lx0 + 1).min(cell_w - 1);
            su += su_step;

            let p00 = (row0 + lx0) * 4;
            let p10 = (row0 + lx1) * 4;
            let p01 = (row1 + lx0) * 4;
            let p11 = (row1 + lx1) * 4;

            // Quick reject transparent pixels before interpolating RGB
            let a00 = s[p00 + 3];
            let a10 = s[p10 + 3];
            let a01 = s[p01 + 3];
            let a11 = s[p11 + 3];
            if (a00 | a10 | a01 | a11) < 2 {
                continue;
            }
            let ifx_q = 256 - fx_q;
            let w00 = ifx_q * ify_q;
            let w10 = fx_q * ify_q;
            let w01 = ifx_q * fy_q;
            let w11 = fx_q * fy_q;

            let a_acc = u32::from(a00) * w00
                + u32::from(a10) * w10
                + u32::from(a01) * w01
                + u32::from(a11) * w11;
            let sa = ((a_acc + 32768) >> 16).min(255) as u8;
            if sa < 2 {
                continue;
            }

            let r_raw = (u32::from(s[p00]) * w00
                + u32::from(s[p10]) * w10
                + u32::from(s[p01]) * w01
                + u32::from(s[p11]) * w11)
                >> 16;
            let g_raw = (u32::from(s[p00 + 1]) * w00
                + u32::from(s[p10 + 1]) * w10
                + u32::from(s[p01 + 1]) * w01
                + u32::from(s[p11 + 1]) * w11)
                >> 16;
            let b_raw = (u32::from(s[p00 + 2]) * w00
                + u32::from(s[p10 + 2]) * w10
                + u32::from(s[p01 + 2]) * w01
                + u32::from(s[p11 + 2]) * w11)
                >> 16;

            let mut r = ((r_raw * tint_r) >> 8).min(255);
            let mut g = ((g_raw * tint_g) >> 8).min(255);
            let mut b = ((b_raw * tint_b) >> 8).min(255);

            if snow_upper > 0.0 {
                let luma = (r * 77 + g * 150 + b * 29) as f32 * (1.0 / 65280.0);
                let frost = ((snow_upper * (0.35 + 0.65 * luma)).clamp(0.0, 0.74) * 256.0) as u32;
                let ifrost = 256 - frost;
                r = (r * ifrost + 228 * frost) >> 8;
                g = (g * ifrost + 236 * frost) >> 8;
                b = (b * ifrost + 235 * frost) >> 8;
            }

            let di = (row_dst + px as usize) * 4;
            if sa == 255 {
                data[di] = r as u8;
                data[di + 1] = g as u8;
                data[di + 2] = b as u8;
                data[di + 3] = 255;
            } else {
                let sa_u = u32::from(sa);
                let inv = 255 - sa_u;
                let sr = ((r * sa_u) / 255).min(sa_u);
                let sg = ((g * sa_u) / 255).min(sa_u);
                let sb = ((b * sa_u) / 255).min(sa_u);
                let na = (sa_u + ((u32::from(data[di + 3]) * inv + 127) / 255)).min(255);
                data[di] = (sr + ((u32::from(data[di]) * inv + 127) / 255)).min(na) as u8;
                data[di + 1] = (sg + ((u32::from(data[di + 1]) * inv + 127) / 255)).min(na) as u8;
                data[di + 2] = (sb + ((u32::from(data[di + 2]) * inv + 127) / 255)).min(na) as u8;
                data[di + 3] = na as u8;
            }
        }
    }
}

/// Stamp an atlas cell into a column-major `[u8; 3]` band (used by `scape::woodland`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn stamp_atlas_cell_band(
    pixels: &mut [[u8; 3]],
    x0_band: i32,
    y0_band: i32,
    width_band: i32,
    stride_band: usize,
    src: &RawImage,
    cell_x: usize,
    cell_w: usize,
    cx: f32,
    foot_y: f32,
    dest_w: f32,
    dest_h: f32,
    tint: [f32; 3],
    snow: f32,
    flip_x: bool,
) {
    if dest_w <= 1.0 || dest_h <= 1.0 || cell_w == 0 || cell_x + cell_w > src.width {
        return;
    }
    let x1_band = x0_band + width_band;
    let y1_band = y0_band + stride_band as i32;
    let bx0 = ((cx - dest_w * 0.5).floor() as i32).max(x0_band);
    let by0 = ((foot_y - dest_h).floor() as i32).max(y0_band);
    let bx1 = ((cx + dest_w * 0.5).ceil() as i32).min(x1_band);
    let by1 = (foot_y.ceil() as i32).min(y1_band);
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }
    let inv_w = cell_w as f32 / dest_w;
    let inv_h = src.height as f32 / dest_h;
    let sw = src.width;
    let sh = src.height;
    let s = &src.rgba;

    for x in bx0..bx1 {
        let mut su = ((x as f32 + 0.5) - (cx - dest_w * 0.5)) * inv_w - 0.5;
        if flip_x {
            su = (cell_w as f32 - 1.0) - su;
        }
        let lx = (su.round() as i32).clamp(0, cell_w as i32 - 1) as usize;
        let col_off = (x - x0_band) as usize * stride_band;
        for y in by0..by1 {
            let sv = ((y as f32 + 0.5) - (foot_y - dest_h)) * inv_h - 0.5;
            let iy = (sv.round() as i32).clamp(0, sh as i32 - 1) as usize;
            let p = (iy * sw + cell_x + lx) * 4;
            let a = s[p + 3];
            if a < 18 {
                continue;
            }
            let mut r = f32::from(s[p]) * tint[0];
            let mut g = f32::from(s[p + 1]) * tint[1];
            let mut b = f32::from(s[p + 2]) * tint[2];
            if snow > 0.0 {
                let upper = (1.0 - (iy as f32 / sh as f32)).powf(1.5);
                let frost = (snow * upper * 0.78).clamp(0.0, 0.72);
                r += (228.0 - r) * frost;
                g += (236.0 - g) * frost;
                b += (235.0 - b) * frost;
            }
            let di = col_off + (y - y0_band) as usize;
            if a >= 245 {
                pixels[di] = [
                    r.clamp(0.0, 255.0) as u8,
                    g.clamp(0.0, 255.0) as u8,
                    b.clamp(0.0, 255.0) as u8,
                ];
            } else {
                let af = f32::from(a) * (1.0 / 255.0);
                let inv = 1.0 - af;
                let dst = pixels[di];
                pixels[di] = [
                    (r * af + f32::from(dst[0]) * inv).clamp(0.0, 255.0) as u8,
                    (g * af + f32::from(dst[1]) * inv).clamp(0.0, 255.0) as u8,
                    (b * af + f32::from(dst[2]) * inv).clamp(0.0, 255.0) as u8,
                ];
            }
        }
    }
}

/// Blit a rectangular sub-region of a `RawImage` scaled bilinearly into the 3x `Canvas` detail layer.
/// When `opaque` is true, writes opaque pixels (fast for backdrops/icons); otherwise alpha-blends.
#[allow(clippy::too_many_arguments)]
pub(crate) fn blit_region_to_canvas(
    canvas: &mut l2_view::Canvas,
    src: &RawImage,
    src_x: usize,
    src_y: usize,
    src_w: usize,
    src_h: usize,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
    opaque: bool,
) {
    use l2_view::{Clip, detail::SCALE};
    if !canvas.has_detail() || dst_w <= 0 || dst_h <= 0 || src_w == 0 || src_h == 0 {
        return;
    }
    if src_x + src_w > src.width || src_y + src_h > src.height {
        return;
    }
    let pw = (dst_w as usize) * SCALE;
    let ph = (dst_h as usize) * SCALE;
    let mut buf = vec![0u8; pw * ph * 4];
    let inv_w = src_w as f32 / pw as f32;
    let inv_h = src_h as f32 / ph as f32;
    let sw = src.width;
    let s = &src.rgba;
    for py in 0..ph {
        let sv = (py as f32 + 0.5) * inv_h - 0.5;
        let ly0 = (sv.floor() as i32).clamp(0, src_h as i32 - 1) as usize;
        let ly1 = (ly0 + 1).min(src_h - 1);
        let fy = (sv - sv.floor()).clamp(0.0, 1.0);
        let row0 = (src_y + ly0) * sw + src_x;
        let row1 = (src_y + ly1) * sw + src_x;
        let dst_row = py * pw;
        for px in 0..pw {
            let su = (px as f32 + 0.5) * inv_w - 0.5;
            let lx0 = (su.floor() as i32).clamp(0, src_w as i32 - 1) as usize;
            let lx1 = (lx0 + 1).min(src_w - 1);
            let fx = (su - su.floor()).clamp(0.0, 1.0);
            let p00 = (row0 + lx0) * 4;
            let p10 = (row0 + lx1) * 4;
            let p01 = (row1 + lx0) * 4;
            let p11 = (row1 + lx1) * 4;
            let bilerp = |ch: usize| {
                let top = f32::from(s[p00 + ch]) + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                let bot = f32::from(s[p01 + ch]) + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let di = (dst_row + px) * 4;
            if opaque {
                buf[di] = bilerp(0).clamp(0.0, 255.0) as u8;
                buf[di + 1] = bilerp(1).clamp(0.0, 255.0) as u8;
                buf[di + 2] = bilerp(2).clamp(0.0, 255.0) as u8;
                buf[di + 3] = 255;
            } else {
                let a = bilerp(3).clamp(0.0, 255.0);
                if a < 2.0 {
                    continue;
                }
                let af = a * (1.0 / 255.0);
                buf[di] = (bilerp(0) * af).clamp(0.0, 255.0) as u8;
                buf[di + 1] = (bilerp(1) * af).clamp(0.0, 255.0) as u8;
                buf[di + 2] = (bilerp(2) * af).clamp(0.0, 255.0) as u8;
                buf[di + 3] = a as u8;
            }
        }
    }
    let clip = Clip::new(dst_x, dst_y, dst_x + dst_w, dst_y + dst_h);
    if opaque {
        canvas.blit_detail_opaque(&buf, pw, dst_x, dst_y, clip);
    } else {
        canvas.blit_detail(&buf, pw, dst_x, dst_y, clip);
    }
}

static TEX_GRASS: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-grass.qoi")));
static TEX_WATER: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-water.qoi")));
static TEX_EARTH: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-earth.qoi")));
static TEX_WHEAT: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-wheat.qoi")));
static TEX_COBBLE: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-cobble.qoi")));
static TEX_SNOW: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-snow.qoi")));
static TEX_CANOPY: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-canopy.qoi")));
static TEX_ROCK: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-rock.qoi")));
static TEX_CASTLE_STONE: LazyLock<Texture> =
    LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-castle-stone.qoi")));

static UI_OAK: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-oak.qoi")));
static UI_STONE: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-stone.qoi")));
static UI_PARCHMENT: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-parchment.qoi")));
static UI_ICONS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/ui-icons.qoi")));
static UI_PORTRAITS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/ui-portraits.qoi")));
static UI_SHIELDS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/ui-shields.qoi")));

static ROOM_HALL: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-hall.qoi")));
static ROOM_ARMOURY: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-armoury.qoi")));
static ROOM_BARRACKS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-barracks.qoi")));
static ROOM_MERCHANT: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-merchant.qoi")));
static VILLAGE_PANORAMA: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/village-panorama.qoi")));
static CASTLE_TIER1: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/castle-tier1.qoi")));
static CASTLE_TIER2: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/castle-tier2.qoi")));
static CASTLE_TIER3: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/castle-tier3.qoi")));
static CASTLE_TIER4: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/castle-tier4.qoi")));
static CASTLE_TIER5: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/castle-tier5.qoi")));
static EVENTS_QUAD: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/events-quad.qoi")));

static SOLDIERS_PARTS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/soldiers-parts.qoi")));
static SOLDIERS_PARTS_MASK: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/soldiers-parts-mask.qoi")));
static PROP_CASTLES: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castles.qoi")));
static PROP_CASTLE_KEEP: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castle-keep.qoi")));
static PROP_CASTLES_BUILDING: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castles-building.qoi")));
static PROP_CASTLES_DAMAGED: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castles-damaged.qoi")));
static ICON_FIELD_BARREN: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/icon-field-barren.qoi")));
static ICON_FIELD_RECLAIM: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/icon-field-reclaim.qoi")));
static PROP_BUILDINGS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-buildings.qoi")));
static PROP_SIEGE_PARTS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-parts.qoi")));
static PROP_SIEGE_WOOD: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-wood.qoi")));
static PROP_SIEGE_STONE: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-stone.qoi")));
static PROP_BATTLE_PROPS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-battle-props.qoi")));
static PROP_WORLD_PROPS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-world-props.qoi")));
static PROP_CAMP_FOREST: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-forest.qoi")));
static PROP_CAMP_MOUNTAINS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-mountains.qoi")));
static PROP_CAMP_TOWNS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-towns.qoi")));
static PROP_CAMP_LIVESTOCK: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-livestock.qoi")));
static PROP_CAMP_COWS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-cows.qoi")));
static PROP_CAMP_WAGONS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-camp-wagons.qoi")));
static PROP_SIEGE_CATAPULT: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-catapult.qoi")));
static PROP_SIEGE_TREBUCHET_BASE: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-trebuchet-base.qoi")));
static PROP_SIEGE_RAM: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-ram.qoi")));
static PROP_SIEGE_RAM_LOG: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-ram-log.qoi")));
static PROP_SIEGE_TOWER: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-siege-tower.qoi")));
static PROP_GATE_WRECKAGE: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-gate-wreckage.qoi")));
static CINE_WIN1_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win1-a.qoi")));
static CINE_WIN1_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win1-b.qoi")));
static CINE_WIN2_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win2-a.qoi")));
static CINE_WIN2_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win2-b.qoi")));
static CINE_WIN3_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win3-a.qoi")));
static CINE_WIN3_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win3-b.qoi")));
static CINE_WIN4_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win4-a.qoi")));
static CINE_WIN4_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win4-b.qoi")));
static CINE_WIN5_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win5-a.qoi")));
static CINE_WIN5_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-win5-b.qoi")));

static CINE_LOS1_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los1-a.qoi")));
static CINE_LOS1_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los1-b.qoi")));
static CINE_LOS2_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los2-a.qoi")));
static CINE_LOS2_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los2-b.qoi")));
static CINE_LOS3_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los3-a.qoi")));
static CINE_LOS3_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los3-b.qoi")));
static CINE_LOS4_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los4-a.qoi")));
static CINE_LOS4_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los4-b.qoi")));
static CINE_LOS5_A: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los5-a.qoi")));
static CINE_LOS5_B: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/cine-los5-b.qoi")));

#[allow(dead_code)]
pub(crate) fn grass() -> &'static Texture { &TEX_GRASS }
#[allow(dead_code)]
pub(crate) fn water() -> &'static Texture { &TEX_WATER }
#[allow(dead_code)]
pub(crate) fn earth() -> &'static Texture { &TEX_EARTH }
#[allow(dead_code)]
pub(crate) fn wheat() -> &'static Texture { &TEX_WHEAT }
#[allow(dead_code)]
pub(crate) fn cobble() -> &'static Texture { &TEX_COBBLE }
pub(crate) fn snow() -> &'static Texture { &TEX_SNOW }
pub(crate) fn canopy() -> &'static Texture { &TEX_CANOPY }
pub(crate) fn rock() -> &'static Texture { &TEX_ROCK }
pub(crate) fn castle_stone() -> &'static Texture { &TEX_CASTLE_STONE }

pub(crate) fn ui_oak() -> &'static Texture { &UI_OAK }
pub(crate) fn ui_stone() -> &'static Texture { &UI_STONE }
pub(crate) fn ui_parchment() -> &'static Texture { &UI_PARCHMENT }
pub(crate) fn ui_icons() -> &'static RawImage { &UI_ICONS }
pub(crate) fn ui_portraits() -> &'static RawImage { &UI_PORTRAITS }
pub(crate) fn ui_shields() -> &'static RawImage { &UI_SHIELDS }

pub(crate) fn room_hall() -> &'static RawImage { &ROOM_HALL }
pub(crate) fn room_armoury() -> &'static RawImage { &ROOM_ARMOURY }
pub(crate) fn room_barracks() -> &'static RawImage { &ROOM_BARRACKS }
pub(crate) fn room_merchant() -> &'static RawImage { &ROOM_MERCHANT }
pub(crate) fn village_panorama() -> &'static RawImage { &VILLAGE_PANORAMA }
pub(crate) fn castle_tier(level: usize) -> &'static RawImage {
    match level {
        0 => &CASTLE_TIER1,
        1 => &CASTLE_TIER2,
        2 => &CASTLE_TIER3,
        3 => &CASTLE_TIER4,
        _ => &CASTLE_TIER5,
    }
}
pub(crate) fn events_quad() -> &'static RawImage { &EVENTS_QUAD }

pub(crate) fn soldiers_parts() -> &'static RawImage { &SOLDIERS_PARTS }
pub(crate) fn soldiers_parts_mask() -> &'static RawImage { &SOLDIERS_PARTS_MASK }
#[allow(dead_code)]
pub(crate) fn prop_castles() -> &'static RawImage { &PROP_CASTLES }
#[allow(dead_code)]
pub(crate) fn prop_castle_keep() -> &'static RawImage { &PROP_CASTLE_KEEP }
pub(crate) fn prop_castles_building() -> &'static RawImage { &PROP_CASTLES_BUILDING }
pub(crate) fn prop_castles_damaged() -> &'static RawImage { &PROP_CASTLES_DAMAGED }
pub(crate) fn icon_field_barren() -> &'static RawImage { &ICON_FIELD_BARREN }
pub(crate) fn icon_field_reclaim() -> &'static RawImage { &ICON_FIELD_RECLAIM }
#[allow(dead_code)]
pub(crate) fn prop_buildings() -> &'static RawImage { &PROP_BUILDINGS }
#[allow(dead_code)]
pub(crate) fn prop_siege_parts() -> &'static RawImage { &PROP_SIEGE_PARTS }
#[allow(dead_code)]
pub(crate) fn prop_siege_wood() -> &'static RawImage { &PROP_SIEGE_WOOD }
#[allow(dead_code)]
pub(crate) fn prop_siege_stone() -> &'static RawImage { &PROP_SIEGE_STONE }
#[allow(dead_code)]
pub(crate) fn prop_battle_props() -> &'static RawImage { &PROP_BATTLE_PROPS }
#[allow(dead_code)]
pub(crate) fn prop_world_props() -> &'static RawImage { &PROP_WORLD_PROPS }
pub(crate) fn prop_camp_forest() -> &'static RawImage { &PROP_CAMP_FOREST }
pub(crate) fn prop_camp_mountains() -> &'static RawImage { &PROP_CAMP_MOUNTAINS }
pub(crate) fn prop_camp_towns() -> &'static RawImage { &PROP_CAMP_TOWNS }
pub(crate) fn prop_camp_livestock() -> &'static RawImage { &PROP_CAMP_LIVESTOCK }
pub(crate) fn prop_camp_cows() -> &'static RawImage { &PROP_CAMP_COWS }
pub(crate) fn prop_camp_wagons() -> &'static RawImage { &PROP_CAMP_WAGONS }
#[allow(dead_code)]
pub(crate) fn prop_siege_catapult() -> &'static RawImage { &PROP_SIEGE_CATAPULT }
pub(crate) fn prop_siege_trebuchet_base() -> &'static RawImage { &PROP_SIEGE_TREBUCHET_BASE }
pub(crate) fn prop_siege_ram() -> &'static RawImage { &PROP_SIEGE_RAM }
pub(crate) fn prop_siege_ram_log() -> &'static RawImage { &PROP_SIEGE_RAM_LOG }
pub(crate) fn prop_siege_tower() -> &'static RawImage { &PROP_SIEGE_TOWER }
pub(crate) fn prop_gate_wreckage() -> &'static RawImage { &PROP_GATE_WRECKAGE }
/// Return `(shot_a, shot_b)` for one of the 5 Victory (`won = true`) or 5 Defeat (`won = false`)
/// multi-shot battle cinematics.
pub(crate) fn battle_cine_shots(won: bool, clip_idx: usize) -> (&'static RawImage, &'static RawImage) {
    match (won, clip_idx % 5) {
        (true, 0) => (&CINE_WIN1_A, &CINE_WIN1_B),
        (true, 1) => (&CINE_WIN2_A, &CINE_WIN2_B),
        (true, 2) => (&CINE_WIN3_A, &CINE_WIN3_B),
        (true, 3) => (&CINE_WIN4_A, &CINE_WIN4_B),
        (true, _) => (&CINE_WIN5_A, &CINE_WIN5_B),
        (false, 0) => (&CINE_LOS1_A, &CINE_LOS1_B),
        (false, 1) => (&CINE_LOS2_A, &CINE_LOS2_B),
        (false, 2) => (&CINE_LOS3_A, &CINE_LOS3_B),
        (false, 3) => (&CINE_LOS4_A, &CINE_LOS4_B),
        (false, _) => (&CINE_LOS5_A, &CINE_LOS5_B),
    }
}
