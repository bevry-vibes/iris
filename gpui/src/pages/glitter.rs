//! Page 3's stickers: IRIS spelled a letter at a time, each letter its own sticker, as a ransom
//! note is cut from different papers, and the pink ✻ as one more.
//!
//! Every piece is Iris's, in Iris's inks, but each is a different stock and face, tilted and
//! nudged off the line its own way: cut to its shape with a white vinyl rim (glitter, foil, or
//! the brand star printed solid), or a scrap of riso paper with its corners nicked in. Page 3
//! starts with `PICK`; a click on the stickers cuts IRIS again from the ten vetted sets in
//! `VARIANTS`, every letter changing, and while 02 lies open one letter at a time is cut anew
//! every few seconds; at least one letter is always glitter or foil. Each new sticker slaps down
//! onto the page (`swap_frame`). The rainbow belongs only to the light on the stickers: as the
//! light moves (the pointer over them, or the light going over them as 02 lands) the foil shifts
//! softly through the rainbow, glitter flakes tilted toward it flash, each its own pale colour of
//! the rainbow, and a few throw a small four-pointed glint; all of it kept quiet. Paper and ink
//! stickers wear a glitter varnish: clear at rest, under the light a faint rainbow sheen and a
//! third as many flakes catching it.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use tiny_skia::{FillRule, Path, Stroke, Transform};

use crate::meadow_kit::{blur, pixmap_from};
use crate::parts::*;
use crate::raster;
use crate::raster::Sheet;
use crate::riso::{self, ink, Img, Plate, Rgb8};

/// Where the stickers lie on page 3, all together (x, y, w, h): the light and the pointer work
/// in here.
pub const BOX: (f32, f32, f32, f32) = (8.0, 80.0, 214.0, 124.0);

const PAPER: Rgb8 = (245, 240, 237);
const SKY: Rgb8 = (118, 152, 214);
const KRAFT: Rgb8 = (195, 156, 122);
/// The white vinyl rim round a sticker cut to its shape, in points.
const RIM: f32 = 3.6;
/// One flake of glitter, in points.
const FLAKE: f32 = 2.0;

/// What a piece is made of.
#[derive(Clone, Copy, PartialEq)]
enum Stock {
    /// Glitter, its flakes tinted toward `tint` (none: silver).
    Glitter(Option<Rgb8>),
    /// Smooth holographic foil over a base colour.
    Foil(Rgb8),
    /// Riso-printed paper.
    Paper(Rgb8),
    /// Ink printed solid on white vinyl (the ✻ as the headlines print it).
    Ink(Rgb8),
    /// A petal as the garden's flower draws one: a pink plate printed off register, pinker
    /// hatching, and a rough outline that doesn't quite close.
    Petal,
}

