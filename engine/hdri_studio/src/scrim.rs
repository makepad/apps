//! Diffusion cloth illuminated from behind by a point source.
use crate::{project, sd_round_rect, Blend, CullCone, LightFrame, ScrimParams, MIN_EDGE};
use makepad_draw::*;

/// What a shaped light does at one direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ShapeSample {
    /// How much of the shape covers the direction, 0..1: what a scrim's cloth
    /// hides, and how far a stroke or scrim flag (Multiply) scales what is behind.
    pub mask: f32,
    /// The weight that multiplies the light's colour: the mask shaped by the
    /// hotspot (and, for strokes and scrims, by their own falloff). A polygon
    /// flag covers by it, hotspot and all, as A3's flags do.
    pub emit: f32,
}

/// How far behind a scrim's cloth its lamp stands, in the cloth's half sizes
/// per unit of `ScrimParams::source_size`: the lamp's pool then falls to half
/// where the Gaussian of sigma `source_size` the scrim glowed with before did
/// (1.1774 sigma: sqrt(2 ln 2) / sqrt(2^(2/3) - 1)), so a scrim keeps its
/// spread. At the default 0.5 the lamp is 0.768 half sizes back; a
/// photographed backlit scrim's falloff puts it 0.78 back (the lighting
/// survey, sheet 01), and the two profiles differ by under 0.009 of the peak.
pub const LAMP_DISTANCE: f32 = 1.536_245;

/// A scrim: a rounded rect of cloth, glowing where the lamp behind it shines
/// through, with an optional dark frame.
#[derive(Clone, Debug)]
pub struct ScrimLight {
    cull: CullCone,
    frame: LightFrame,
    /// Half extents tan(w/2), tan(h/2).
    half: Vec2f,
    /// The shorter of them: the depth the Softness (and a picture's
    /// Penumbra) takes, as a rect's.
    short: f32,
    /// Corner radius, tangent units (studio.rs's rect rounding).
    round: f32,
    /// Half the soft band, tangent units.
    edge: f32,
    /// The frame's width, tangent units.
    frame_w: f32,
    /// Half the band of the frame's inner edge, where the cloth starts.
    inner_edge: f32,
    /// 1 / d², d the lamp's distance behind the cloth in unit-box units
    /// (LAMP_DISTANCE × source_size).
    inv_lamp2: f32,
}

impl ScrimLight {
    /// The frame, angular extents, and parameters are already clamped.
    pub fn new(frame: LightFrame, half: Vec2f, corner: f32, softness: f32, scrim: ScrimParams) -> Self {
        let short = half.x.min(half.y);
        let lamp = LAMP_DISTANCE * scrim.source_size;
        let frame_w = scrim.frame * short;
        let inv_lamp2 = 1.0 / (lamp * lamp);
        // A rect's inside depth is its shorter half extent, as in studio.rs.
        let edge = 0.5 * (softness * short).max(MIN_EDGE);
        // D9 (L:70): the cloth meets a rigid frame, so the frame's inner edge
        // is a quarter of its width, never softer than the outline: a frame
        // thinner than the outline's soft band (0.1 of the shorter half size
        // each way at the default softness) still reads as a border, dark
        // across its width with the cloth glowing right inside it, where the
        // outline's own band made it a dark gradient. Just past no frame the
        // band hands over from the outline's own, falling three times as fast
        // as the frame grows, so the Frame slider's first steps do not jump.
        let inner_edge = (0.25 * frame_w).max(edge - 3.0 * frame_w).min(edge).max(0.5 * MIN_EDGE);
        ScrimLight {
            cull: CullCone::new(frame.center, frame.cone_radius(half.x.hypot(half.y) + edge)),
            frame,
            half,
            short,
            round: corner * short,
            edge,
            frame_w,
            inner_edge,
            inv_lamp2,
        }
    }

    pub fn depth(&self) -> f32 { self.short }

    pub fn cull(&self) -> CullCone { self.cull }

    /// Mask and emission at `dir`. `inset` widens both of its edges inward
    /// by that share of the depth: the outline's, where the cloth ends, and
    /// the frame's inner one, where it starts to glow (a picture's Penumbra
    /// fades the whole light, as its alpha does).
    pub fn sample(&self, dir: Vec3f, inset: f32) -> ShapeSample {
        let Some(t) = project(&self.frame, dir) else {
            return ShapeSample::default();
        };
        let d = sd_round_rect(t, self.half, self.round);
        let inset = inset * self.short;
        let mask = 1.0 - smoothstep(-self.edge - inset, self.edge, d);
        if !(mask > 0.0) {
            return ShapeSample::default();
        }
        // The cloth inside the frame glows; the frame itself is dark.
        let cloth = 1.0 - smoothstep(-self.inner_edge - inset, self.inner_edge, d + self.frame_w);
        // A diffusing cloth is as bright as the light falling on it: the
        // irradiance of the lamp d behind it, I cos θ / r² = (I / d²)(1 +
        // (r/d)²)^-1.5 at r from the point in front of the lamp, 1 there. It
        // falls off as a photographed backlit scrim does, with no floor, where
        // a Gaussian of the same spread left its edge at 0.14 of the middle
        // and the photo's is at 0.23 (sheet 01). Measured in the light's unit
        // box, as the Gaussian was, so a long scrim's pool stays as long as
        // its cloth.
        let ux = t.x / self.half.x;
        let uy = t.y / self.half.y;
        let k = 1.0 + (ux * ux + uy * uy) * self.inv_lamp2;
        let glow = 1.0 / (k * k.sqrt());
        ShapeSample { mask, emit: cloth * glow }
    }

    pub fn compose(&self, dir: Vec3f, acc: Vec3f, color: Vec3f, blend: Blend, inset: f32) -> Vec3f {
        if !self.cull.contains(dir) { return acc; }
        let s = self.sample(dir, inset);
        match blend {
            Blend::Multiply => acc * (Vec3f::all(1.0) + (color - Vec3f::all(1.0)) * s.mask),
            Blend::Add => acc * (1.0 - s.mask) + color * s.emit,
        }
    }

    pub fn hide(&self, dir: Vec3f, acc: Vec3f, blend: Blend, inset: f32) -> Vec3f {
        if blend == Blend::Add && self.cull.contains(dir) {
            acc * (1.0 - self.sample(dir, inset).mask)
        } else {
            acc
        }
    }
}
