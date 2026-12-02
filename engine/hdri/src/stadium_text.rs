//! Lettering for the stadium in Makepad's own typefaces (the UI's IBM Plex Sans SemiBold and the theme sheets' Anton,
//! the fonts the app's own text draws with): the LED boards' sponsor words and the signs on the brick buildings.
//!
//! Each line is shaped once by the text stack's shaper (rustybuzz through makepad-font-core, so its kerning is the
//! face's own), its glyphs' outlines rasterised by the text stack's rasteriser into a coverage image on a grid of a
//! given pitch (an LED board's 16 mm diodes, a sign's 4 mm), and kept as a summed-area table, so the coverage over any
//! box is exact and a far word fades to its mean without sparkle. Made once per process (the words are fixed lists;
//! a seed only picks among them); nothing per texel but two table reads per corner.
use std::sync::OnceLock;

use makepad_font_core::{
    font::{Font, FontId},
    font_face::{FontData, FontFace},
    geom::{Point, Rect, Size},
    image::{Image, R},
    rustybuzz,
};

static ANTON: &[u8] = include_bytes!("../../../../../widgets/sheets/resources/Anton-Regular.ttf");
static PLEX: &[u8] = include_bytes!("../../../../../widgets/resources/IBMPlexSans-SemiBold.ttf");

/// The typefaces: a condensed display face (sponsors' wordmarks) and the UI's sans (signs, some wordmarks).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Face {
    Condensed,
    Sans,
}

/// A line of text on a grid of `px` metres a pixel: its coverage's summed-area table (`w + 1` by `h + 1`, row 0 at
/// the bottom), its size in metres, and its baseline's height over its bottom.
#[derive(Clone, Debug, Default)]
pub(crate) struct Lettering {
    w: usize,
    h: usize,
    px: f32,
    sat: Vec<u32>,
    pub width_m: f32,
    pub height_m: f32,
}

