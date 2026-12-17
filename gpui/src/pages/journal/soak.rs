//! Ink on paper. A page's pen work doesn't sit on top of it like print: the ink spreads a little
//! into the paper's fibres (in Hindi, it phailta hai), a hand drags through it here and there, a
//! thumb leaves a faint print, and the other side of the leaf shows through, back to front.
//!
//! Everything works on a page's ink drawn on its own (premultiplied RGBA, transparent where the
//! paper is), before it's laid on the paper.

use tiny_skia::Pixmap;

use super::jitter;
use crate::meadow_kit::blur;

/// A smear: a hand dragged `len` points at `deg` through the ink round (`x`, `y`), `r` across.
pub struct Smear {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub len: f32,
    pub deg: f32,
}

/// A thumbprint, faint, centred on (`x`, `y`), turned `deg`.
pub struct Thumb {
    pub x: f32,
    pub y: f32,
    pub deg: f32,
}

/// Smooth value noise in 0…1 on cells `cx` by `cy` pixels.
pub fn noise(x: f32, y: f32, cx: f32, cy: f32, seed: u32) -> f32 {
    let (u, v) = (x / cx, y / cy);
    let (i, j) = (u.floor(), v.floor());
    let (fu, fv) = (u - i, v - j);
    let (fu, fv) = (fu * fu * (3.0 - 2.0 * fu), fv * fv * (3.0 - 2.0 * fv));
    let at = |a: f32, b: f32| jitter((a as i32 as u32).wrapping_add(seed.wrapping_mul(7919)), (b as i32 as u32).wrapping_add(seed));
    let top = at(i, j) * (1.0 - fu) + at(i + 1.0, j) * fu;
    let bot = at(i, j + 1.0) * (1.0 - fu) + at(i + 1.0, j + 1.0) * fu;
    top * (1.0 - fv) + bot * fv
}

/// Bilinear sample of premultiplied RGBA at (`x`, `y`) pixels; clear outside.
fn sample(px: &[u8], w: usize, h: usize, x: f32, y: f32) -> [f32; 4] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut o = [0.0f32; 4];
    for (dx, dy, k) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let (xi, yi) = (x0 as i32 + dx, y0 as i32 + dy);
        if xi < 0 || yi < 0 || xi as usize >= w || yi as usize >= h || k == 0.0 {
            continue;
        }
        let i = (yi as usize * w + xi as usize) * 4;
        for c in 0..4 {
            o[c] += px[i + c] as f32 * k;
        }
    }
    o
}