/// What's on it.
#[derive(Clone, Copy)]
enum Glyph {
    Font(&'static [u8], f32, &'static str),
    Martian(f32, f32, f32, &'static str),
    Star(f32),
    Petal(f32),
}

/// One sticker: its letter, its stock, the ink it's printed or outlined in, whether it's cut to
/// its shape (else a nicked paper scrap, `seed` its cut) and outlined, how high its middle sits
/// on page 3 and its turn. Letters are laid left to right; the mark goes at the last letter's
/// top right corner.
#[derive(Clone, Copy)]
struct Spec {
    glyph: Glyph,
    stock: Stock,
    ink: Rgb8,
    shaped: bool,
    outline: bool,
    seed: u32,
    y: f32,
    deg: f32,
}

const LON: &[u8] = crate::letters::LONDRINA;
const KNE: &[u8] = crate::letters::KNEWAVE;
const MAN: &[u8] = crate::letters::MANSALVA;
const ESP: Rgb8 = ink::INK;
const PINK: Rgb8 = ink::PINK;

#[allow(clippy::too_many_arguments)]
const fn sp(glyph: Glyph, stock: Stock, ink: Rgb8, shaped: bool, outline: bool, seed: u32, y: f32, deg: f32) -> Spec {
    Spec { glyph, stock, ink, shaped, outline, seed, y, deg }
}

/// The ways IRIS can be cut, named: each is I, R, i, S and a mark.
pub const VARIANTS: [&str; 10] = [
    "Mixed bag",
    "All glitter",
    "Paper scraps",
    "Martian zine",
    "Bubble",
    "Marker hand",
    "Pink and sky",
    "Loud sizes",
    "Kraft and glitter",
    "Wordmark nod",
];

/// How IRIS is cut: for each of I, R, i and S, the set in `VARIANTS` its sticker comes from.
pub type Cut = [u8; 4];

/// Page 3's own IRIS: the I and the R of "Wordmark nod", the i and the S of "Martian zine",
/// and the pink star.
pub const PICK: Cut = [9, 9, 3, 3];

/// IRIS cut anew after a click (`n` counts the cuts, for variety): every letter from another
/// set, at least one of them glitter or foil.
pub fn recut_all(cut: Cut, n: u32) -> Cut {
    let mut to = cut;
    for k in 0..4 {
        to[k] = other(cut[k], n, k as u32);
    }
    keep_one_shining(cut, to, n)
}

/// One letter of IRIS cut anew (the one after `last`, by `n`), the rest kept: for the cuts that
/// come one letter at a time. At least one letter still shines.
pub fn recut_one(cut: Cut, n: u32, last: Option<usize>) -> (Cut, usize) {
    let mut k = (hash(n, 5, 6007) * 4.0) as usize % 4;
    if Some(k) == last {
        k = (k + 1 + (hash(n, 6, 6007) * 3.0) as usize % 3) % 4;
    }
    let mut to = cut;
    to[k] = other(cut[k], n, 7);
    if !(0..4).any(|j| shines(set(to[j] as usize)[j].stock)) {
        // It took away the last shine: this letter shines instead.
        if let Some(v) = (0..VARIANTS.len() as u8).find(|&v| v != cut[k] && shines(set(v as usize)[k].stock)) {
            to[k] = v;
        }
    }
    (to, k)
}

/// Another set than `v` for one letter.
fn other(v: u8, n: u32, salt: u32) -> u8 {
    let m = VARIANTS.len() as u32;
    let step = 1 + (hash(n, salt, 4111) * (m - 1) as f32) as u32 % (m - 1);
    ((v as u32 + step) % m) as u8
}

/// `to` with at least one letter that shines, every letter still changed from `from`.
fn keep_one_shining(from: Cut, mut to: Cut, n: u32) -> Cut {
    if !(0..4).any(|k| shines(set(to[k] as usize)[k].stock)) {
        let k = (hash(n, 9, 4111) * 4.0) as usize % 4;
        if let Some(v) = (0..VARIANTS.len() as u8).find(|&v| v != from[k] && shines(set(v as usize)[k].stock)) {
            to[k] = v;
        }
    }
    to
}

fn shines(st: Stock) -> bool {
    matches!(st, Stock::Glitter(_) | Stock::Foil(_))
}

/// The cut page 3 starts with (snapshots can ask for another: `IRIS_STICKER_PICK=9,9,3,3`).
pub fn first_cut() -> Cut {
    #[cfg(feature = "tooling")]
    if let Some(p) = std::env::var("IRIS_STICKER_PICK").ok().map(|v| v.split(',').filter_map(|x| x.trim().parse::<u8>().ok()).collect::<Vec<_>>()) {
        if p.len() == 4 {
            return [0, 1, 2, 3].map(|k| p[k].min(VARIANTS.len() as u8 - 1));
        }
    }
    PICK
}

/// Snapshots: a whole set from `VARIANTS`, mark and all.
fn whole_set() -> Option<usize> {
    #[cfg(feature = "tooling")]
    if let Some(v) = std::env::var("IRIS_STICKER_VARIANT").ok().and_then(|v| v.parse::<usize>().ok()) {
        return Some(v.min(VARIANTS.len() - 1));
    }
    None
}

/// The pieces of `cut`: its four letters, then the pink star.
fn specs(cut: Cut) -> [Spec; 5] {
    if let Some(v) = whole_set().filter(|_| cut == first_cut()) {
        return set(v);
    }
    let star = set(0)[4];
    [set(cut[0] as usize)[0], set(cut[1] as usize)[1], set(cut[2] as usize)[2], set(cut[3] as usize)[3], star]
}

/// IRIS and its mark in set `v` of `VARIANTS`, left to right, the mark last so it lies on top.
fn set(v: usize) -> [Spec; 5] {
    use Glyph::{Font, Martian, Petal, Star};
    use Stock::{Foil, Glitter, Ink, Paper};
    let star_pink = sp(Star(17.0), Ink(PINK), ESP, true, false, 53, 0.0, 10.0);
    let star_esp = sp(Star(16.0), Ink(ESP), ESP, true, false, 53, 0.0, -8.0);
    let petal = sp(Petal(34.0), Stock::Petal, ESP, true, false, 59, 0.0, 28.0);
    match v {
        1 => [
            sp(Font(LON, 80.0, "I"), Glitter(Some(PINK)), ESP, true, true, 11, 146.0, -5.0),
            sp(Font(KNE, 62.0, "R"), Glitter(None), ESP, true, true, 23, 142.0, 6.0),
            sp(Font(LON, 64.0, "i"), Glitter(Some(SKY)), ESP, true, true, 37, 150.0, -3.0),
            sp(Font(KNE, 66.0, "S"), Glitter(Some(PINK)), ESP, true, true, 41, 143.0, 7.0),
            star_esp,
        ],
        2 => [
            sp(Martian(64.0, 800.0, 90.0, "I"), Paper(PAPER), ESP, false, false, 11, 144.0, -6.0),
            sp(Font(LON, 66.0, "R"), Paper(ESP), PAPER, false, false, 23, 140.0, 4.0),
            sp(Font(KNE, 58.0, "i"), Paper(SKY), ESP, false, false, 37, 150.0, -5.0),
            sp(Font(MAN, 68.0, "S"), Paper(PINK), PAPER, false, false, 41, 142.0, 7.0),
            petal,
        ],
        3 => [
            sp(Martian(66.0, 800.0, 112.0, "I"), Paper(ESP), PAPER, false, false, 11, 145.0, -5.0),
            sp(Martian(56.0, 300.0, 75.0, "R"), Glitter(None), ESP, true, true, 23, 141.0, 5.0),
            sp(Martian(60.0, 700.0, 100.0, "i"), Paper(PINK), ESP, false, false, 37, 150.0, -4.0),
            sp(Martian(62.0, 500.0, 90.0, "S"), Foil(SKY), ESP, true, true, 41, 142.0, 6.0),
            star_pink,
        ],
        4 => [
            sp(Font(KNE, 70.0, "I"), Glitter(None), ESP, true, true, 11, 145.0, -6.0),
            sp(Font(KNE, 60.0, "R"), Paper(PINK), PAPER, false, false, 23, 141.0, 5.0),
            sp(Font(KNE, 64.0, "i"), Glitter(Some(SKY)), ESP, true, true, 37, 150.0, -3.0),
            sp(Font(KNE, 62.0, "S"), Paper(KRAFT), ESP, false, false, 41, 142.0, 7.0),
            sp(Star(17.0), Glitter(Some(PINK)), ESP, true, false, 53, 0.0, 10.0),
        ],
        5 => [
            sp(Font(MAN, 72.0, "I"), Paper(KRAFT), ESP, false, false, 11, 145.0, -6.0),
            sp(Font(MAN, 66.0, "R"), Glitter(Some(PINK)), ESP, true, true, 23, 141.0, 5.0),
            sp(Font(CAVEAT, 66.0, "i"), Paper(PAPER), ESP, false, false, 37, 150.0, -4.0),
            sp(Font(MAN, 70.0, "S"), Foil(SKY), ESP, true, true, 41, 142.0, 6.0),
            petal,
        ],
        6 => [
            sp(Font(LON, 74.0, "I"), Paper(PINK), PAPER, false, false, 11, 145.0, -5.0),
            sp(Martian(56.0, 800.0, 100.0, "R"), Glitter(Some(SKY)), ESP, true, true, 23, 141.0, 5.0),
            sp(Font(KNE, 62.0, "i"), Foil(PINK), ESP, true, true, 37, 150.0, -4.0),
            sp(Font(MAN, 68.0, "S"), Paper(SKY), PAPER, false, false, 41, 142.0, 7.0),
            star_esp,
        ],
        7 => [
            sp(Font(LON, 92.0, "I"), Glitter(None), ESP, true, true, 11, 144.0, -7.0),
            sp(Martian(40.0, 800.0, 100.0, "R"), Paper(PINK), PAPER, false, false, 23, 156.0, 8.0),
            sp(Font(KNE, 72.0, "i"), Foil(SKY), ESP, true, true, 37, 146.0, -3.0),
            sp(Font(LON, 58.0, "S"), Paper(ESP), PAPER, false, false, 41, 150.0, 6.0),
            star_pink,
        ],
        8 => [
            sp(Martian(62.0, 800.0, 90.0, "I"), Paper(KRAFT), ESP, false, false, 11, 145.0, -6.0),
            sp(Font(MAN, 66.0, "R"), Paper(KRAFT), PINK, false, false, 23, 141.0, 5.0),
            sp(Font(KNE, 64.0, "i"), Glitter(None), ESP, true, true, 37, 150.0, -4.0),
            sp(Font(LON, 64.0, "S"), Paper(KRAFT), ESP, false, false, 41, 142.0, 7.0),
            sp(Star(17.0), Glitter(Some(PINK)), ESP, true, false, 53, 0.0, 10.0),
        ],
        9 => [
            sp(Font(LON, 76.0, "I"), Paper(ESP), PAPER, false, false, 11, 145.0, -5.0),
            sp(Font(MAN, 64.0, "R"), Paper(PAPER), PINK, false, false, 23, 141.0, 5.0),
            sp(Font(KNE, 52.0, "i"), Glitter(Some(PINK)), ESP, true, true, 37, 152.0, -4.0),
            sp(Font(LON, 66.0, "S"), Glitter(Some(SKY)), ESP, true, true, 41, 142.0, 7.0),
            petal,
        ],
        _ => [
            sp(Martian(70.0, 800.0, 90.0, "I"), Glitter(None), ESP, true, true, 11, 146.0, -6.0),
            sp(Martian(54.0, 800.0, 100.0, "R"), Paper(PINK), PAPER, false, false, 23, 140.0, 5.0),
            sp(Font(KNE, 62.0, "i"), Foil(SKY), ESP, true, true, 37, 152.0, -4.0),
            sp(Font(MAN, 70.0, "S"), Paper(KRAFT), ESP, false, false, 41, 143.0, 7.0),
            star_pink,
        ],
    }
}

/// One sticker made at one scale: its canvas, how it lies with no light on it, and what the
/// light reads.
/// The baked bitmaps of one sticker, independent of where it sits on page 3 (except Glitter,
/// whose rest-light shading depends on `local`). Shared via `Arc` so unchanged letters and the
/// star are never re-baked during 1-letter auto-swaps.
struct PieceArt {
    stock: Stock,
    /// Canvas size in points, and in pixels.
    w: f32,
    h: f32,
    pw: u32,
    ph: u32,
    rest: tiny_skia::Pixmap,
    shadow: tiny_skia::Pixmap,
    /// Coverage of the whole piece, and of the part that takes the light (glitter or foil).
    die: Vec<u8>,
    body: Vec<u8>,
}

struct Piece {
    art: Arc<PieceArt>,
    /// From its canvas to page 3.
    local: Transform,
}

impl std::ops::Deref for Piece {
    type Target = PieceArt;
    fn deref(&self) -> &PieceArt {
        &self.art
    }
}

fn glyph_path(g: Glyph) -> Option<Path> {
    match g {
        Glyph::Font(font, size, t) => raster::text_path(font, size, t, 0.0, 0.0, 0.0),
        Glyph::Martian(size, wght, wdth, t) => martian_path(t, size, wght, wdth, 0.0, 0.0, 0.0),
        // One path for its bounds and its die-cut; it's filled part by part (`fill_glyph`).
        Glyph::Star(r) => {
            let mut b = tiny_skia::PathBuilder::new();
            for p in crate::star::parts(0.0, 0.0, r) {
                b.push_path(&p);
            }
            b.finish()
        }
        Glyph::Petal(l) => petal_path(&petal_pts(l), true, usize::MAX),
    }
}

/// Fills a glyph into a mask. The brand star's hub and spokes wind opposite ways, so each is
/// filled on its own (as `star.rs` does) or their overlaps would print as holes.
fn fill_glyph(m: &mut tiny_skia::Mask, g: Glyph, path: &Path, tf: Transform) {
    match g {
        Glyph::Star(r) => {
            for p in crate::star::parts(0.0, 0.0, r) {
                m.fill_path(&p, FillRule::Winding, true, tf);
            }
        }
        // The die-cut takes in the pink plate where it prints off register (`PETAL_OFF`).
        Glyph::Petal(_) => {
            m.fill_path(path, FillRule::Winding, true, tf);
            m.fill_path(path, FillRule::Winding, true, tf.pre_translate(PETAL_OFF.0, PETAL_OFF.1));
        }
        _ => m.fill_path(path, FillRule::Winding, true, tf),
    }
}

/// How far the petal's pink plate lands off its pen line.
const PETAL_OFF: (f32, f32) = (-1.3, -1.0);

/// The petal Iris lets go of on Done (`setup_sky::scribble_petal_img`, its first shape) at
/// `l` points long: round at the top, narrowing to where it left the flower, a little wobbly.
fn petal_pts(l: f32) -> Vec<(f32, f32)> {
    let (len, wid) = (13.0f32, 6.4f32);
    let k = l / len;
    let n = 14;
    (0..n)
        .map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            let taper = 0.55 + 0.45 * (1.0 + a.cos()) * 0.5;
            let j = (hash(i as u32, 3, 9100) - 0.5) * 0.7;
            ((a.sin() * wid * 0.5 * taper + j) * k, (-a.cos() * len * 0.5 + j * 0.6) * k)
        })
        .collect()
}

