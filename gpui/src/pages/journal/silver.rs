//! The last page, the maker's: a sheet of black paper torn all round and pasted over the
//! lab page, written on with a silver glitter gel pen (flakes with a faint rainbow, a few glints).

use tiny_skia::{FillRule, Mask, Path, PathBuilder, Pixmap, PixmapPaint, Transform};

use super::soak::noise;
use super::*;

/// Where the torn sheet lies on the page: its corner, size and turn.
pub const SHEET: (f32, f32, f32, f32, f32) = (10.0, 12.0, 206.0, 292.0, 1.2);

/// Black paper, its fibres, mottling and a pale fleck here and there (only within the torn sheet's
/// bounding box, skipping margins outside `m`).
fn texture(w: u32, h: u32, s: f32, bounds: (usize, usize, usize, usize)) -> Pixmap {
    let mut pm = Pixmap::new(w, h).unwrap();
    let ((r, g, b), k) = ((21.0, 19.0, 22.0), 1.0);
    let data = pm.data_mut();
    let (x0, y0, x1, y1) = bounds;
    let w_us = w as usize;
    for y in y0..y1 {
        let fy = y as f32;
        for x in x0..x1 {
            let fx = x as f32;
            let mottle = noise(fx, fy, 14.0 * s, 14.0 * s, 401) - 0.5;
            let fibre = noise(fx + 0.3 * fy, fy, 9.0 * s, 0.55 * s, 402);
            let grain = noise(fx, fy, 0.7 * s, 0.7 * s, 403) - 0.5;
            let mut d = (mottle * 7.0 + (fibre - 0.55).max(0.0) * 16.0 + grain * 5.0) * k;
            // A pale fleck here and there, pressed into the sheet.
            if jitter((fx / (1.6 * s)) as u32, (fy / (1.6 * s)) as u32 + 7919) > 0.9965 {
                d += 38.0;
            }
            let i = (y * w_us + x) * 4;
            data[i] = (r + d).clamp(0.0, 255.0) as u8;
            data[i + 1] = (g + d).clamp(0.0, 255.0) as u8;
            data[i + 2] = (b + d * 1.05).clamp(0.0, 255.0) as u8;
            data[i + 3] = 255;
        }
    }
    pm
}

/// A sheet's outline with its edges torn: rough along `torn` sides (top, right, bottom, left).
fn torn_rect(x: f32, y: f32, w: f32, h: f32, torn: [bool; 4], seed: u32) -> Option<Path> {
    let mut b = PathBuilder::new();
    let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
    b.move_to(corners[0].0, corners[0].1);
    for side in 0..4 {
        let (a, c) = (corners[side], corners[(side + 1) % 4]);
        let len = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt();
        let n = if torn[side] { (len / 2.2) as usize } else { 1 };
        let (nx, ny) = ((c.1 - a.1) / len, -(c.0 - a.0) / len);
        for k in 1..=n {
            let t = k as f32 / n as f32;
            // Small bites along a line that wanders in and out as the hand pulled.
            let along = len * t;
            let wander = (noise(along, side as f32 * 97.0, 26.0, 26.0, seed) - 0.5) * 2.4;
            let off = if torn[side] && k < n { (jitter(seed + side as u32, k as u32) - 0.35) * 1.9 + wander } else { 0.0 };
            b.line_to(a.0 + (c.0 - a.0) * t + nx * off, a.1 + (c.1 - a.1) * t + ny * off);
        }
    }
    b.close();
    b.finish()
}

/// Pastes the torn black sheet onto the page (under the page's ink).
pub fn paper(sh: &mut Sheet, s: f32) {
    let (w, h) = (sh.pm.width(), sh.pm.height());
    let (x, y, sw, shh, deg) = SHEET;
    let Some(p) = torn_rect(0.0, 0.0, sw, shh, [true; 4], 431) else { return };
    let local = Transform::from_translate(x, y).pre_concat(Transform::from_rotate_at(deg, sw / 2.0, shh / 2.0));
    // Its shadow on the page, and the white core of the paper showing along the tear.
    fill(sh, &p, local.post_translate(1.2, 2.0), (30, 22, 18), 0.28);
    if let Some(rim) = torn_rect(-1.6, -1.6, sw + 3.2, shh + 3.2, [true; 4], 433) {
        fill(sh, &rim, local, (238, 232, 222), 1.0);
    }
    let mut m = Mask::new(w, h).unwrap();
    let tf = Transform::from_scale(s, s).pre_concat(local);
    m.fill_path(&p, FillRule::Winding, true, tf);
    let bounds = if let Some(tp) = p.clone().transform(tf) {
        let b = tp.bounds();
        (
            (b.left().floor() as i32 - 1).clamp(0, w as i32) as usize,
            (b.top().floor() as i32 - 1).clamp(0, h as i32) as usize,
            (b.right().ceil() as i32 + 1).clamp(0, w as i32) as usize,
            (b.bottom().ceil() as i32 + 1).clamp(0, h as i32) as usize,
        )
    } else {
        (0, 0, w as usize, h as usize)
    };
    let tex = texture(w, h, s, bounds);
    sh.pm.draw_pixmap(0, 0, tex.as_ref(), &PixmapPaint::default(), Transform::identity(), Some(&m));
}