impl Lettering {
    /// `text` in `face`, its capitals `cap_m` tall, on a grid of `px` metres; one pixel of margin all round, the
    /// baseline at the descender's depth over the bottom.
    fn new(font: &Font, text: &str, cap_m: f32, px: f32) -> Lettering {
        let cap = font.cap_height_in_ems().max(0.5);
        let em_px = cap_m / cap / px;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        let glyphs = font.face().shape(&[], buffer);
        let upem = font.units_per_em();
        let k = em_px / upem;
        let desc = (-font.descender_in_ems()).max(0.0) * em_px;
        let asc = font.ascender_in_ems().max(cap) * em_px;
        let advance: f32 = glyphs.glyph_positions().iter().map(|p| p.x_advance as f32 * k).sum();
        let w = (advance.ceil() as usize + 2).max(1);
        let h = ((asc + desc).ceil() as usize + 2).max(1);
        let base = desc + 1.0;
        let mut cov = vec![0u8; w * h];
        let mut pen = 1.0f32;
        for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
            let gx = pen + pos.x_offset as f32 * k;
            let gy = base + pos.y_offset as f32 * k;
            pen += pos.x_advance as f32 * k;
            let Some(outline) = font.glyph_outline(info.glyph_id as u16) else { continue };
            let b = outline.bounds_in_ems();
            let (ow, oh) = ((b.size.width * em_px).ceil() as usize + 2, (b.size.height * em_px).ceil() as usize + 2);
            if ow < 3 || oh < 3 {
                continue;
            }
            let mut img: Image<R> = Image::new(Size::new(ow, oh));
            outline.rasterize(em_px, &mut img.subimage_mut(Rect::new(Point::new(0, 0), Size::new(ow, oh))));
            // (the glyph's image: its row 0 at the top, its bottom left at the outline's origin)
            let (x0, y0) = ((gx + b.origin.x * em_px).round() as i64, (gy + b.origin.y * em_px).round() as i64);
            for j in 0..oh {
                let y = y0 + (oh - 1 - j) as i64;
                if y < 0 || y >= h as i64 {
                    continue;
                }
                for i in 0..ow {
                    let x = x0 + i as i64;
                    if x < 0 || x >= w as i64 {
                        continue;
                    }
                    let a = img[Point::new(i, j)].r();
                    let c = &mut cov[y as usize * w + x as usize];
                    *c = (*c as u32 + a as u32).min(255) as u8;
                }
            }
        }
        let mut sat = vec![0u32; (w + 1) * (h + 1)];
        for y in 0..h {
            let mut row = 0u32;
            for x in 0..w {
                row += cov[y * w + x] as u32;
                sat[(y + 1) * (w + 1) + x + 1] = sat[y * (w + 1) + x + 1] + row;
            }
        }
        Lettering { w, h, px, sat, width_m: w as f32 * px, height_m: h as f32 * px }
    }

    /// The share of the box [x0, x1) x [y0, y1) (metres from the lettering's bottom left, y up) its letters cover.
    pub fn cover_box(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
        if self.w == 0 || x1 <= 0.0 || y1 <= 0.0 || x0 >= self.width_m || y0 >= self.height_m || x1 <= x0 || y1 <= y0 {
            return 0.0;
        }
        let area = (x1 - x0) * (y1 - y0) / (self.px * self.px);
        // the table's integral at a point in pixels, bilinear between its nodes (exact for the box over pixels)
        let at = |x: f32, y: f32| -> f32 {
            let (fx, fy) = ((x / self.px).clamp(0.0, self.w as f32), (y / self.px).clamp(0.0, self.h as f32));
            let (ix, iy) = ((fx as usize).min(self.w - 1), (fy as usize).min(self.h - 1));
            let (tx, ty) = (fx - ix as f32, fy - iy as f32);
            let s = |i: usize, j: usize| self.sat[j * (self.w + 1) + i] as f32;
            let a = s(ix, iy) + (s(ix + 1, iy) - s(ix, iy)) * tx;
            let b = s(ix, iy + 1) + (s(ix + 1, iy + 1) - s(ix, iy + 1)) * tx;
            a + (b - a) * ty
        };
        let sum = at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0);
        (sum / 255.0 / area.max(1.0e-9)).clamp(0.0, 1.0)
    }

    /// The share of a box `f` metres square centred at (x, y) (no smaller than a pixel) the letters cover.
    pub fn cover(&self, x: f32, y: f32, f: f32) -> f32 {
        let h = 0.5 * f.max(self.px);
        self.cover_box(x - h, y - h, x + h, y + h)
    }

    /// Its size in pixels of its grid.
    pub fn pixels(&self) -> (i32, i32) {
        (self.w as i32, self.h as i32)
    }
}

/// An advertiser on the boards: its word (invented; no real brand), the face, the field's colour and the ink's (LED
/// drive levels, linear), and a mark before the word (0 none, 1 a disc, 2 a bar).
pub(crate) struct Sponsor {
    pub text: &'static str,
    pub face: Face,
    pub field: [f32; 3],
    pub ink: [f32; 3],
    pub mark: u8,
}