/// The petal's outline through its points, smoothed; open (`upto` short of the end) for the pen
/// line that doesn't close.
fn petal_path(pts: &[(f32, f32)], close: bool, upto: usize) -> Option<Path> {
    let mut b = tiny_skia::PathBuilder::new();
    b.move_to(pts[0].0, pts[0].1);
    for k in 1..upto.min(pts.len()) {
        let ((x, y), (px, py)) = (pts[k], pts[k - 1]);
        b.quad_to(px, py, (px + x) * 0.5, (py + y) * 0.5);
    }
    if close {
        b.close();
    }
    b.finish()
}

/// A piece's canvas: its glyph, where the glyph sits on it, and its size in points.
fn canvas(spec: &Spec) -> Option<(Path, Transform, f32, f32)> {
    let path = glyph_path(spec.glyph)?;
    let b = path.bounds();
    let (pad_x, pad_y) = if spec.shaped { (RIM + 4.0, RIM + 4.0) } else { (b.width() * 0.2 + 5.0, b.height() * 0.1 + 6.0) };
    let (w, h) = ((b.width() + 2.0 * pad_x).ceil(), (b.height() + 2.0 * pad_y).ceil());
    Some((path, Transform::from_translate(pad_x - b.left(), pad_y - b.top()), w, h))
}

/// Where each piece goes on page 3: the letters left to right, each tucked a little under the
/// one before, the star at the last one's top right, the whole lot centred on the page; a wide
/// cut is tucked tighter so it never runs off the page.
fn layout(specs: &[Spec; 5]) -> Vec<Transform> {
    let sizes: Vec<(f32, f32)> = specs.iter().map(|s| canvas(s).map_or((0.0, 0.0), |c| (c.2, c.3))).collect();
    // The letters' left edges from 0 at `tuck`, and how far the group reaches right.
    let place = |tuck: f32| {
        let mut x = 0.0;
        let xs: Vec<f32> = sizes[..4].iter().map(|z| {
            let at = x;
            x += z.0 * tuck;
            at
        }).collect();
        let last = xs[3] + sizes[3].0;
        let star = xs[3] + sizes[3].0 * 0.92 + sizes[4].0 / 2.0;
        (xs, last.max(star))
    };
    let mut tuck = 0.84;
    let (mut xs, mut reach) = place(tuck);
    while reach > 204.0 && tuck > 0.62 {
        tuck -= 0.02;
        (xs, reach) = place(tuck);
    }
    let left = 113.0 - reach / 2.0;
    let mut out = Vec::new();
    for (k, sp) in specs.iter().enumerate() {
        let (w, h) = sizes[k];
        let (cx, cy) = if k < 4 {
            (left + xs[k] + w / 2.0, sp.y)
        } else {
            (left + xs[3] + sizes[3].0 * 0.92, specs[3].y - sizes[3].1 / 2.0 + 6.0)
        };
        out.push(Transform::from_translate(cx - w / 2.0, cy - h / 2.0).pre_concat(Transform::from_rotate_at(sp.deg, w / 2.0, h / 2.0)));
    }
    out
}

/// A paper scrap round a `w`×`h` box: its corners nicked in, sometimes a notch top or bottom.
fn scrap_path(w: f32, h: f32, seed: u32) -> Option<Path> {
    let j = |k: u32, max: f32| hash(seed, k, 77) * max;
    let mut pts = vec![(j(1, 0.1) * w, j(2, 0.12) * h), ((1.0 - j(3, 0.1)) * w, j(4, 0.08) * h), ((1.0 - j(5, 0.06)) * w, (1.0 - j(6, 0.12)) * h), (j(7, 0.08) * w, (1.0 - j(8, 0.08)) * h)];
    if hash(seed, 9, 77) < 0.5 {
        pts.insert(1, ((0.4 + 0.2 * hash(seed, 10, 77)) * w, j(11, 0.07) * h));
    }
    if hash(seed, 12, 77) < 0.4 {
        let n = pts.len();
        pts.insert(n - 1, ((0.3 + 0.4 * hash(seed, 13, 77)) * w, (1.0 - j(14, 0.06)) * h));
    }
    let mut b = tiny_skia::PathBuilder::new();
    b.move_to(pts[0].0, pts[0].1);
    for p in &pts[1..] {
        b.line_to(p.0, p.1);
    }
    b.close();
    b.finish()
}