/// Turns the page's ink (drawn as usual into `ink`) into silver gel pen: a metal sheen that runs
/// along the strokes, glitter flakes catching the light, a few flakes throwing a small glint.
pub fn ink(ink: &mut Pixmap, s: f32) {
    pen(ink, s, 0);
}

/// The same pen in pink glitter (the GitHub link); `lit`, catching the light, brighter and
/// throwing more glints (the link under the pointer).
pub fn pink(ink: &mut Pixmap, s: f32, lit: bool) {
    pen(ink, s, if lit { 2 } else { 1 });
}

/// The gel pen: 0 silver, 1 pink, 2 pink in the light.
fn pen(ink: &mut Pixmap, s: f32, tone: u32) {
    let pink = tone > 0;
    let boost = if tone == 2 { 34.0 } else { 0.0 };
    let glint_at = if tone == 2 { 0.86 } else { 0.965 };
    let (w, h) = (ink.width() as usize, ink.height() as usize);
    let (cell, thresh) = (0.85 * s, 0.5);
    let mut glints = Vec::new();
    let data = ink.data_mut();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let a = data[i + 3] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let (fx, fy) = (x as f32, y as f32);
            let sheen = noise(fx + fy * 0.8, fy - fx * 0.3, 6.0 * s, 2.2 * s, 501);
            let grain = noise(fx, fy, 0.6 * s, 0.6 * s, 502) - 0.5;
            let base = 104.0 + 120.0 * sheen + grain * 44.0 + boost;
            let mut c = if pink { [base * 0.9 + 70.0, base * 0.5 + 14.0, base * 0.72 + 30.0] } else { [base - 4.0, base - 1.0, base + 5.0] };
            let (gx, gy) = ((fx / cell) as u32, (fy / cell) as u32);
            let hsh = jitter(gx + 1301, gy + 77);
            if hsh > thresh {
                let (ox, oy) = ((gx as f32 + 0.5) * cell, (gy as f32 + 0.5) * cell);
                let d = ((fx - ox).powi(2) + (fy - oy).powi(2)).sqrt() / (cell * 0.5);
                if d < 0.85 {
                    let lit = jitter(gx + 9, gy + 3);
                    let bright = 175.0 + 80.0 * lit;
                    let rainbow = super::glitter_tint(jitter(gx + 31, gy + 17));
                    let tint = if pink { [rainbow[0], rainbow[1] * 0.74, rainbow[2] * 0.86] } else { rainbow };
                    for k in 0..3 {
                        c[k] = c[k] * 0.12 + bright * tint[k] * 0.88;
                    }
                    if lit > glint_at && a > 0.7 {
                        glints.push((ox, oy));
                    }
                }
            }
            for k in 0..3 {
                data[i + k] = (c[k].clamp(0.0, 255.0) * a).round() as u8;
            }
        }
    }
    // A glint: a small four-pointed star of light over a flake.
    for (gx, gy) in glints {
        let reach = 2.6 * s;
        for t in -(reach as i32)..=(reach as i32) {
            let f = 1.0 - (t as f32).abs() / reach;
            for (px, py) in [(gx + t as f32, gy), (gx, gy + t as f32)] {
                let (xi, yi) = (px as i32, py as i32);
                if xi < 0 || yi < 0 || xi as usize >= w || yi as usize >= h {
                    continue;
                }
                let i = (yi as usize * w + xi as usize) * 4;
                let a = 0.9 * f * f;
                for k in 0..3 {
                    data[i + k] = (data[i + k] as f32 * (1.0 - a) + 255.0 * a).round() as u8;
                }
                data[i + 3] = (data[i + 3] as f32 * (1.0 - a) + 255.0 * a).round() as u8;
            }
        }
    }
}