/// The page's ink, made to sit in the paper: smeared where a hand went, spread a little into the
/// fibres, a thumb's print where one held the page. `s` is pixels per point; `seed` keeps each
/// page its own.
pub fn soak(ink: &mut Pixmap, s: f32, smears: &[Smear], thumbs: &[Thumb], seed: u32) {
    let (w, h) = (ink.width() as usize, ink.height() as usize);
    // Smears: each pixel near the drag takes on the ink from up the drag, fading along it.
    let src = ink.data().to_vec();
    for (n, m) in smears.iter().enumerate() {
        let (cx, cy, r) = (m.x * s, m.y * s, m.r * s);
        let (dx, dy) = (m.deg.to_radians().cos(), m.deg.to_radians().sin());
        let len = m.len * s;
        let steps = (len / 1.0).clamp(4.0, 28.0) as usize;
        let (x0, x1) = ((cx - r - len).max(0.0) as usize, ((cx + r + len) as usize).min(w));
        let (y0, y1) = ((cy - r - len).max(0.0) as usize, ((cy + r + len) as usize).min(h));
        let data = ink.data_mut();
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f32 - cx, y as f32 - cy);
                // An oval stretched along the drag.
                let along = fx * dx + fy * dy;
                let across = -fx * dy + fy * dx;
                let d = ((along / (r + len * 0.5)).powi(2) + (across / r).powi(2)).sqrt();
                if d >= 1.0 {
                    continue;
                }
                let streak = noise(across, along * 0.15, 1.6 * s, 1.6 * s, seed + n as u32 * 31);
                let k = (1.0 - d * d).powi(2) * (0.35 + 0.65 * streak);
                let mut acc = [0.0f32; 4];
                let mut wsum = 0.0;
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let wt = 1.0 - t * 0.85;
                    let p = sample(&src, w, h, x as f32 - dx * t * len, y as f32 - dy * t * len);
                    for c in 0..4 {
                        acc[c] += p[c] * wt;
                    }
                    wsum += wt;
                }
                let i = (y * w + x) * 4;
                let mix = 0.9 * k;
                for c in 0..4 {
                    let cur = data[i + c] as f32;
                    data[i + c] = (cur + (acc[c] / wsum - cur) * mix).round().clamp(0.0, 255.0) as u8;
                }
                // Keep it premultiplied.
                let a = data[i + 3];
                for c in 0..3 {
                    data[i + c] = data[i + c].min(a);
                }
            }
        }
    }

    // The spread: a soft copy of the ink laid under it, broken up along the paper's fibres, and a
    // wider, thinner one that only creeps out along the longest fibres.
    let mut halo = ink.clone();
    blur(&mut halo, 0.9 * s);
    let mut creep = ink.clone();
    blur(&mut creep, 2.4 * s);
    let (hp, cp) = (halo.data(), creep.data());
    let mut out = ink.data().to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if hp[i + 3] < 1 && cp[i + 3] < 1 {
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            // Fibres run across the page: long thin cells, with a finer grain over them.
            let fib = noise(fx, fy, 3.2 * s, 0.7 * s, seed) * 0.7 + noise(fx, fy, 0.9 * s, 0.9 * s, seed + 5) * 0.3;
            let long = noise(fx + 0.4 * fy, fy, 6.0 * s, 0.45 * s, seed + 9);
            let k = 0.16 + 0.75 * fib * fib;
            let k2 = 1.1 * ((long - 0.58) / 0.42).max(0.0);
            let under = 1.0 - out[i + 3] as f32 / 255.0;
            for c in 0..4 {
                let add = hp[i + c] as f32 * k + cp[i + c] as f32 * k2;
                out[i + c] = (out[i + c] as f32 + add * under).round().min(255.0) as u8;
            }
            let a = out[i + 3];
            for c in 0..3 {
                out[i + c] = out[i + c].min(a);
            }
        }
    }
    ink.data_mut().copy_from_slice(&out);

    // A thumb that held the page: ridges in a faint oval of ink.
    let data = ink.data_mut();
    for (n, t) in thumbs.iter().enumerate() {
        let (cx, cy) = (t.x * s, t.y * s);
        let (ra, rb) = (8.5 * s, 11.5 * s);
        let (c, sn) = (t.deg.to_radians().cos(), t.deg.to_radians().sin());
        let reach = rb as usize + 2;
        let (x0, x1) = ((cx as usize).saturating_sub(reach), (cx as usize + reach).min(w));
        let (y0, y1) = ((cy as usize).saturating_sub(reach), (cy as usize + reach).min(h));
        let seed = seed + 101 + n as u32 * 17;
        for y in y0..y1 {
            for x in x0..x1 {
                let (fx, fy) = (x as f32 - cx, y as f32 - cy);
                let (u, v) = (fx * c + fy * sn, -fx * sn + fy * c);
                let d = ((u / ra).powi(2) + (v / rb).powi(2)).sqrt();
                if d >= 1.0 {
                    continue;
                }
                // Ridges loop round a core a little below the middle, wobbling as skin does.
                let ring = (u * u + (v - 0.18 * rb).powi(2) * 0.8).sqrt();
                let wob = noise(x as f32, y as f32, 3.0 * s, 3.0 * s, seed) * 2.2;
                let ridge = 0.5 + 0.5 * (ring / (0.95 * s) * std::f32::consts::TAU / 2.0 + wob).sin();
                let patch = noise(x as f32, y as f32, 2.4 * s, 2.4 * s, seed + 3);
                let a = 0.11 * ridge.powi(3) * (1.0 - d.powi(3)) * (0.3 + 0.7 * patch);
                if a <= 0.0 {
                    continue;
                }
                let i = (y * w + x) * 4;
                let keep = 1.0 - a;
                let ink_c = [42.0f32, 26.0, 22.0];
                for k in 0..3 {
                    data[i + k] = (data[i + k] as f32 * keep + ink_c[k] * a).round() as u8;
                }
                data[i + 3] = (data[i + 3] as f32 * keep + 255.0 * a).round() as u8;
            }
        }
    }
}

/// The other side of the leaf seen through it: its ink turned back to front, soft, greyed and
/// faint, to lay on the paper under this page's own ink.
pub fn ghost(back: &Pixmap, s: f32) -> Pixmap {
    let (w, h) = (back.width() as usize, back.height() as usize);
    let mut g = Pixmap::new(w as u32, h as u32).unwrap();
    {
        let src = back.data();
        let dst = g.data_mut();
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let j = (y * w + (w - 1 - x)) * 4;
                let (r, gg, b, a) = (src[j] as f32, src[j + 1] as f32, src[j + 2] as f32, src[j + 3] as f32);
                let grey = 0.3 * r + 0.59 * gg + 0.11 * b;
                let k = 0.12;
                dst[i] = ((r * 0.45 + grey * 0.55) * k).round() as u8;
                dst[i + 1] = ((gg * 0.45 + grey * 0.55) * k).round() as u8;
                dst[i + 2] = ((b * 0.45 + grey * 0.55) * k).round() as u8;
                dst[i + 3] = (a * k).round() as u8;
            }
        }
    }
    blur(&mut g, 0.6 * s);
    g
}