fn make(spec: &Spec, local: Transform, s: f32) -> Option<Arc<PieceArt>> {
    let (path, glyph_at, w, h) = canvas(spec)?;
    let plate = Plate { w, h, scale: s };
    let (pw, ph) = plate.px();
    let n = (pw * ph) as usize;
    let to_px = plate.transform();
    let mut fill_m = plate.mask();
    fill_glyph(&mut fill_m, spec.glyph, &path, to_px.pre_concat(glyph_at));
    let fill: Vec<f32> = fill_m.data().iter().map(|&a| a as f32 / 255.0).collect();
    let mut rest = vec![0u8; n * 4];
    let mut die = vec![0u8; n];
    let mut body = vec![0u8; n];
    let rest_light = Light { x: 226.0 * 0.9, y: -60.0, z: 170.0, k: 0.55 };
    // The light at rest, in this canvas.
    let rest_here = light_in(&rest_light, &local);
    if spec.shaped {
        // Cut round the glyph: the rim, then the stock filling the glyph, outlined in ink.
        let on: Vec<bool> = fill.iter().map(|&a| a > 0.5).collect();
        let d = distance(&on, pw as usize, ph as usize);
        let st = Stroke { width: 1.3, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
        let outline = path.stroke(&st, s).filter(|_| spec.outline).map(|o| {
            let mut m = plate.mask();
            m.fill_path(&o, FillRule::Winding, true, to_px.pre_concat(glyph_at));
            riso::print(&plate, spec.ink, spec.seed as i64, &m, 1.0)
        });
        // Ink printed through the screen, for a solid mark; the petal's plate, hatching and
        // pen line.
        let printed = match spec.stock {
            Stock::Ink(c) => Some(riso::print(&plate, c, spec.seed as i64, &fill_m, 1.0)),
            Stock::Petal => Some(petal_print(spec.glyph, glyph_at, &plate, spec.seed)),
            _ => None,
        };
        for i in 0..n {
            let rim = cover(RIM * s - d[i]).max(fill[i]);
            if rim <= 0.0 {
                continue;
            }
            let (x, y) = (((i as u32 % pw) as f32 + 0.5) / s, ((i as u32 / pw) as f32 + 0.5) / s);
            let mut acc = [0f32; 4];
            let edge = ((RIM * s - d[i]) / (1.2 * s)).clamp(0.0, 1.0);
            let v = 238.0 + 12.0 * edge;
            over(&mut acc, [v, v - 2.0, v - 5.0], 1.0);
            over(&mut acc, stock_rest(spec.stock, x, y, &rest_here), fill[i]);
            if let Some(p) = &printed {
                let a = p[i * 4 + 3] as f32 / 255.0;
                over(&mut acc, [p[i * 4] as f32, p[i * 4 + 1] as f32, p[i * 4 + 2] as f32], a);
            }
            if let Some(o) = &outline {
                let a = o[i * 4 + 3] as f32 / 255.0;
                over(&mut acc, [o[i * 4] as f32, o[i * 4 + 1] as f32, o[i * 4 + 2] as f32], a);
            }
            put(&mut rest, i, acc, rim);
            die[i] = (rim * 255.0) as u8;
            body[i] = if matches!(spec.stock, Stock::Glitter(_) | Stock::Foil(_)) { (fill[i] * 255.0) as u8 } else { 0 };
        }
    } else {
        // A scrap of printed paper, the letter printed on it.
        let scrap = scrap_path(w, h, spec.seed)?;
        let mut m = plate.mask();
        m.fill_path(&scrap, FillRule::Winding, true, to_px);
        let paper = match spec.stock {
            Stock::Paper(c) => c,
            _ => PAPER,
        };
        let sheet = riso::print(&plate, paper, spec.seed as i64 + 5, &m, 1.0);
        let letter = riso::print(&plate, spec.ink, spec.seed as i64 + 9, &fill_m, 1.0);
        let m = m.data();
        for i in 0..n {
            let a = m[i] as f32 / 255.0;
            if a <= 0.0 {
                continue;
            }
            let mut acc = [0f32; 4];
            // Paper under its print, so the screen's specks show paper, not the page.
            over(&mut acc, [paper.0 as f32 * 0.9 + 25.0, paper.1 as f32 * 0.9 + 25.0, paper.2 as f32 * 0.9 + 25.0], 1.0);
            over(&mut acc, [sheet[i * 4] as f32, sheet[i * 4 + 1] as f32, sheet[i * 4 + 2] as f32], sheet[i * 4 + 3] as f32 / 255.0);
            over(&mut acc, [letter[i * 4] as f32, letter[i * 4 + 1] as f32, letter[i * 4 + 2] as f32], letter[i * 4 + 3] as f32 / 255.0);
            put(&mut rest, i, acc, a);
            die[i] = m[i];
        }
    }
    // Two shadows lift it off the page: a tight one, and a soft one further down.
    let shadow_of = |blur_pt: f32, alpha: f32| {
        let rgba: Vec<u8> = die.iter().flat_map(|&d| [40u8, 30, 24, (d as f32 * alpha) as u8]).collect();
        let mut pm = pixmap_from(&rgba, pw, ph);
        blur(&mut pm, blur_pt * s);
        pm
    };
    let tight = shadow_of(0.5, 0.32);
    let soft = shadow_of(2.4, 0.2);
    let mut both = tiny_skia::Pixmap::new(pw, ph)?;
    both.draw_pixmap(0, 0, soft.as_ref(), &Default::default(), Transform::from_translate(1.2 * s, 2.6 * s), None);
    both.draw_pixmap(0, 0, tight.as_ref(), &Default::default(), Transform::from_translate(0.4 * s, 0.8 * s), None);
    let rest_pm = pixmap_from(&rest, pw, ph);
    Some(Arc::new(PieceArt { stock: spec.stock, w, h, pw, ph, rest: rest_pm, shadow: both, die, body }))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ArtKey {
    slot: u8,
    variant: u8,
    s_bits: u32,
    /// Non-zero only for `Stock::Glitter` (whose baked rest sheen depends on placement).
    local_bits: [u32; 6],
}

fn make_cached(slot: usize, variant: u8, spec: &Spec, local: Transform, s: f32) -> Option<Piece> {
    let local_bits = if matches!(spec.stock, Stock::Glitter(_)) {
        [local.sx.to_bits(), local.ky.to_bits(), local.kx.to_bits(), local.sy.to_bits(), local.tx.to_bits(), local.ty.to_bits()]
    } else {
        [0; 6]
    };
    let key = ArtKey { slot: slot as u8, variant, s_bits: s.to_bits(), local_bits };
    if let Some(art) = PIECE_ART.with(|m| m.borrow().get(&key).cloned()) {
        return Some(Piece { art, local });
    }
    let art = make(spec, local, s)?;
    PIECE_ART.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 96 {
            m.clear();
        }
        m.insert(key, art.clone());
    });
    Some(Piece { art, local })
}

fn put(rest: &mut [u8], i: usize, acc: [f32; 4], alpha: f32) {
    let a = acc[3].max(1e-4);
    for k in 0..3 {
        rest[i * 4 + k] = (acc[k] / a).clamp(0.0, 255.0) as u8;
    }
    rest[i * 4 + 3] = (alpha * 255.0) as u8;
}

/// The stickers at scale `s`, made once and kept (reusing individual `PieceArt` across cuts).
fn pieces(s: f32, cut: Cut) -> Rc<Vec<Piece>> {
    if let Some(hit) = MADE.with(|m| m.borrow().iter().find(|t| t.0 == s && t.1 == cut).map(|t| t.2.clone())) {
        return hit;
    }
    let sp = specs(cut);
    let at = layout(&sp);
    let ov = whole_set().filter(|_| cut == first_cut());
    let vars: [u8; 5] = match ov {
        Some(v) => [v as u8; 5],
        None => [cut[0], cut[1], cut[2], cut[3], 0],
    };
    let made = Rc::new(
        (0..5)
            .filter_map(|k| make_cached(k, vars[k], &sp[k], at[k], s))
            .collect::<Vec<_>>(),
    );
    MADE.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= 6 {
            m.remove(0);
        }
        m.push((s, cut, made.clone()));
    });
    made
}

thread_local! {
    static MADE: RefCell<Vec<(f32, Cut, Rc<Vec<Piece>>)>> = const { RefCell::new(Vec::new()) };
    static PIECE_ART: RefCell<std::collections::HashMap<ArtKey, Arc<PieceArt>>> = RefCell::new(std::collections::HashMap::new());
}

/// Whether page 3's point (`x`, `y`) is on one of `cut`'s stickers (not the page between
/// them): a click there cuts IRIS again.
pub fn on_sticker(cut: Cut, x: f32, y: f32) -> bool {
    let ps = MADE.with(|m| m.borrow().iter().rev().find(|t| t.1 == cut).map(|t| t.2.clone())).unwrap_or_else(|| pieces(1.0, cut));
    ps.iter().any(|p| {
        let Some(inv) = p.local.invert() else { return false };
        let mut pt = tiny_skia::Point::from_xy(x, y);
        inv.map_points(std::slice::from_mut(&mut pt));
        if pt.x < 0.0 || pt.y < 0.0 || pt.x >= p.w || pt.y >= p.h {
            return false;
        }
        let k = p.pw as f32 / p.w;
        let (mx, my) = (((pt.x * k) as u32).min(p.pw - 1), ((pt.y * k) as u32).min(p.ph - 1));
        p.die[(my * p.pw + mx) as usize] > 0
    })
}

/// Lays `cut`'s stickers, shadows first, on page 3's sheet.
pub fn lay(sh: &mut Sheet, s: f32, cut: Cut) {
    let ps = pieces(s, cut);
    for p in ps.iter() {
        sh.pixmap_at(&p.shadow, p.w, p.h, p.local, 1.0, tiny_skia::FilterQuality::Bilinear);
        sh.pixmap_at(&p.rest, p.w, p.h, p.local, 1.0, tiny_skia::FilterQuality::Bilinear);
    }
}

// MARK: - Cutting

/// Distance from every pixel to the nearest one in `on` (chamfer, 5×5: close to round).
fn distance(on: &[bool], w: usize, h: usize) -> Vec<f32> {
    let big = 1e9f32;
    let mut d: Vec<f32> = on.iter().map(|&b| if b { 0.0 } else { big }).collect();
    let (a, b, c) = (1.0f32, std::f32::consts::SQRT_2, 5f32.sqrt());
    let fwd: [(i32, i32, f32); 8] = [(-1, 0, a), (0, -1, a), (-1, -1, b), (1, -1, b), (-1, -2, c), (1, -2, c), (-2, -1, c), (2, -1, c)];
    let bwd: [(i32, i32, f32); 8] = [(1, 0, a), (0, 1, a), (1, 1, b), (-1, 1, b), (1, 2, c), (-1, 2, c), (2, 1, c), (-2, 1, c)];
    let (wi, hi) = (w as i32, h as i32);
    let mut pass = |order: &mut dyn Iterator<Item = (i32, i32)>, ks: &[(i32, i32, f32); 8]| {
        for (x, y) in order {
            let i = (y * wi + x) as usize;
            let mut v = d[i];
            for &(dx, dy, k) in ks {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < wi && ny < hi {
                    v = v.min(d[(ny * wi + nx) as usize] + k);
                }
            }
            d[i] = v;
        }
    };
    pass(&mut (0..hi).flat_map(|y| (0..wi).map(move |x| (x, y))), &fwd);
    pass(&mut (0..hi).rev().flat_map(|y| (0..wi).rev().map(move |x| (x, y))), &bwd);
    d
}

