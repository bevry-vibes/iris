//! Page 1, "01 what I wanted": the sentence written by hand on a ruled pale-pink page, marked up
//! with a quick red pen (a loop swung round the fee, the server underlined, offline ringed) and
//! signed off "no thanks". Three felt-tip doodles, one for each catch (a tear-off calendar whose
//! pages fly off as dollar bills, a page fed into a slot in a cloud, a Wi-Fi sign dozing off), run
//! down the middle of the spread and over the fold onto page 2 (`carry_right`), touched with a
//! little watercolour that won't stay inside the lines.
//!
//! The hands: Nothing You Could Do and Herr Von Muellerhoff (both OFL, in
//! `Sources/Iris/Resources/Fonts`). The doodles: `assets/journal/sticker-*.png`, drawn with Nano
//! Banana, cut from their paper with the wash kept as it lay.

use std::sync::OnceLock;

use tiny_skia::{Path, PathBuilder, Transform};

use super::*;

const ESP: Rgb8 = hue::I12;
/// The page's pink, let halfway down toward the paper.
const PAGE: Rgb8 = (252, 216, 228);
/// The fast pen: Iris's red.
const RED: Rgb8 = ink::RED;

const FAST_HAND: &[u8] = include_bytes!("../../../../Sources/Iris/Resources/Fonts/NothingYouCouldDo-Regular.ttf");
const SIGNING_HAND: &[u8] = include_bytes!("../../../../Sources/Iris/Resources/Fonts/HerrVonMuellerhoff-Regular.ttf");

/// Page 1.
/// Page 1's paper: printed pink, ruled, under the ink.
pub fn paper_left(sh: &mut Sheet) {
    print(sh, &rect(0.0, 0.0, PW, PH), Transform::identity(), PAGE, 71, 1.0);
    ruled(sh, true);
}

/// Page 1's ink: the story, and the stickers down the fold.
pub fn draw_left(sh: &mut Sheet) {
    written(sh);
    stuck(sh, 0.0);
}

/// The stickers' other halves, where they run over the fold onto page 2.
pub fn carry_right(sh: &mut Sheet) {
    stuck(sh, -PW);
}

// MARK: - The stickers

#[derive(Clone, Copy)]
enum Sticker {
    Fee,
    Server,
    Offline,
}

fn sticker_px(which: Sticker) -> &'static (Vec<u8>, u32, u32) {
    fn decode(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
        let im = image::load_from_memory(bytes).map(|i| i.to_rgba8()).unwrap_or_default();
        let (w, h) = im.dimensions();
        (im.into_raw(), w, h)
    }
    static FEE: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static SERVER: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static OFFLINE: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    match which {
        Sticker::Fee => FEE.get_or_init(|| decode(include_bytes!("../../../assets/journal/sticker-fee.png"))),
        Sticker::Server => SERVER.get_or_init(|| decode(include_bytes!("../../../assets/journal/sticker-server.png"))),
        Sticker::Offline => OFFLINE.get_or_init(|| decode(include_bytes!("../../../assets/journal/sticker-offline.png"))),
    }
}

/// Where each sticker is stuck: centred on (`cx`, `cy`) in page 1's points, `w` wide, turned `deg`.
struct Placed {
    which: Sticker,
    cx: f32,
    cy: f32,
    w: f32,
    deg: f32,
}

const PLACED: [Placed; 3] = [
    Placed { which: Sticker::Fee, cx: PW - 4.0, cy: 96.0, w: 80.0, deg: -4.0 },
    Placed { which: Sticker::Server, cx: PW - 2.0, cy: 194.0, w: 80.0, deg: 4.0 },
    Placed { which: Sticker::Offline, cx: PW - 2.0, cy: 252.0, w: 76.0, deg: -3.0 },
];

/// The sticker as stuck, creased where it bridges the fold (`crease`), made once.
fn creased(i: usize) -> &'static (Vec<u8>, u32, u32) {
    static MADE: [OnceLock<(Vec<u8>, u32, u32)>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    MADE[i].get_or_init(|| crease(&PLACED[i]))
}

