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
}

pub(crate) struct Texture {
    pub width: usize,
    pub height: usize,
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
        Self { width, height, rgba }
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
        Self { width, height, rgb, mean }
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
        let ix = x.rem_euclid(self.width as i32) as usize;
        let iy = y.rem_euclid(self.height as i32) as usize;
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
    if dest_w <= 1.0 || dest_h <= 1.0 || cell_w == 0 || cell_x + cell_w > src.width {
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
    let inv_w = cell_w as f32 / dest_w;
    let inv_h = src.height as f32 / dest_h;
    let sw = src.width;
    let sh = src.height;
    let data = dst.data_mut();
    let pitch = dw as usize;
    let s = &src.rgba;

    for py in cy0..cy1 {
        let sv = ((py as f32 + 0.5) - (foot_y - dest_h)) * inv_h - 0.5;
        let iy0 = (sv.floor() as i32).clamp(0, sh as i32 - 1) as usize;
        let iy1 = (iy0 + 1).min(sh - 1);
        let fy = (sv - sv.floor()).clamp(0.0, 1.0);
        let row_dst = py as usize * pitch;
        for px in cx0..cx1 {
            let mut su = ((px as f32 + 0.5) - (cx - dest_w * 0.5)) * inv_w - 0.5;
            if flip_x {
                su = (cell_w as f32 - 1.0) - su;
            }
            let lx0 = (su.floor() as i32).clamp(0, cell_w as i32 - 1) as usize;
            let lx1 = (lx0 + 1).min(cell_w - 1);
            let fx = (su - su.floor()).clamp(0.0, 1.0);

            let p00 = (iy0 * sw + cell_x + lx0) * 4;
            let p10 = (iy0 * sw + cell_x + lx1) * 4;
            let p01 = (iy1 * sw + cell_x + lx0) * 4;
            let p11 = (iy1 * sw + cell_x + lx1) * 4;
            let bilerp = |ch: usize| {
                let top = f32::from(s[p00 + ch]) + (f32::from(s[p10 + ch]) - f32::from(s[p00 + ch])) * fx;
                let bot = f32::from(s[p01 + ch]) + (f32::from(s[p11 + ch]) - f32::from(s[p01 + ch])) * fx;
                top + (bot - top) * fy
            };
            let a = bilerp(3);
            if a < 2.0 {
                continue;
            }
            let mut r = bilerp(0) * tint[0];
            let mut g = bilerp(1) * tint[1];
            let mut b = bilerp(2) * tint[2];
            if snow > 0.0 {
                let upper = (1.0 - (sv / sh as f32).clamp(0.0, 1.0)).powf(1.45);
                let luma = (r * 0.3 + g * 0.59 + b * 0.11) / 255.0;
                let frost = (snow * upper * (0.35 + 0.65 * luma)).clamp(0.0, 0.74);
                r += (228.0 - r) * frost;
                g += (236.0 - g) * frost;
                b += (235.0 - b) * frost;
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
static TEX_ROCK: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-rock.qoi")));
static TEX_WATER: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-water.qoi")));
static TEX_EARTH: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-earth.qoi")));
static TEX_WHEAT: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-wheat.qoi")));
static TEX_COBBLE: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-cobble.qoi")));
static TEX_PLANKS: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-planks.qoi")));
static TEX_MASONRY: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/tex-masonry.qoi")));

static UI_OAK: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-oak.qoi")));
static UI_STONE: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-stone.qoi")));
static UI_PARCHMENT: LazyLock<Texture> = LazyLock::new(|| Texture::qoi(include_bytes!("art/ui-parchment.qoi")));
static UI_ICONS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/ui-icons.qoi")));
static UI_PORTRAITS: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/ui-portraits.qoi")));

static ROOM_HALL: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-hall.qoi")));
static ROOM_ARMOURY: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-armoury.qoi")));
static ROOM_MERCHANT: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/room-merchant.qoi")));
static EVENTS_QUAD: LazyLock<RawImage> = LazyLock::new(|| RawImage::qoi(include_bytes!("art/events-quad.qoi")));

static VILLAGE_PANORAMA: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/village-panorama.qoi")));
static SOLDIERS_PARTS: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/soldiers-parts.qoi")));
static SOLDIERS_PARTS_MASK: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/soldiers-parts-mask.qoi")));
static SIEGE_ENGINES: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/siege-engines.qoi")));
static SHIELDS_RAW: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/shields.qoi")));
static PROP_CASTLES: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castles.qoi")));
static PROP_CASTLE_KEEP: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-castle-keep.qoi")));
static PROP_TREES: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-trees.qoi")));
static PROP_ROCK: LazyLock<RawImage> =
    LazyLock::new(|| RawImage::qoi(include_bytes!("art/prop-rock.qoi")));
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

pub(crate) fn grass() -> &'static Texture { &TEX_GRASS }
pub(crate) fn rock() -> &'static Texture { &TEX_ROCK }
pub(crate) fn water() -> &'static Texture { &TEX_WATER }
pub(crate) fn earth() -> &'static Texture { &TEX_EARTH }
pub(crate) fn wheat() -> &'static Texture { &TEX_WHEAT }
pub(crate) fn cobble() -> &'static Texture { &TEX_COBBLE }
pub(crate) fn planks() -> &'static Texture { &TEX_PLANKS }
pub(crate) fn masonry() -> &'static Texture { &TEX_MASONRY }

pub(crate) fn ui_oak() -> &'static Texture { &UI_OAK }
pub(crate) fn ui_stone() -> &'static Texture { &UI_STONE }
pub(crate) fn ui_parchment() -> &'static Texture { &UI_PARCHMENT }
pub(crate) fn ui_icons() -> &'static RawImage { &UI_ICONS }
pub(crate) fn ui_portraits() -> &'static RawImage { &UI_PORTRAITS }

pub(crate) fn room_hall() -> &'static RawImage { &ROOM_HALL }
pub(crate) fn room_armoury() -> &'static RawImage { &ROOM_ARMOURY }
pub(crate) fn room_merchant() -> &'static RawImage { &ROOM_MERCHANT }
pub(crate) fn events_quad() -> &'static RawImage { &EVENTS_QUAD }

pub(crate) fn village_panorama() -> &'static RawImage { &VILLAGE_PANORAMA }
pub(crate) fn soldiers_parts() -> &'static RawImage { &SOLDIERS_PARTS }
pub(crate) fn soldiers_parts_mask() -> &'static RawImage { &SOLDIERS_PARTS_MASK }
pub(crate) fn siege_engines() -> &'static RawImage { &SIEGE_ENGINES }
pub(crate) fn shields_raw() -> &'static RawImage { &SHIELDS_RAW }
pub(crate) fn prop_castles() -> &'static RawImage { &PROP_CASTLES }
pub(crate) fn prop_castle_keep() -> &'static RawImage { &PROP_CASTLE_KEEP }
pub(crate) fn prop_trees() -> &'static RawImage { &PROP_TREES }
pub(crate) fn prop_rock() -> &'static RawImage { &PROP_ROCK }
pub(crate) fn prop_buildings() -> &'static RawImage { &PROP_BUILDINGS }
pub(crate) fn prop_siege_parts() -> &'static RawImage { &PROP_SIEGE_PARTS }
pub(crate) fn prop_siege_wood() -> &'static RawImage { &PROP_SIEGE_WOOD }
pub(crate) fn prop_siege_stone() -> &'static RawImage { &PROP_SIEGE_STONE }
pub(crate) fn prop_battle_props() -> &'static RawImage { &PROP_BATTLE_PROPS }
pub(crate) fn prop_world_props() -> &'static RawImage { &PROP_WORLD_PROPS }