/// Generic club sponsors: a town's dairy, garage, builder, bank, brewery, taxis, tyres, insurer, energy, printer.
pub(crate) const SPONSORS: [Sponsor; 12] = [
    Sponsor { text: "OAKFIELD DAIRY", face: Face::Condensed, field: [0.02, 0.10, 0.55], ink: [0.95, 0.95, 0.95], mark: 1 },
    Sponsor { text: "Riverside Motors", face: Face::Sans, field: [0.75, 0.03, 0.03], ink: [0.95, 0.95, 0.95], mark: 0 },
    Sponsor { text: "HARTLEY BUILDERS", face: Face::Condensed, field: [0.95, 0.55, 0.02], ink: [0.02, 0.02, 0.04], mark: 2 },
    Sponsor { text: "NORTHGATE BANK", face: Face::Sans, field: [0.0, 0.32, 0.18], ink: [0.95, 0.95, 0.92], mark: 1 },
    Sponsor { text: "MILLBROOK ALES", face: Face::Condensed, field: [0.03, 0.03, 0.03], ink: [0.95, 0.72, 0.10], mark: 0 },
    Sponsor { text: "Kestrel Taxis", face: Face::Sans, field: [0.95, 0.85, 0.02], ink: [0.02, 0.02, 0.02], mark: 2 },
    Sponsor { text: "ASHBY TYRES", face: Face::Condensed, field: [0.70, 0.02, 0.02], ink: [0.95, 0.95, 0.95], mark: 0 },
    Sponsor { text: "Brookvale Insurance", face: Face::Sans, field: [0.02, 0.18, 0.60], ink: [0.95, 0.95, 0.95], mark: 1 },
    Sponsor { text: "WESTHOLM ENERGY", face: Face::Condensed, field: [0.02, 0.55, 0.20], ink: [0.95, 0.95, 0.95], mark: 2 },
    Sponsor { text: "Larkspur Print", face: Face::Sans, field: [0.02, 0.06, 0.30], ink: [0.95, 0.85, 0.20], mark: 0 },
    Sponsor { text: "GREENWAY HOMES", face: Face::Condensed, field: [0.02, 0.35, 0.10], ink: [0.95, 0.95, 0.95], mark: 1 },
    Sponsor { text: "BARROWMEAD GLASS", face: Face::Condensed, field: [0.35, 0.02, 0.45], ink: [0.98, 0.88, 0.15], mark: 2 },
];

/// The signs fixed to the stands' brick walls: (text, white on blue or dark on white or white on green).
pub(crate) const SIGNS: [(&str, u8); 12] = [
    ("MAIN STAND", 0),
    ("TURNSTILES 1-6", 1),
    ("EXIT", 2),
    ("STEWARDS", 1),
    ("TOILETS", 0),
    ("BLOCK A", 0),
    ("BLOCK B", 0),
    ("BLOCK C", 0),
    ("NO SMOKING", 1),
    ("FIRST AID", 2),
    ("PLAYERS AND OFFICIALS", 1),
    ("TICKET OFFICE", 0),
];

/// A board's LED pitch (m): the diodes' grid, and the grid its words are drawn on.
pub(crate) const LED_PITCH: f32 = 0.016;
/// A sign's lettering grid (m).
pub(crate) const SIGN_PX: f32 = 0.004;
/// The boards' words' capitals (m) and the signs' (m).
pub(crate) const BOARD_CAP_M: f32 = 0.34;
pub(crate) const SIGN_CAP_M: f32 = 0.12;

/// Every word, made once: the sponsors' on the LED grid and the signs' on theirs.
pub(crate) struct Words {
    pub sponsors: Vec<Lettering>,
    pub signs: Vec<Lettering>,
}

fn font(id: u64, bytes: &'static [u8]) -> Option<Font> {
    let face = FontFace::from_data_and_index(FontData::from_vec(bytes.to_vec()), 0)?;
    Some(Font::new(FontId::from(id), face, 0.0, 0.0))
}

/// The words (made on first use, on the calling thread; the fonts are dropped once their words are drawn).
pub(crate) fn words() -> &'static Words {
    static WORDS: OnceLock<Words> = OnceLock::new();
    WORDS.get_or_init(|| {
        let (anton, plex) = (font(0x5741_4e54, ANTON), font(0x5741_504c, PLEX));
        let pick = |f: Face| match f {
            Face::Condensed => anton.as_ref().or(plex.as_ref()),
            Face::Sans => plex.as_ref().or(anton.as_ref()),
        };
        let make = |f: Face, text: &str, cap: f32, px: f32| pick(f).map_or_else(Lettering::default, |font| Lettering::new(font, text, cap, px));
        // (a condensed face's capitals are drawn a little taller, as a wordmark fills its board)
        let sponsors = SPONSORS.iter().map(|s| make(s.face, s.text, if s.face == Face::Condensed { BOARD_CAP_M * 1.12 } else { BOARD_CAP_M }, LED_PITCH)).collect();
        let signs = SIGNS.iter().map(|(t, _)| make(Face::Sans, t, SIGN_CAP_M, SIGN_PX)).collect();
        Words { sponsors, signs }
    })
}