/// Folds the sticker into the spine: page 1's half darkens as it curves down into the gutter
/// (page 2's half less, it faces the light), a dark crease runs down the fold with a lit ridge
/// beside it, and the ink has cracked along the fold, showing the sticker's paper in a broken
/// line with a few flakes off it. Worked out in page points, so it lands on the fold whatever the
/// sticker's turn.
fn crease(s: &Placed) -> (Vec<u8>, u32, u32) {
    let (src, pw, ph) = sticker_px(s.which);
    let (pw, ph) = (*pw, *ph);
    let mut px = src.clone();
    if pw == 0 || ph == 0 {
        return (px, pw, ph);
    }
    let h = s.w * ph as f32 / pw as f32;
    let (sin, cos) = s.deg.to_radians().sin_cos();
    // Smooth noise along the fold, `step` points to a knot.
    let along = |y: f32, step: f32, seed: u32| {
        let t = y / step + 64.0;
        let (i, f) = (t.floor(), t.fract());
        let (a, b) = (jitter(i as u32, seed), jitter(i as u32 + 1, seed));
        let f = f * f * (3.0 - 2.0 * f);
        a + (b - a) * f
    };
    let tent = |x: f32, half: f32| (1.0 - (x / half).abs()).max(0.0);
    const CRACK: [f32; 3] = [250.0, 244.0, 230.0];
    // Page 2's half sits a hair lower than page 1's: the sticker buckled where it went over.
    const STEP: f32 = 0.9;
    let (sx, sy) = (-STEP * sin * pw as f32 / s.w, -STEP * cos * ph as f32 / h);
    for v in 0..ph {
        for u in 0..pw {
            let i = ((v * pw + u) * 4) as usize;
            let lx = (u as f32 + 0.5) * s.w / pw as f32 - s.w / 2.0;
            let ly = (v as f32 + 0.5) * h / ph as f32 - h / 2.0;
            let d = s.cx + lx * cos - ly * sin - PW;
            if !(-14.0..=9.0).contains(&d) {
                continue;
            }
            let y = s.cy + lx * sin + ly * cos;
            // The fold isn't ruled: it wanders a little down the sticker.
            let dd = d - (along(y, 6.0, 7) - 0.5) * 0.7;
            if dd > 0.0 {
                let (su, sv) = ((u as f32 + sx).round() as i64, (v as f32 + sy).round() as i64);
                let from = if su >= 0 && sv >= 0 && (su as u32) < pw && (sv as u32) < ph { Some(((sv as u32 * pw + su as u32) * 4) as usize) } else { None };
                for k in 0..4 {
                    px[i + k] = from.map_or(0, |j| src[j + k]);
                }
            }
            let a = px[i + 3];
            if a == 0 {
                continue;
            }
            let mut shade = if dd < 0.0 { 0.42 * (1.0 + dd / 13.0).max(0.0).powi(2) } else { 0.22 * (1.0 - dd / 8.0).max(0.0).powi(2) };
            shade += 0.6 * tent(dd + 0.15, 1.0);
            let lift = 0.26 * tent(dd - 2.4, 1.1);
            // The crack, broken where the ink held, plus flakes beside it; only on the sticker
            // itself, not its shadow.
            let mut crack = 0.0;
            if a > 200 {
                if along(y, 2.4, 13) > 0.28 {
                    crack = 0.95 * tent(dd - 1.1, 0.75);
                }
                let (ci, cj) = (((d + 20.0) / 1.1) as u32, ((y + 20.0) / 1.1) as u32);
                if dd.abs() < 3.0 && jitter(ci, cj ^ 0x5bd1) > 0.88 {
                    crack = crack.max(0.8);
                }
            }
            for k in 0..3 {
                let mut c = px[i + k] as f32;
                c *= 1.0 - shade.min(0.75);
                c += (255.0 - c) * lift;
                c += (CRACK[k] - c) * crack;
                px[i + k] = c.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (px, pw, ph)
}

/// The stickers and their sounds, stuck down the middle of the spread; `dx` moves them onto the
/// page being drawn (0 on page 1, −PW on page 2, whose left edge is page 1's right).
fn stuck(sh: &mut Sheet, dx: f32) {
    for (i, s) in PLACED.iter().enumerate() {
        let (px, pw, ph) = creased(i);
        if *pw == 0 {
            continue;
        }
        let h = s.w * *ph as f32 / *pw as f32;
        let (cx, cy) = (s.cx + dx, s.cy);
        let t = Transform::from_rotate_at(s.deg, cx, cy).pre_translate(cx - s.w / 2.0, cy - h / 2.0);
        sh.picture_at(px, *pw, *ph, s.w, h, t, 1.0);
    }
}

// MARK: - Type

#[derive(Clone, Copy, PartialEq)]
enum F {
    /// The fast hand the sentence is written in.
    Hand,
    /// The hand "no thanks" is signed in.
    Signing,
}

fn fpath(f: F, size: f32, text: &str, x: f32, base: f32) -> Option<Path> {
    match f {
        F::Hand => raster::text_path(FAST_HAND, size, text, x, base, 0.0),
        F::Signing => raster::text_path(SIGNING_HAND, size, text, x, base, 0.0),
    }
}

fn fw(f: F, size: f32, text: &str) -> f32 {
    fpath(f, size, text, 0.0, 0.0).map_or(size * 0.3 * text.chars().count() as f32, |p| p.bounds().right())
}

/// The size that sets `text` `w` wide.
fn fit(f: F, text: &str, w: f32) -> f32 {
    100.0 * w / fw(f, 100.0, text).max(1.0)
}

/// `t` in `f`, turned `deg` about its start, printed (big) or filled (small).
#[allow(clippy::too_many_arguments)]
fn text(sh: &mut Sheet, f: F, size: f32, t: &str, x: f32, base: f32, c: Rgb8, deg: f32) {
    if let Some(p) = fpath(f, size, t, x, base) {
        let local = Transform::from_rotate_at(deg, x, base);
        if size >= 16.0 {
            print(sh, &p, local, c, 300 + (x * 3.0 + base) as i64, 1.0);
        } else {
            fill(sh, &p, local, c, 1.0);
        }
        // The fine nib goes too thin to read small: gone over once more, a pen a little wider.
        if f == F::Hand {
            stroke(sh, &p, local, (size * 0.045).clamp(0.7, 1.4), c, 1.0);
        }
    }
}

/// Catmull-Rom through `ctl`, `per` points a span.
fn smooth(ctl: &[(f32, f32)], per: usize) -> Vec<(f32, f32)> {
    let n = ctl.len();
    let mut out = vec![];
    for i in 0..n.saturating_sub(1) {
        let (p0, p1, p2, p3) = (ctl[i.saturating_sub(1)], ctl[i], ctl[i + 1], ctl[(i + 2).min(n - 1)]);
        for k in 0..per {
            let t = k as f32 / per as f32;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (-a + c) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2 + (-a + 3.0 * b - 3.0 * c + d) * t3);
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(ctl[n - 1]);
    out
}

/// A fast fine-nib stroke along `pts`: thin, fuller on the down-strokes, tapering off at both ends.
fn swash_pts(sh: &mut Sheet, pts: &[(f32, f32)], width: f32, c: Rgb8, seed: u32) {
    let n = pts.len();
    if n < 3 {
        return;
    }
    let (mut l, mut r) = (vec![], vec![]);
    for i in 0..n {
        let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]);
        let (tx, ty) = (b.0 - a.0, b.1 - a.1);
        let len = tx.hypot(ty).max(0.001);
        let (nx, ny) = (-ty / len, tx / len);
        let t = i as f32 / (n - 1) as f32;
        let taper = (t * std::f32::consts::PI).sin().max(0.0).powf(0.5);
        let press = 0.8 + 0.4 * wear_noise(i as f32 * 2.0 + seed as f32 * 13.0, 3.0, 30.0);
        let h = width * (0.3 + 0.7 * taper) * press * (0.65 + 0.6 * (ty / len).abs()) / 2.0;
        l.push((pts[i].0 + nx * h, pts[i].1 + ny * h));
        r.push((pts[i].0 - nx * h, pts[i].1 - ny * h));
    }
    let mut b = PathBuilder::new();
    b.move_to(l[0].0, l[0].1);
    for p in l.iter().skip(1) {
        b.line_to(p.0, p.1);
    }
    for p in r.iter().rev() {
        b.line_to(p.0, p.1);
    }
    b.close();
    if let Some(p) = b.finish() {
        print(sh, &p, Transform::identity(), c, 900 + seed as i64, 1.0);
    }
}

fn swash(sh: &mut Sheet, ctl: &[(f32, f32)], width: f32, c: Rgb8, seed: u32) {
    let pts = smooth(ctl, 16);
    swash_pts(sh, &pts, width, c, seed);
}

/// The video's loop: from the end of a word, swung wide out to the right, round under the word,
/// up past its start and back over the top.
fn swing(sh: &mut Sheet, b: (f32, f32, f32, f32), reach: f32, c: Rgb8, seed: u32) {
    let (x0, y0, x1, y1) = b;
    let my = (y0 + y1) / 2.0;
    let j = |k: u32| (jitter(seed, k) - 0.5) * 5.0;
    let ctl = [
        (x1 - 2.0, y1 + 1.0),
        (x1 + reach * 0.5 + j(1), y0 - reach * 0.55 + j(2)),
        (x1 + reach + j(3), my + j(4)),
        (x1 + reach * 0.4, y1 + reach * 0.45 + j(5)),
        ((x0 + x1) / 2.0, y1 + 6.0 + j(6)),
        (x0 - 8.0, my + 1.0),
        (x0 + 2.0, y0 - 6.0 + j(7)),
        ((x0 + x1) / 2.0 + j(8), y0 - 8.0),
        (x1 + 6.0, y0 - 2.0),
    ];
    swash(sh, &ctl, 1.4, c, seed);
}

/// An underline flicked back on itself.
fn under(sh: &mut Sheet, x0: f32, x1: f32, y: f32, c: Rgb8, seed: u32) {
    let j = |k: u32| (jitter(seed, k) - 0.5) * 3.0;
    let ctl = [(x0 - 4.0, y + 1.0), ((x0 + x1) / 2.0, y + 2.5 + j(1)), (x1 + 6.0, y - 1.0), (x1 - 6.0, y + 3.5), ((x0 + x1) / 2.0, y + 5.0 + j(2)), (x0 + 6.0, y + 6.5)];
    swash(sh, &ctl, 1.3, c, seed);
}

/// Quick pen loops round (`cx`, `cy`): two or three loose turns and a flick off.
fn rings(sh: &mut Sheet, cx: f32, cy: f32, rx: f32, ry: f32, c: Rgb8, seed: u32) {
    let turns = 2 + (jitter(seed, 1) * 1.9) as usize;
    let a0 = jitter(seed, 2) * std::f32::consts::TAU;
    let mut ctl = vec![(cx + (rx + 12.0) * a0.cos(), cy + (ry + 12.0) * a0.sin())];
    for k in 0..turns * 6 {
        let a = a0 + k as f32 / 6.0 * std::f32::consts::TAU;
        let rr = 0.85 + 0.35 * jitter(seed, 10 + k as u32);
        let (ox, oy) = ((jitter(seed, 40 + k as u32) - 0.5) * rx * 0.35, (jitter(seed, 70 + k as u32) - 0.5) * ry * 0.35);
        ctl.push((cx + ox + rx * rr * a.cos(), cy + oy + ry * rr * a.sin()));
    }
    let a1 = a0 + turns as f32 * std::f32::consts::TAU + 0.9;
    ctl.push((cx + (rx + 16.0) * a1.cos(), cy + (ry + 14.0) * a1.sin() - 4.0));
    swash(sh, &ctl, 1.0, c, seed);
}

/// How far into a line `s` runs (spaces included).
fn adv(f: F, size: f32, s: &str) -> f32 {
    if s.is_empty() {
        0.0
    } else {
        fw(f, size, &format!("{s}x")) - fw(f, size, "x")
    }
}

/// The box round `word` inside `line` set at (`x`, `base`).
fn wbox(f: F, size: f32, line: &str, word: &str, x: f32, base: f32) -> (f32, f32, f32, f32) {
    let i = line.find(word).unwrap_or(0);
    let x0 = x + adv(f, size, &line[..i]);
    (x0, base - size * 0.6, x0 + fw(f, size, word), base + size * 0.12)
}

/// Page 1's rules: the first line of the hand sits on `FIRST`, the rest every `GAP` below it.
const FIRST: f32 = 46.0;
const GAP: f32 = 23.5;

/// A line of the hand on rule `r` (0 is the first), at `size`, turned `deg`.
fn row(sh: &mut Sheet, size: f32, t: &str, r: usize, deg: f32) -> f32 {
    let base = FIRST + r as f32 * GAP;
    text(sh, F::Hand, size, t, 24.0, base, ESP, deg);
    base
}

/// The heavy sign-off: the signing hand, filled and gone over again with the pen.
fn sign(sh: &mut Sheet, t: &str, size: f32, x: f32, base: f32, deg: f32) {
    let size = size.min(fit(F::Signing, t, PW - x - 14.0));
    if let Some(p) = fpath(F::Signing, size, t, x, base) {
        let local = Transform::from_rotate_at(deg, x, base);
        print(sh, &p, local, ESP, 951, 1.0);
        stroke(sh, &p, local, 1.4, ESP, 1.0);
    }
    let w = fw(F::Signing, size, t);
    let r = deg.to_radians();
    let (ex, ey) = (x + w * r.cos(), base + w * r.sin());
    swash(sh, &[(x - 8.0, base + 9.0), ((x + ex) / 2.0, (base + ey) / 2.0 + 10.0), (ex + 14.0, ey + 2.0)], 2.2, ESP, 952);
}

/// The maker's name, signed small in the bottom corner of the last page: a real pen signature
/// (`assets/journal/signature.png`), not a font.
pub fn signature(sh: &mut Sheet) {
    doodle(sh, Doodle::Signature, PW - 48.0, 284.0, 62.0, -4.0);
}

/// The sentence in the fast hand: one loop round the fee, the server underlined, offline ringed,
/// signed "no thanks". The pictures go in after, round it.
fn written(sh: &mut Sheet) {
    let f = F::Hand;
    // One size for the whole sentence, the largest at which its longest line still clears the
    // stickers down the fold.
    const LINES: [&str; 10] = [
        "I wanted help",
        "with my writing",
        "that didn’t cost",
        "a monthly fee,",
        "didn’t send",
        "every sentence",
        "to someone",
        "else’s server,",
        "and worked",
        "offline too.",
    ];
    const TILT: [f32; 10] = [-2.0, -1.5, -1.0, 0.0, -1.0, -2.0, -1.0, 0.0, -2.0, 0.0];
    let size = LINES.iter().map(|l| fit(f, l, 152.0)).fold(24.0f32, f32::min);
    for (r, (l, deg)) in LINES.iter().zip(TILT).enumerate() {
        let b = row(sh, size, l, r, deg);
        if l.contains("monthly fee") {
            swing(sh, wbox(f, size, l, "monthly fee", 24.0, b), 10.0, RED, 1);
        } else if l.contains("server") {
            let bx = wbox(f, size, l, "server", 24.0, b);
            under(sh, bx.0, bx.2, bx.3 + 2.0, RED, 2);
        } else if l.contains("offline") {
            let bx = wbox(f, size, l, "offline", 24.0, b);
            rings(sh, (bx.0 + bx.2) / 2.0, (bx.1 + bx.3) / 2.0 - 1.0, (bx.2 - bx.0) * 0.58, (bx.3 - bx.1) * 0.62, RED, 3);
        }
    }
    sign(sh, "no thanks", 40.0, 36.0, 302.0, -6.0);
}

// MARK: - The page

/// A ruled page: faint sky rules every `GAP` (the hand sits on them), a red margin line, paper
/// fibres.
fn ruled(sh: &mut Sheet, margin: bool) {
    for k in 0..90u32 {
        let (x, y) = (jitter(200, k) * PW, 40.0 + jitter(201, k) * (PH - 44.0));
        let (a, l) = (jitter(202, k) * std::f32::consts::TAU, 2.5 + jitter(203, k) * 6.0);
        let bend = (jitter(204, k) - 0.5) * 3.0;
        let mut b = PathBuilder::new();
        b.move_to(x, y);
        b.quad_to(x + a.cos() * l * 0.5 - a.sin() * bend, y + a.sin() * l * 0.5 + a.cos() * bend, x + a.cos() * l, y + a.sin() * l);
        if let Some(p) = b.finish() {
            stroke(sh, &p, Transform::identity(), 0.35, (214, 150, 172), 0.55);
        }
    }
    let mut y = FIRST + 1.0 - GAP;
    while y < PH - 4.0 {
        stroke(sh, &line(0.0, y, PW, y), Transform::identity(), 0.55, SKY_PEN, 0.38);
        y += GAP;
    }
    for dx in if margin { [17.0, 19.2].as_slice() } else { &[] } {
        let dx = *dx;
        stroke(sh, &line(dx, 0.0, dx, PH), Transform::identity(), 0.5, RED, 0.45);
    }
}


// MARK: - Page 2

/// Page 2: the turn, said quietly. "so… why not make my own?" in the fast hand, a few black-pen
/// doodles round it (Iris's flower and its asterisk, as in the icon; a spark), and the way on:
/// "turn over", with an arrow round to the corner. Page 3 answers it: so I made IRIS.
pub fn draw_right(sh: &mut Sheet) {
    // Along the top, Iris's asterisk and flower as on the icon; a spark by "my own?".
    doodle(sh, Doodle::Star, 96.0, 46.0, 30.0, -12.0);
    doodle(sh, Doodle::Flower, 176.0, 66.0, 70.0, 6.0);
    doodle(sh, Doodle::Sparkles, 210.0, 184.0, 20.0, 6.0);
    let x = 54.0;
    text(sh, F::Hand, 34.0, "so…", x + 4.0, 112.0, ESP, -3.0);
    let m = "why not make";
    let s = 44.0f32.min(fit(F::Hand, m, 156.0));
    text(sh, F::Hand, s, m, x + 6.0, 166.0, ESP, -3.0);
    let l = "my own?";
    let s2 = 56.0f32.min(fit(F::Hand, l, 146.0));
    text(sh, F::Hand, s2, l, x + 6.0, 222.0, ESP, -3.0);
    let bx = wbox(F::Hand, s2, l, "own", x + 6.0, 222.0);
    under(sh, bx.0 - 4.0, bx.2 - 10.0, bx.3 + 3.0, RED, 21);
    turn_over(sh);
    carry_right(sh);
}

/// "turn over" in the red pen: an arrow from under "my own.", round a loop, to the page's
/// corner, the words riding above its last stretch.
fn turn_over(sh: &mut Sheet) {
    let end = (PW - 12.0, 291.0);
    let ctl = [(80.0, 242.0), (90.0, 266.0), (112.0, 283.0), (136.0, 278.0), (134.0, 265.0), (122.0, 270.0), (132.0, 290.0), (160.0, 297.0), (PW - 40.0, 296.0), end];
    let pts = smooth(&ctl, 12);
    swash_pts(sh, &pts, 1.7, RED, 22);
    // The head, along the line's last stretch.
    let (px, py) = pts[pts.len() - 5];
    let a = (end.1 - py).atan2(end.0 - px);
    for (k, turn) in [(0u32, 2.6f32), (1, -2.6)] {
        let b = a + turn;
        let tip = (end.0 + 9.0 * b.cos(), end.1 + 9.0 * b.sin());
        swash_pts(sh, &[tip, ((tip.0 + end.0) / 2.0, (tip.1 + end.1) / 2.0), end], 1.7, RED, 23 + k);
    }
    text(sh, F::Hand, 17.0, "turn over", 146.0, 284.0, RED, -2.0);
}

#[derive(Clone, Copy)]
enum Doodle {
    Flower,
    Star,
    Sparkles,
    Signature,
    GitHub,
}

/// The doodles, drawn in black pen (Nano Banana), cut from their page with the line taken to
/// the hand's weight and its edge left rough.
fn doodle_px(which: Doodle) -> &'static (Vec<u8>, u32, u32) {
    fn decode(bytes: &[u8]) -> (Vec<u8>, u32, u32) {
        let im = image::load_from_memory(bytes).map(|i| i.to_rgba8()).unwrap_or_default();
        let (w, h) = im.dimensions();
        (im.into_raw(), w, h)
    }
    static FLOWER: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static STAR: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static SPARKLES: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static SIGNATURE: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    static GITHUB: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    match which {
        Doodle::Flower => FLOWER.get_or_init(|| decode(include_bytes!("../../../assets/journal/doodle-flower.png"))),
        Doodle::Star => STAR.get_or_init(|| decode(include_bytes!("../../../assets/journal/doodle-star.png"))),
        Doodle::Sparkles => SPARKLES.get_or_init(|| decode(include_bytes!("../../../assets/journal/doodle-sparkles.png"))),
        Doodle::Signature => SIGNATURE.get_or_init(|| decode(include_bytes!("../../../assets/journal/signature.png"))),
        Doodle::GitHub => GITHUB.get_or_init(|| decode(include_bytes!("../../../assets/journal/doodle-github.png"))),
    }
}

/// A doodle `w` wide, centred on (`cx`, `cy`), turned `deg`.
fn doodle(sh: &mut Sheet, which: Doodle, cx: f32, cy: f32, w: f32, deg: f32) {
    let (px, pw, ph) = doodle_px(which);
    if *pw == 0 {
        return;
    }
    let h = w * *ph as f32 / *pw as f32;
    let t = Transform::from_rotate_at(deg, cx, cy).pre_translate(cx - w / 2.0, cy - h / 2.0);
    sh.picture_at(px, *pw, *ph, w, h, t, 1.0);
}

// MARK: - Page 4 (the maker's page)

/// A line in the fast hand, in ink.
fn hand_at(sh: &mut Sheet, size: f32, t: &str, x: f32, base: f32, deg: f32) {
    text(sh, F::Hand, size, t, x, base, ESP, deg);
}

/// Lines in the fast hand, one size (at most `cap`, all within `maxw`), every `gap` down.
fn para(sh: &mut Sheet, lines: &[&str], x: f32, base0: f32, gap: f32, maxw: f32, cap: f32) -> f32 {
    let size = lines.iter().map(|l| fit(F::Hand, l, maxw)).fold(cap, f32::min);
    for (i, l) in lines.iter().enumerate() {
        hand_at(sh, size, l, x, base0 + gap * i as f32, if i % 2 == 0 { -1.5 } else { -0.5 });
    }
    size
}

/// Where Iris's code lives: the link on the last page.
pub const REPO: &str = "https://github.com/imaxisXD/iris";

/// The link on the last page (the GitHub cat and the address beside it), in page points:
/// x, y, width, height. The live page makes this a button.
pub const LINK: (f32, f32, f32, f32) = (20.0, 204.0, 190.0, 64.0);

/// The maker's page, in silver on the torn black sheet: hello, a thank-you for reading this far,
/// and that Iris is free and open source (where to find its code is `link`, in pink).
pub fn maker(sh: &mut Sheet) {
    hand_at(sh, 30.0f32.min(fit(F::Hand, "hi, I'm Abhishek.", 172.0)), "hi, I'm Abhishek.", 26.0, 54.0, -3.0);
    para(sh, &["you turned every page.", "my mom didn't even", "do that. thank you."], 28.0, 96.0, 21.0, 172.0, 18.0);
    para(sh, &["Iris is free and open source.", "come fix my typos:"], 28.0, 172.0, 21.0, 172.0, 18.0);
}

/// The link on the maker's page, written in pink glitter over the silver: the GitHub cat and
/// Iris's address, its slashes drawn with the pen (the fast hand's slash reads as an l),
/// underlined.
pub fn link(sh: &mut Sheet) {
    doodle(sh, Doodle::GitHub, 50.0, 238.0, 54.0, -5.0);
    words(sh, 15.0, &["github.com", ""], 88.0, 230.0, 301);
    let x1 = words(sh, 17.0, &["imaxisXD", "iris"], 88.0, 251.0, 303);
    swash(sh, &[(88.0, 257.0), ((88.0 + x1) / 2.0, 255.5), (x1 + 2.0, 254.0)], 0.9, ESP, 211);
}

/// `parts` in the fast hand from `x` on `base`, a pen-drawn slash after each but the last;
/// returns where the line ends.
fn words(sh: &mut Sheet, size: f32, parts: &[&str], x: f32, base: f32, seed: u32) -> f32 {
    let mut x = x;
    for (i, p) in parts.iter().enumerate() {
        if !p.is_empty() {
            hand_at(sh, size, p, x, base, -1.0);
            x += fw(F::Hand, size, p);
        }
        if i + 1 < parts.len() {
            let k = size / 19.0;
            swash(sh, &[(x + 2.0 * k, base + 2.0 * k), (x + 5.0 * k, base - 6.0 * k), (x + 8.5 * k, base - 14.0 * k)], 1.1 * k.max(0.8), ESP, seed + i as u32);
            x += 11.0 * k;
        }
    }
    x
}