fn cover(edge: f32) -> f32 {
    (edge + 0.5).clamp(0.0, 1.0)
}

/// `rgb` at `a` laid over `acc` (premultiplied, alpha last).
fn over(acc: &mut [f32; 4], rgb: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    for k in 0..3 {
        acc[k] = rgb[k] * a + acc[k] * (1.0 - a);
    }
    acc[3] = a + acc[3] * (1.0 - a);
}

// MARK: - Glitter and foil

fn hash(a: u32, b: u32, c: u32) -> f32 {
    let mut v = a.wrapping_mul(374761393) ^ b.wrapping_mul(668265263) ^ c.wrapping_mul(2246822519);
    v = (v ^ (v >> 13)).wrapping_mul(1274126177);
    (v ^ (v >> 16)) as f32 / u32::MAX as f32
}

/// The flake at canvas point (`x`, `y`): how much of it is flake (not the dark gap between),
/// its tilt, its own shade and hue, and its cell.
struct Flake {
    on: f32,
    tilt: (f32, f32),
    shade: f32,
    hue: f32,
    cell: (i32, i32),
}

fn flake(x: f32, y: f32) -> Flake {
    let row = (y / (FLAKE * 0.87)).floor();
    let shift = if (row as i32) & 1 == 1 { FLAKE * 0.5 } else { 0.0 };
    let col = ((x + shift) / FLAKE).floor();
    let (ci, cj) = (col as i32, row as i32);
    let (ui, uj) = (ci as u32, cj as u32);
    let jx = (hash(ui, uj, 1) - 0.5) * 0.22 * FLAKE;
    let jy = (hash(ui, uj, 2) - 0.5) * 0.22 * FLAKE;
    let cx = col * FLAKE - shift + FLAKE * 0.5 + jx;
    let cy = row * FLAKE * 0.87 + FLAKE * 0.435 + jy;
    let r = FLAKE * (0.42 + 0.12 * hash(ui, uj, 3));
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
    let on = ((r - d) / 0.35 + 0.5).clamp(0.0, 1.0);
    let ang = hash(ui, uj, 4) * std::f32::consts::TAU;
    let t = 0.12 + 0.62 * hash(ui, uj, 5);
    Flake { on, tilt: (t * ang.cos(), t * ang.sin()), shade: hash(ui, uj, 6), hue: hash(ui, uj, 7), cell: (ci, cj) }
}

/// Where the light is (points over a canvas; `z` how high above it), and how strong.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub k: f32,
}

/// The light on page 3 as a piece's canvas (`local`: canvas to page) sees it.
fn light_in(l: &Light, local: &Transform) -> Light {
    let mut p = tiny_skia::Point::from_xy(l.x, l.y);
    if let Some(inv) = local.invert() {
        inv.map_points(std::slice::from_mut(&mut p));
    }
    Light { x: p.x, y: p.y, ..*l }
}

/// How brightly a surface tilted `tilt` at (`x`, `y`) throws `l` back at someone looking
/// straight down: a hard specular flash.
fn flash(tilt: (f32, f32), x: f32, y: f32, l: &Light) -> f32 {
    let (lx, ly, lz) = (l.x - x, l.y - y, l.z);
    let ll = (lx * lx + ly * ly + lz * lz).sqrt();
    let (hx, hy, hz) = (lx / ll, ly / ll, lz / ll + 1.0);
    let hl = (hx * hx + hy * hy + hz * hz).sqrt();
    let (nx, ny, nz) = (tilt.0, tilt.1, 1.0);
    let nl = (nx * nx + ny * ny + nz * nz).sqrt();
    let c = ((nx * hx + ny * hy + nz * hz) / (hl * nl)).max(0.0);
    let c2 = c * c;
    let c4 = c2 * c2;
    let c8 = c4 * c4;
    let c16 = c8 * c8;
    c16 * c16 * c16
}

/// The holographic colours, Iris's own: pink, blush, paper, pale sky, sky, lilac, and round.
fn holo(t: f32) -> [f32; 3] {
    const STOPS: [[f32; 3]; 6] = [
        [236.0, 110.0, 176.0],
        [247.0, 190.0, 218.0],
        [248.0, 244.0, 240.0],
        [192.0, 212.0, 242.0],
        [118.0, 152.0, 214.0],
        [196.0, 170.0, 230.0],
    ];
    let t = t.rem_euclid(1.0) * 6.0;
    let i = t.floor() as usize % 6;
    let f = t - t.floor();
    let f = f * f * (3.0 - 2.0 * f);
    let (a, b) = (STOPS[i], STOPS[(i + 1) % 6]);
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * f)
}

/// A soft rainbow at `t` round the colour wheel: every hue, pale enough to sit on paper.
fn rainbow(t: f32) -> [f32; 3] {
    let a = t.rem_euclid(1.0) * std::f32::consts::TAU;
    let third = std::f32::consts::TAU / 3.0;
    [0.0, -third, -2.0 * third].map(|o| 255.0 * (0.6 + 0.4 * (0.5 + 0.5 * (a + o).cos())))
}

fn rgbf(c: Rgb8) -> [f32; 3] {
    [c.0 as f32, c.1 as f32, c.2 as f32]
}

/// A stock as it lies under the room's light.
fn stock_rest(stock: Stock, x: f32, y: f32, l: &Light) -> [f32; 3] {
    match stock {
        Stock::Glitter(tint) => {
            let f = flake(x, y);
            let base = tint.map(rgbf);
            let gap = match base {
                Some(b) => [b[0] * 0.6, b[1] * 0.6, b[2] * 0.6],
                None => [150.0, 146.0, 156.0],
            };
            let v = 188.0 + 62.0 * f.shade;
            let flake_c = match base {
                Some(b) => [0, 1, 2].map(|k| b[k] + (255.0 - b[k]) * 0.45 * f.shade),
                None => {
                    let t = holo(f.hue + x * 0.01);
                    [0, 1, 2].map(|k| v + (t[k] - v) * 0.32)
                }
            };
            let sparkle = if hash(f.cell.0 as u32, f.cell.1 as u32, 8) < 0.08 { 0.7 } else { 0.0 };
            let fl = (flash(f.tilt, x, y, l) * l.k).max(sparkle).min(1.0);
            let c = [0, 1, 2].map(|k| flake_c[k] + (255.0 - flake_c[k]) * fl);
            [0, 1, 2].map(|k| gap[k] + (c[k] - gap[k]) * f.on)
        }
        Stock::Foil(base) => {
            // Silvered colour with fine diffraction lines and a soft rainbow lean.
            let b = rgbf(base);
            let t = holo(0.55 + x * 0.012 - y * 0.008);
            let lines = 1.0 + 0.05 * ((x * 0.9 + y * 0.35) * 5.0).sin();
            [0, 1, 2].map(|k| ((b[k] * 0.55 + 255.0 * 0.2 + t[k] * 0.25) * lines).min(255.0))
        }
        Stock::Paper(c) => rgbf(c),
        // White vinyl under what's printed on it.
        Stock::Ink(_) | Stock::Petal => [250.0, 248.0, 244.0],
    }
}

/// The petal printed: a pink plate a point off register, raspberry hatching across it, and an
/// espresso pen line round it that leaves a gap.
/// The petal printed like the ones Iris lets go of on Done: a pink plate off register, a crayon
/// zigzag in espresso, and a pen line that doesn't close.
fn petal_print(g: Glyph, glyph_at: Transform, plate: &Plate, seed: u32) -> Vec<u8> {
    let Glyph::Petal(l) = g else { return Vec::new() };
    let k = l / 13.0;
    let pts = petal_pts(l);
    let (pw, ph) = plate.px();
    let to_px = plate.transform().pre_concat(glyph_at);
    let mut out = tiny_skia::Pixmap::new(pw, ph).unwrap();
    let mut lay = |rgba: Vec<u8>| {
        out.draw_pixmap(0, 0, pixmap_from(&rgba, pw, ph).as_ref(), &Default::default(), Transform::identity(), None);
    };
    let mut m = plate.mask();
    if let Some(p) = petal_path(&pts, true, usize::MAX) {
        m.fill_path(&p, FillRule::Winding, true, to_px.pre_translate(PETAL_OFF.0, PETAL_OFF.1));
    }
    lay(riso::print(plate, PINK, seed as i64, &m, 1.0));
    let pen = |w: f32| Stroke { width: w, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    // The crayon: one back-and-forth scribble down the petal, level like lines of handwriting.
    let (len, wid) = (13.0 * k, 6.4 * k);
    let rows = 7;
    let mut hb = tiny_skia::PathBuilder::new();
    for r in 0..rows {
        let y = -len * 0.34 + r as f32 * (len * 0.6 / (rows - 1) as f32);
        let taper = 0.55 + 0.45 * (0.5 - y / len);
        let half = wid * 0.36 * taper;
        let (a, b) = if r % 2 == 0 { (-half, half) } else { (half, -half) };
        if r == 0 {
            hb.move_to(a, y);
        } else {
            hb.line_to(a, y);
        }
        hb.line_to(b, y + 0.5 * k);
    }
    let mut ink = plate.mask();
    if let Some(h) = hb.finish().and_then(|h| h.stroke(&pen(0.95), 1.0)) {
        ink.fill_path(&h, FillRule::Winding, true, to_px);
    }
    // The pen line, left open at the end.
    if let Some(o) = petal_path(&pts, false, pts.len() - 2).and_then(|o| o.stroke(&pen(1.6), 1.0)) {
        ink.fill_path(&o, FillRule::Winding, true, to_px);
    }
    lay(riso::print(plate, ESP, seed as i64 + 2, &ink, 0.92));
    out.pixels().iter().flat_map(|c| {
        let c = c.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect()
}

// MARK: - Cutting IRIS anew

/// Between one changing letter and the next.
const STAGGER: f32 = 0.07;
/// The old sticker peeling up and away.
const LIFT: f32 = 0.16;
/// The new one coming down and pressing flat.
const SLAP: f32 = 0.36;
/// The letters that stay sliding to their new places.
const SLIDE: f32 = 0.42;

/// When each letter that changes from `from` to `to` starts (seconds; None: it stays).
fn delays(from: Cut, to: Cut) -> [Option<f32>; 4] {
    let mut rank = 0.0;
    [0, 1, 2, 3].map(|k| {
        (from[k] != to[k]).then(|| {
            let d = rank * STAGGER;
            rank += 1.0;
            d
        })
    })
}

/// How long cutting `from` into `to` takes, in seconds.
pub fn swap_takes(from: Cut, to: Cut) -> f64 {
    let last = delays(from, to).iter().flatten().fold(0.0f32, |a, &d| a.max(d));
    (last + LIFT * 0.6 + SLAP).max(SLIDE) as f64
}

fn lerp_t(a: Transform, b: Transform, k: f32) -> Transform {
    let l = |x: f32, y: f32| x + (y - x) * k;
    Transform::from_row(l(a.sx, b.sx), l(a.ky, b.ky), l(a.kx, b.kx), l(a.sy, b.sy), l(a.tx, b.tx), l(a.ty, b.ty))
}

/// Page 3's stickers `t` seconds into cutting `from` into `to`, as one picture laid over the
/// bare page, and where it goes on page 3 (x, y, w, h). Each letter that changes peels up and
/// away, and its new sticker comes down big and turned and slaps flat, one after another, its
/// shadow tightening as it lands; the letters that stay (and the star) slide to their places.
pub fn swap_frame(from: Cut, to: Cut, t: f32, s: f32) -> Option<(Img, f32, f32, f32, f32)> {
    let (old, new) = (pieces(s, from), pieces(s, to));
    if old.len() != 5 || new.len() != 5 {
        return None;
    }
    let (x0, y0, bw, bh) = (BOX.0 - 16.0, BOX.1 - 24.0, BOX.2 + 32.0, BOX.3 + 48.0);
    let (ow, oh) = ((bw * s).ceil() as u32, (bh * s).ceil() as u32);
    let mut pm = tiny_skia::Pixmap::new(ow, oh)?;
    let base = Transform::from_scale(s, s).pre_translate(-x0, -y0);
    #[allow(clippy::too_many_arguments)]
    let draw = |pm: &mut tiny_skia::Pixmap, p: &Piece, local: Transform, k: f32, turn: f32, dy: f32, alpha: f32, lift: (f32, f32), shadow_a: f32| {
        if alpha <= 0.003 {
            return;
        }
        let mut c = [tiny_skia::Point::from_xy(p.w / 2.0, p.h / 2.0)];
        local.map_points(&mut c);
        let c = c[0];
        let anim = Transform::from_translate(c.x, c.y + dy).pre_rotate(turn).pre_scale(k, k).pre_translate(-c.x, -c.y);
        let on = anim.pre_concat(local).pre_scale(1.0 / s, 1.0 / s);
        let paint = |a: f32| tiny_skia::PixmapPaint { opacity: a.clamp(0.0, 1.0), quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
        pm.draw_pixmap(0, 0, p.shadow.as_ref(), &paint(alpha * shadow_a), base.pre_translate(lift.0, lift.1).pre_concat(on), None);
        pm.draw_pixmap(0, 0, p.rest.as_ref(), &paint(alpha), base.pre_concat(on), None);
    };
    let slide = {
        let p = (t / SLIDE).clamp(0.0, 1.0);
        1.0 - (1.0 - p).powi(3)
    };
    let delay = delays(from, to);
    for k in 0..5 {
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        match delay.get(k).copied().flatten() {
            None => draw(&mut pm, &new[k], lerp_t(old[k].local, new[k].local, slide), 1.0, 0.0, 0.0, 1.0, (0.0, 0.0), 1.0),
            Some(d) => {
                let tk = t - d;
                if tk < LIFT {
                    let e = (tk / LIFT).clamp(0.0, 1.0);
                    // Paper, not a ghost: it stays solid as it lifts toward you, and goes at the top.
                    draw(&mut pm, &old[k], old[k].local, 1.0 + 0.16 * e, -6.0 * e * side, -9.0 * e, 1.0 - e.powi(3), (2.5 * e, 5.0 * e), 1.0);
                }
                let ts = tk - LIFT * 0.6;
                if ts > 0.0 {
                    let p = (ts / SLAP).min(1.0);
                    let e = (1.0 - 2f32.powf(-10.0 * p)) / (1.0 - 2f32.powf(-10.0));
                    let up = 1.0 - e;
                    draw(&mut pm, &new[k], new[k].local, 1.0 + 0.38 * up, 9.0 * up * side, -4.0 * up, (p * 6.0).min(1.0), (4.0 * up, 9.0 * up), 0.35 + 0.65 * e);
                }
            }
        }
    }
    Some((riso::frame_image_bgra(ow, oh, crate::meadow_kit::straight_bgra(&pm)), x0, y0, bw, bh))
}

// MARK: - The light on them

#[derive(Clone, Copy)]
struct ShinePx {
    /// Byte offset `(py * ow + px) * 4` in the shine image.
    dst: u32,
    gx: f32,
    gy: f32,
    x: f32,
    y: f32,
    piece: u8,
    /// 0 = Glitter(None), 1 = Glitter(Some), 2 = Foil, 3 = Paper/Ink/Petal.
    kind: u8,
    glint_ok: bool,
    die: f32,
    body: f32,
    tint: [f32; 3],
    f_on: f32,
    f_tilt: (f32, f32),
    f_inv_nl: f32,
    f_shade: f32,
    f_hue: f32,
}

struct ShineTable {
    ow: u32,
    oh: u32,
    x0: f32,
    y0: f32,
    bw: f32,
    bh: f32,
    locals: Vec<Transform>,
    pxs: Vec<ShinePx>,
}

thread_local! {
    static SHINE_TABLES: RefCell<Vec<(f32, Cut, Rc<ShineTable>)>> = const { RefCell::new(Vec::new()) };
    static SHINE_ACC: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    static SHINE_MEMO: RefCell<Option<((Light, f32, Cut), (Img, f32, f32, f32, f32))>> = const { RefCell::new(None) };
}

/// Drops any memoized shine picture (called when leaving About).
pub fn clear_shine_memo() {
    if let Some((_, (img, ..))) = SHINE_MEMO.with(|m| m.borrow_mut().take()) {
        riso::retire_frame_image(img);
    }
}

fn shine_table(s: f32, cut: Cut) -> Option<Rc<ShineTable>> {
    if let Some(hit) = SHINE_TABLES.with(|m| {
        let mut m = m.borrow_mut();
        let pos = m.iter().position(|t| t.0 == s && t.1 == cut)?;
        let item = m.remove(pos);
        m.insert(0, item.clone());
        Some(item.2)
    }) {
        return Some(hit);
    }
    let ps = pieces(s, cut);
    let invs: Vec<Transform> = ps.iter().filter_map(|p| p.local.invert()).collect();
    if invs.len() != ps.len() {
        return None;
    }
    let locals: Vec<Transform> = ps.iter().map(|p| p.local).collect();
    let (x0, y0, bw, bh) = (BOX.0 - 8.0, BOX.1 - 14.0, BOX.2 + 16.0, BOX.3 + 28.0);
    let (ow, oh) = ((bw * s).ceil() as u32, (bh * s).ceil() as u32);
    let mut pxs = Vec::with_capacity(((ow * oh) / 3) as usize);
    for py in 0..oh {
        let gy = y0 + (py as f32 + 0.5) / s;
        for px in 0..ow {
            let gx = x0 + (px as f32 + 0.5) / s;
            let mut hit = None;
            for (k, p) in ps.iter().enumerate().rev() {
                let mut pt = tiny_skia::Point::from_xy(gx, gy);
                invs[k].map_points(std::slice::from_mut(&mut pt));
                if pt.x < 0.0 || pt.y < 0.0 || pt.x >= p.w || pt.y >= p.h {
                    continue;
                }
                let (mx, my) = (((pt.x * s) as u32).min(p.pw - 1), ((pt.y * s) as u32).min(p.ph - 1));
                let m = (my * p.pw + mx) as usize;
                if p.die[m] > 0 {
                    hit = Some((k, pt.x, pt.y, m));
                    break;
                }
            }
            let Some((k, x, y, m)) = hit else { continue };
            let p = &ps[k];
            let die = p.die[m] as f32 / 255.0;
            let body = p.body[m] as f32 / 255.0;
            let dst = (py * ow + px) * 4;
            let (kind, tint, f_on, f_tilt, f_inv_nl, f_shade, f_hue, glint_ok) = match p.stock {
                Stock::Glitter(t) => {
                    let f = flake(x, y);
                    let inv_nl = 1.0 / (f.tilt.0 * f.tilt.0 + f.tilt.1 * f.tilt.1 + 1.0).sqrt();
                    let ok = f.on > 0.9 && hash(f.cell.0 as u32, f.cell.1 as u32, 9 + k as u32) < 0.12;
                    match t {
                        Some(tc) => (1, rgbf(tc), f.on, f.tilt, inv_nl, f.shade, f.hue, ok),
                        None => (0, [0.0; 3], f.on, f.tilt, inv_nl, f.shade, f.hue, ok),
                    }
                }
                Stock::Foil(_) => (2, [0.0; 3], 0.0, (0.0, 0.0), 1.0, 0.0, 0.0, false),
                Stock::Paper(_) | Stock::Ink(_) | Stock::Petal => {
                    let f = flake(x + 0.7, y + 0.4);
                    let sown = if hash(f.cell.0 as u32, f.cell.1 as u32, 31 + k as u32) < 0.35 { f.on } else { 0.0 };
                    let inv_nl = 1.0 / (f.tilt.0 * f.tilt.0 + f.tilt.1 * f.tilt.1 + 1.0).sqrt();
                    let ok = sown > 0.9 && hash(f.cell.0 as u32, f.cell.1 as u32, 19 + k as u32) < 0.1;
                    (3, [0.0; 3], sown, f.tilt, inv_nl, f.shade, f.hue, ok)
                }
            };
            pxs.push(ShinePx {
                dst, gx, gy, x, y, piece: k as u8, kind, glint_ok, die, body, tint,
                f_on, f_tilt, f_inv_nl, f_shade, f_hue,
            });
        }
    }
    let table = Rc::new(ShineTable { ow, oh, x0, y0, bw, bh, locals, pxs });
    SHINE_TABLES.with(|m| {
        let mut m = m.borrow_mut();
        m.insert(0, (s, cut, table.clone()));
        m.truncate(4);
    });
    Some(table)
}

#[inline(always)]
fn flash_pre(tilt: (f32, f32), inv_nl: f32, x: f32, y: f32, l: &Light) -> f32 {
    let (lx, ly, lz) = (l.x - x, l.y - y, l.z);
    let inv_ll = 1.0 / (lx * lx + ly * ly + lz * lz).sqrt();
    let (hx, hy, hz) = (lx * inv_ll, ly * inv_ll, lz * inv_ll + 1.0);
    let inv_hl = 1.0 / (hx * hx + hy * hy + hz * hz).sqrt();
    let c = ((tilt.0 * hx + tilt.1 * hy + hz) * inv_hl * inv_nl).max(0.0);
    let c2 = c * c;
    let c4 = c2 * c2;
    let c8 = c4 * c4;
    let c16 = c8 * c8;
    c16 * c16 * c16
}

#[inline(always)]
fn put_bgra(bgra: &mut [u8], i: usize, p: [f32; 4]) {
    let a = p[3];
    if a <= 0.0 {
        bgra[i..i + 4].copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    let inv = 1.0 / a;
    bgra[i] = (p[2] * inv).clamp(0.0, 255.0) as u8;
    bgra[i + 1] = (p[1] * inv).clamp(0.0, 255.0) as u8;
    bgra[i + 2] = (p[0] * inv).clamp(0.0, 255.0) as u8;
    bgra[i + 3] = (a * 255.0).clamp(0.0, 255.0) as u8;
}

/// The light at its place over the stickers: the foil and glitter shifting colour round it,
/// flakes flashing, a soft glare, and a few four-pointed glints. A picture for this frame and
/// where it goes on page 3 (x, y, w, h).
pub fn shine(l: Light, s: f32, cut: Cut) -> Option<(Img, f32, f32, f32, f32)> {
    if l.k <= 0.002 {
        return None;
    }
    if let Some(hit) = SHINE_MEMO.with(|m| {
        m.borrow().as_ref().and_then(|(k, v)| (*k == (l, s, cut)).then(|| v.clone()))
    }) {
        return Some(hit);
    }
    let tbl = shine_table(s, cut)?;
    let (ow, oh) = (tbl.ow, tbl.oh);
    let lights: Vec<Light> = tbl.locals.iter().map(|loc| light_in(&l, loc)).collect();
    let len = (ow * oh * 4) as usize;
    let mut bgra = vec![0u8; len];
    let reach = 130.0;
    let inv_reach = 1.0 / reach;
    let mut stars: Vec<(f32, f32, f32)> = Vec::new();
    SHINE_ACC.with(|acc_cell| {
        let mut out = acc_cell.borrow_mut();
        if out.len() < len {
            out.resize(len, 0.0);
        }
        for sp in &tbl.pxs {
            let li = &lights[sp.piece as usize];
            let (dx, dy) = (sp.gx - l.x, sp.gy - l.y);
            let d = (dx * dx + dy * dy).sqrt();
            let fall = (-(d * inv_reach).powi(2)).exp();
            let hue_t = d / 160.0 * 1.3 + dy.atan2(dx) / std::f32::consts::TAU * 0.25;
            let mut acc = [0f32; 4];
            match sp.kind {
                0 | 1 => {
                    let lit = 0.35 + 0.65 * sp.f_shade;
                    let mut c = rainbow(sp.f_hue + hue_t * 0.6);
                    if sp.kind == 1 {
                        c = [0, 1, 2].map(|k| c[k] * 0.7 + sp.tint[k] * 0.3);
                    }
                    over(&mut acc, c, (0.05 + 0.22 * sp.f_on * lit) * sp.body * fall * l.k);
                    let fl = flash_pre(sp.f_tilt, sp.f_inv_nl, sp.x, sp.y, li);
                    let flash_c = [0, 1, 2].map(|k| 255.0 + (c[k] - 255.0) * 0.65);
                    over(&mut acc, flash_c, (1.5 * fl * sp.f_on * sp.body * l.k).min(0.7));
                    if sp.glint_ok {
                        let flk = fl * l.k;
                        if flk > 0.3 {
                            stars.push((sp.gx, sp.gy, flk));
                        }
                    }
                }
                2 => {
                    let t = rainbow(hue_t + sp.x * 0.012 - sp.y * 0.006);
                    over(&mut acc, t, 0.3 * sp.body * (0.3 + 0.7 * fall) * l.k);
                    let band = (-(((sp.x - li.x) * 0.7 + (sp.y - li.y) * 0.7) / 9.0).powi(2)).exp();
                    over(&mut acc, [255.0, 253.0, 250.0], 0.22 * band * sp.body * l.k);
                }
                _ => {
                    let c = rainbow(sp.f_hue + hue_t * 0.6);
                    over(&mut acc, c, 0.06 * fall * l.k);
                    let fl = flash_pre(sp.f_tilt, sp.f_inv_nl, sp.x, sp.y, li);
                    let flash_c = [0, 1, 2].map(|k| 255.0 + (c[k] - 255.0) * 0.7);
                    over(&mut acc, flash_c, (1.2 * fl * sp.f_on * l.k).min(0.55));
                    if sp.glint_ok {
                        let flk = fl * l.k;
                        if flk > 0.3 {
                            stars.push((sp.gx, sp.gy, flk));
                        }
                    }
                }
            }
            let glare = (-(d / 55.0).powi(2)).exp();
            let on_paper = if sp.kind <= 2 { 0.1 } else { 0.05 };
            over(&mut acc, [255.0, 253.0, 250.0], on_paper * glare * l.k);
            let p = [acc[0] * sp.die, acc[1] * sp.die, acc[2] * sp.die, acc[3] * sp.die];
            let i = sp.dst as usize;
            out[i..i + 4].copy_from_slice(&p);
            put_bgra(&mut bgra, i, p);
        }
        // Glints: the flakes facing the light most squarely, one per flake, the brightest few.
        stars.sort_by(|a, b| b.2.total_cmp(&a.2));
        let mut kept: Vec<(f32, f32, f32)> = Vec::new();
        for st in stars {
            if kept.len() >= 4 {
                break;
            }
            if kept.iter().all(|k| (k.0 - st.0).abs() + (k.1 - st.1).abs() > 6.0) {
                kept.push(st);
            }
        }
        let mut dirty_stars: Vec<(u32, u32, u32, u32)> = Vec::new();
        for (cx, cy, fl) in kept {
            let (gx, gy) = ((cx - tbl.x0) * s, (cy - tbl.y0) * s);
            let r = (2.5 + 4.0 * fl.min(1.0)) * s;
            let thin = 0.28 * s;
            let (ax, bx) = ((gx - r).floor().max(0.0) as u32, ((gx + r).ceil() as u32).min(ow - 1));
            let (ay, by) = ((gy - r).floor().max(0.0) as u32, ((gy + r).ceil() as u32).min(oh - 1));
            dirty_stars.push((ax, bx, ay, by));
            for py in ay..=by {
                for px in ax..=bx {
                    let (dx, dy) = (px as f32 + 0.5 - gx, py as f32 + 0.5 - gy);
                    let arm = |u: f32, v: f32| (1.0 - u.abs() / r).max(0.0).powi(2) * (-(v / thin).powi(2)).exp();
                    let core = (-((dx * dx + dy * dy).sqrt() / (0.22 * r)).powi(2)).exp();
                    let a = (arm(dx, dy).max(arm(dy, dx)) + 0.6 * core).min(1.0) * fl.min(1.0) * 0.65;
                    let i = ((py * ow + px) * 4) as usize;
                    let mut acc = [out[i], out[i + 1], out[i + 2], out[i + 3]];
                    over(&mut acc, [255.0, 255.0, 252.0], a);
                    out[i..i + 4].copy_from_slice(&acc);
                    put_bgra(&mut bgra, i, acc);
                }
            }
        }
        // Reset only the pixels we touched in `out` so the next call starts cleanly zeroed.
        for sp in &tbl.pxs {
            let i = sp.dst as usize;
            out[i..i + 4].copy_from_slice(&[0.0; 4]);
        }
        for (ax, bx, ay, by) in dirty_stars {
            for py in ay..=by {
                let row_a = ((py * ow + ax) * 4) as usize;
                let row_b = ((py * ow + bx + 1) * 4) as usize;
                out[row_a..row_b].fill(0.0);
            }
        }
    });
    let img = riso::image_bgra(ow, oh, bgra);
    let res = (img, tbl.x0, tbl.y0, tbl.bw, tbl.bh);
    SHINE_MEMO.with(|m| {
        if let Some((_, (old, ..))) = m.borrow_mut().replace(((l, s, cut), res.clone())) {
            riso::retire_frame_image(old);
        }
    });
    Some(res)
}

/// The light going over the stickers as 02 lands, `p` of the way: from below their left end to
/// past their top right, strongest in the middle.
pub fn landing_light(p: f32) -> Light {
    let e = {
        let p = p.clamp(0.0, 1.0);
        p * p * (3.0 - 2.0 * p)
    };
    let fade = (p * 6.0).min(1.0) * ((1.0 - p) * 5.0).min(1.0);
    let (x0, y0, w, h) = BOX;
    Light { x: x0 - 0.2 * w + 1.4 * w * e, y: y0 + 1.15 * h - 1.3 * h * e, z: 80.0, k: fade.max(0.0) }
}

/// The light held over page 3 at (`x`, `y`), as the pointer holds it.
pub fn pointer_light(x: f32, y: f32, k: f32) -> Light {
    Light { x, y, z: 64.0, k }
}

/// Whether page 3's point (`x`, `y`) is near enough the stickers for the pointer to light them.
pub fn near(x: f32, y: f32) -> bool {
    let (x0, y0, w, h) = BOX;
    (x0 - 12.0..x0 + w + 12.0).contains(&x) && (y0 - 16.0..y0 + h + 16.0).contains(&y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where `cut`'s piece `k` lies on page 3: the corners of its cut (a scrap's whole canvas; a
    /// shaped piece's glyph and its rim), turned and placed.
    fn corners(sp: &[Spec; 5], at: &[Transform], k: usize) -> [(f32, f32); 4] {
        let (path, glyph_at, w, h) = canvas(&sp[k]).unwrap();
        let (l, t, r, b) = if sp[k].shaped {
            let g = path.bounds();
            (g.left() + glyph_at.tx - RIM, g.top() + glyph_at.ty - RIM, g.right() + glyph_at.tx + RIM, g.bottom() + glyph_at.ty + RIM)
        } else {
            (0.0, 0.0, w, h)
        };
        let mut pts = [(l, t), (r, t), (r, b), (l, b)].map(|(x, y)| tiny_skia::Point::from_xy(x, y));
        at[k].map_points(&mut pts);
        pts.map(|p| (p.x, p.y))
    }

    #[test]
    fn every_way_iris_can_be_cut_stays_on_page_3_and_in_the_light() {
        let (x0, y0, bw, bh) = BOX;
        let n = VARIANTS.len() as u8;
        for a in 0..n {
            for b in 0..n {
                for c in 0..n {
                    for d in 0..n {
                        let sp = specs([a, b, c, d]);
                        let at = layout(&sp);
                        for k in 0..5 {
                            for (x, y) in corners(&sp, &at, k) {
                                assert!((0.0..226.0).contains(&x), "{:?} piece {k} off the page at x {x}", [a, b, c, d]);
                                // The shine's picture reaches 8pt past BOX each side, 14pt above and below.
                                assert!((x0 - 8.0..x0 + bw + 8.0).contains(&x) && (y0 - 14.0..y0 + bh + 14.0).contains(&y), "{:?} piece {k} out of the light at ({x}, {y})", [a, b, c, d]);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_click_changes_every_letter_the_clock_one_and_one_always_shines() {
        let shining = |c: Cut| (0..4).any(|k| shines(set(c[k] as usize)[k].stock));
        let mut cut = PICK;
        let mut last = None;
        for n in 1..400 {
            let to = recut_all(cut, n);
            assert!((0..4).all(|k| to[k] != cut[k]), "a click kept a letter: {cut:?} → {to:?}");
            assert!(shining(to), "nothing shines in {to:?}");
            assert!(matches!(specs(to)[4].glyph, Glyph::Star(_)), "the star went");
            let (one, k) = recut_one(to, n, last);
            assert_eq!((0..4).filter(|&j| one[j] != to[j]).count(), 1, "one letter at a time: {to:?} → {one:?}");
            assert!(one[k] != to[k] && Some(k) != last, "letter {k} again, after {last:?}");
            assert!(shining(one), "nothing shines in {one:?}");
            last = Some(k);
            cut = one;
        }
        // The letters that change go one after another; a cut changing nothing takes no time worth having.
        assert_eq!(delays(PICK, recut_all(PICK, 1)).iter().flatten().count(), 4);
        assert!(swap_takes(PICK, recut_all(PICK, 1)) < 1.0);
    }
}
