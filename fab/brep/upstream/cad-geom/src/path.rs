//! A sweep path's segment as a plain value with its maths ([`PathSpan`]): a line, an arc, a sketch
//! curve on its plane, or a rational Bézier span in space; its ends and end directions, length,
//! the point a share of the way along it by length, the segment reversed or carried by a
//! placement, and points along it.
//!
//! One type for every kernel and application: the kernel interface re-exports it and the adapter's
//! path segment is it. The code moved here from the adapter unchanged, operation for operation,
//! so its results are bit-identical (pinned in the tests below).

use cad_values::{MAX_BEZIER_CTRL, Plane, Seg2, Vec2, Vec3};

use crate::bezier::{HPoint, SpaceBezier};
use crate::profile::Seg2Geom as _;
use crate::sketch::{
    cross3, len3, plane_dir_to_world, plane_new, plane_normal, plane_to_world, seg_end,
    seg_end_tangent, seg_polyline, seg_reversed, seg_start, seg_start_tangent, unit3,
};
use crate::vec_geom::Vec2Geom as _;

/// Dash phase carried along consecutive pieces of one path. The caller decides when a source
/// or visibility change starts a new run, and whether two endpoints share its canonical grid cell.
#[derive(Clone, Copy, Debug, Default)]
pub struct DashPhase {
    phase: f64,
    end: Option<Vec2>,
}

impl DashPhase {
    /// The preceding piece's endpoint, for a caller's canonical grid comparison.
    #[must_use]
    pub fn end(&self) -> Option<Vec2> {
        self.end
    }

    /// Start a new independent run.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The phase at this piece's start, then retain its endpoint and advanced phase. Segment
    /// lengths are supplied by the caller's existing curve-length evaluator, in path order.
    /// Closed pieces begin and end their own run. Invalid numbers reset the run and return None.
    pub fn advance(
        &mut self,
        ends: [Vec2; 2],
        closed: bool,
        lengths: impl IntoIterator<Item = f64>,
        pattern: &[f64],
        join_tolerance: f64,
        same_cell: bool,
    ) -> Option<f64> {
        let previous = *self;
        self.reset();
        if !ends.iter().all(|p| p.is_finite())
            || !join_tolerance.is_finite()
            || join_tolerance < 0.0
            || !pattern
                .iter()
                .all(|length| length.is_finite() && *length >= 0.0)
        {
            return None;
        }
        let length = lengths.into_iter().try_fold(0.0, |sum, length| {
            (length.is_finite() && length >= 0.0).then_some(sum + length)
        })?;
        let period: f64 = pattern.iter().sum();
        if !(length.is_finite() && period.is_finite() && period > 0.0) {
            return None;
        }
        let connected = !closed
            && previous
                .end
                .is_some_and(|end| end.dist(ends[0]) <= join_tolerance || same_cell);
        let phase = if connected { previous.phase } else { 0.0 };
        let next = (phase + length).rem_euclid(period);
        if !next.is_finite() {
            return None;
        }
        self.phase = next;
        self.end = (!closed).then_some(ends[1]);
        Some(phase)
    }
}

/// A 3D path segment of a sweep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathSpan {
    /// A line from `a` to `b`.
    Line {
        /// Its start.
        a: Vec3,
        /// Its end.
        b: Vec3,
    },
    /// An arc around `center`, turning by `angle` about `axis` (right hand) from `a`.
    Arc {
        /// Its start.
        a: Vec3,
        /// Its centre.
        center: Vec3,
        /// The axis it turns about.
        axis: Vec3,
        /// The angle it turns by, radians.
        angle: f64,
    },
    /// A free-form curve of a sketch (a Bézier or conic piece): `seg` on `plane`.
    Curve {
        /// The sketch plane.
        plane: Plane,
        /// The piece.
        seg: Seg2,
    },
    /// A rational Bézier span in space: a span of a drawn 3D sketch spline or of an edge's curve.
    Bezier(SpaceBezier),
}

/// `p` turned by `angle` about the unit axis `k` through `center` (right hand).
#[must_use]
pub fn rotate_about(p: Vec3, center: Vec3, k: Vec3, angle: f64) -> Vec3 {
    let v = p - center;
    let (s, c) = crate::det::sin_cos(angle);
    center + v * c + cross3(k, v) * s + k * (crate::vector::dot(k.into(), v.into()) * (1.0 - c))
}

impl PathSpan {
    /// Where the segment starts.
    #[must_use]
    pub fn start(&self) -> Vec3 {
        match *self {
            PathSpan::Line { a, .. } | PathSpan::Arc { a, .. } => a,
            PathSpan::Curve { plane, seg } => plane_to_world(&plane, seg_start(&seg)),
            PathSpan::Bezier(b) => b.start(),
        }
    }

    /// Where the segment ends.
    #[must_use]
    pub fn end(&self) -> Vec3 {
        match *self {
            PathSpan::Line { b, .. } => b,
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => unit3(axis).map_or(a, |k| rotate_about(a, center, k, angle)),
            PathSpan::Curve { plane, seg } => plane_to_world(&plane, seg_end(&seg)),
            PathSpan::Bezier(b) => b.end(),
        }
    }

    /// Unit directions of the path where the segment starts and ends.
    #[must_use]
    pub fn tangents(&self) -> Option<(Vec3, Vec3)> {
        match *self {
            PathSpan::Line { a, b } => {
                let t = unit3(b - a)?;
                Some((t, t))
            }
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => {
                let k = unit3(axis)?;
                let end = rotate_about(a, center, k, angle);
                // a negative angle runs the other way round the axis
                let s = if angle < 0.0 { -1.0 } else { 1.0 };
                Some((
                    unit3(cross3(k, a - center) * s)?,
                    unit3(cross3(k, end - center) * s)?,
                ))
            }
            PathSpan::Curve { plane, seg } => Some((
                unit3(plane_dir_to_world(&plane, seg_start_tangent(&seg)))?,
                unit3(plane_dir_to_world(&plane, seg_end_tangent(&seg)))?,
            )),
            PathSpan::Bezier(b) => Some((unit3(b.derivative(0.0)?)?, unit3(b.derivative(1.0)?)?)),
        }
    }

    /// The segment as the rational Bézier span in space that is the same curve on the same
    /// parameter: a sketch cubic, Bézier or conic carried onto its plane (an affine image keeps
    /// the weights). `None` for a line or an arc, which have closed forms of their own, and for a
    /// span that does not evaluate.
    #[must_use]
    pub fn space_bezier(&self) -> Option<SpaceBezier> {
        let PathSpan::Curve { plane, seg } = *self else {
            return match *self {
                PathSpan::Bezier(b) => Some(b),
                _ => None,
            };
        };
        let w = |p: Vec2, weight: f64| HPoint::weighted(plane_to_world(&plane, p), weight);
        match seg {
            Seg2::Cubic { p0, p1, p2, p3 } => {
                SpaceBezier::new(&[w(p0, 1.0), w(p1, 1.0), w(p2, 1.0), w(p3, 1.0)])
            }
            Seg2::Bezier { n, p } => {
                let ctrl: Vec<HPoint> = p
                    .get(..=usize::from(n))?
                    .iter()
                    .map(|q| w(*q, 1.0))
                    .collect();
                SpaceBezier::new(&ctrl)
            }
            Seg2::Conic {
                a,
                apex,
                b,
                w: weight,
            } => SpaceBezier::new(&[w(a, 1.0), w(apex, weight), w(b, 1.0)]),
            Seg2::Line { .. } | Seg2::Arc { .. } => None,
        }
    }

    /// A Bézier span that lies in one plane as the sketch curve on that plane that is the same
    /// curve, the other way from [`PathSpan::space_bezier`]: its controls within a picometre of the
    /// plane, and its weights what a sketch segment holds (all alike, or a conic's three).
    /// `None` for any other span (one that leaves every plane, or a straight one, which lies in
    /// many) and any other segment.
    #[must_use]
    pub fn flat(&self) -> Option<PathSpan> {
        let PathSpan::Bezier(b) = self else {
            return None;
        };
        let points: Vec<Vec3> = b
            .ctrl()
            .iter()
            .map(|q| q.project())
            .collect::<Option<_>>()?;
        let a = *points.first()?;
        let wide = |n: &Vec3| crate::vector::dot((*n).into(), (*n).into());
        // The widest triangle the controls make with the first, its normal the plane's.
        let (along, normal) = points
            .iter()
            .flat_map(|p| points.iter().map(move |q| (*p - a, cross3(*p - a, *q - a))))
            .max_by(|(_, m), (_, n)| wide(m).total_cmp(&wide(n)))?;
        let size = points.iter().map(|p| len3(*p - a)).fold(0.0, f64::max);
        if len3(normal) <= 1e-6 * size * size {
            return None;
        }
        let plane = plane_new(a, along, cross3(normal, along))?;
        let on = |d: Vec3, axis: Vec3| crate::vector::dot(d.into(), axis.into());
        let up = plane_normal(&plane);
        if points.iter().any(|p| on(*p - a, up).abs() > 1e-9) {
            return None;
        }
        let flat: Vec<Vec2> = points
            .iter()
            .map(|p| Vec2::new(on(*p - a, plane.x), on(*p - a, plane.y)))
            .collect();
        let weights: Vec<f64> = b.ctrl().iter().map(|q| q.w).collect();
        let first = weights.first()?;
        let alike = weights.iter().all(|w| (w - first).abs() <= 1e-15 * first);
        let seg = match (flat.as_slice(), weights.as_slice()) {
            // (the weights of a conic's ends scaled to one, which only moves its parameter)
            ([a, apex, b], [w0, w1, w2]) => Seg2::Conic {
                a: *a,
                apex: *apex,
                b: *b,
                w: w1 / (w0 * w2).sqrt(),
            },
            ([p0, p1, p2, p3], _) if alike => Seg2::Cubic {
                p0: *p0,
                p1: *p1,
                p2: *p2,
                p3: *p3,
            },
            (ctrl, _) if alike => {
                let mut p = [Vec2::new(0.0, 0.0); MAX_BEZIER_CTRL];
                p.get_mut(..ctrl.len())?.copy_from_slice(ctrl);
                Seg2::Bezier {
                    n: u8::try_from(b.degree()).ok()?,
                    p,
                }
            }
            _ => return None,
        };
        Some(PathSpan::Curve { plane, seg })
    }

    /// The segment's length: a line's and an arc's in closed form, a free-form span's by its
    /// arc-length integral ([`SpaceBezier::length`]). `None` for a segment that does not
    /// evaluate.
    #[must_use]
    pub fn length(&self) -> Option<f64> {
        let l = match *self {
            PathSpan::Line { a, b } => len3(a - b),
            PathSpan::Arc {
                a, center, angle, ..
            } => len3(a - center) * angle.abs(),
            PathSpan::Curve {
                plane,
                seg: seg @ (Seg2::Line { .. } | Seg2::Arc { .. }),
            } => {
                return PathSpan::of_sketch(&plane, &seg).length();
            }
            PathSpan::Curve { .. } | PathSpan::Bezier(_) => self.space_bezier()?.length()?,
        };
        l.is_finite().then_some(l)
    }

    /// The point a fraction `f` (0…1) of the way along the segment by arc length, and the unit
    /// direction of travel there: a line's and an arc's in closed form (an arc's length grows
    /// with its angle), a free-form span's at the parameter where its arc-length integral reaches
    /// that fraction ([`SpaceBezier::along`]). `None` for a segment that does not evaluate or has
    /// no direction.
    #[must_use]
    pub fn along(&self, f: f64) -> Option<(Vec3, Vec3)> {
        let f = f.clamp(0.0, 1.0);
        match *self {
            PathSpan::Line { a, b } => Some((a + (b - a) * f, unit3(b - a)?)),
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => {
                let k = unit3(axis)?;
                let p = rotate_about(a, center, k, angle * f);
                Some((p, unit3(cross3(k, p - center) * angle.signum())?))
            }
            PathSpan::Curve {
                plane,
                seg: seg @ (Seg2::Line { .. } | Seg2::Arc { .. }),
            } => PathSpan::of_sketch(&plane, &seg).along(f),
            PathSpan::Curve { .. } | PathSpan::Bezier(_) => self.space_bezier()?.along(f),
        }
    }

    /// How far along `spans`, a path leading away from `corner` (each span starting where the
    /// one before it ends), it first lies more than `clear` beyond the plane through `corner`
    /// square to the unit `normal`, on the side the normal points to: arc length from the
    /// corner, exact on a line and over by at most a sixteenth of `clear` on a curve, and the whole
    /// length where the path never gets there. So a profile reaching no further than `clear` from
    /// the path cannot cross the plane at the first point found, which bounds where a mitre at the
    /// corner cuts its walls.
    ///
    /// Along a line the distance beyond the plane changes evenly, so the point is solved for. Along
    /// a curve it changes no faster than the arc length, so each step goes as far as the path
    /// still needs and cannot pass the first such point by more than the least step. `None` where a
    /// span does not evaluate or `clear` is not positive.
    #[must_use]
    pub fn length_until_beyond(
        spans: impl IntoIterator<Item = PathSpan>,
        corner: Vec3,
        normal: Vec3,
        clear: f64,
    ) -> Option<f64> {
        /// The most steps taken on curves; past them the rest of a curve counts by its whole length.
        const MOST: usize = 4096;
        let least = clear / 16.0;
        if least.is_nan() || least <= 0.0 {
            return None;
        }
        let beyond = |p: Vec3| crate::vector::dot((p - corner).into(), normal.into());
        let mut walked = 0.0;
        let mut steps = 0;
        for span in spans {
            let span = match span {
                PathSpan::Curve {
                    plane,
                    seg: seg @ Seg2::Line { .. },
                } => PathSpan::of_sketch(&plane, &seg),
                other => other,
            };
            let length = span.length()?;
            if let PathSpan::Line { a, b } = span {
                let (from, to) = (beyond(a), beyond(b));
                if from > clear {
                    return Some(walked);
                }
                if to > clear {
                    return Some(walked + length * ((clear - from) / (to - from)));
                }
                walked += length;
                continue;
            }
            let mut s = 0.0;
            loop {
                let (p, _) = span.along(if length > 0.0 { s / length } else { 1.0 })?;
                let short = clear - beyond(p);
                if short < 0.0 {
                    return Some(walked + s);
                }
                if s >= length || steps >= MOST {
                    break;
                }
                steps += 1;
                s = (s + short.max(least)).min(length);
            }
            walked += length;
        }
        Some(walked)
    }

    /// Whether `p` lies on or beyond the plane through `corner` square to `normal`, on the side
    /// the normal points to, and no further than `reach` from the corner: what a mitre there cuts
    /// away of a wall, whose path may cross the plane again further off.
    #[must_use]
    pub fn beyond_corner(p: Vec3, corner: Vec3, normal: Vec3, reach: f64) -> bool {
        crate::vector::dot((p - corner).into(), normal.into()) >= 0.0 && len3(p - corner) <= reach
    }

    /// The segment the other way round.
    #[must_use]
    pub fn reversed(&self) -> PathSpan {
        match *self {
            PathSpan::Line { a, b } => PathSpan::Line { a: b, b: a },
            PathSpan::Arc {
                center,
                axis,
                angle,
                ..
            } => PathSpan::Arc {
                a: self.end(),
                center,
                axis: axis * -1.0,
                angle,
            },
            PathSpan::Curve { plane, seg } => PathSpan::Curve {
                plane,
                seg: seg_reversed(&seg),
            },
            PathSpan::Bezier(b) => PathSpan::Bezier(b.reversed()),
        }
    }

    /// The segment moved to start at `start`, its end where it is, to close a small gap before it:
    /// a line runs from `start`, a free-form span's first control point moves there (no point of it
    /// moves further than the gap), and an arc is turned and scaled about its end, so it stays an
    /// arc of the same angle. `None` where a point of the segment would move further than `most`
    /// (an arc of nearly a full turn), or for a start that is not finite.
    #[must_use]
    pub fn starting_at(&self, start: Vec3, most: f64) -> Option<PathSpan> {
        let gap = start - self.start();
        let moved = len3(gap);
        if moved.is_nan() || moved > most {
            return None;
        }
        let bezier = |b: &SpaceBezier| {
            let mut ctrl = b.ctrl().to_vec();
            let first = ctrl.first_mut()?;
            *first = HPoint::weighted(start, first.w);
            SpaceBezier::new(&ctrl).map(PathSpan::Bezier)
        };
        match *self {
            PathSpan::Line { b, .. } => Some(PathSpan::Line { a: start, b }),
            PathSpan::Bezier(ref b) => bezier(b),
            PathSpan::Curve {
                seg: Seg2::Line { .. },
                ..
            } => Some(PathSpan::Line {
                a: start,
                b: self.end(),
            }),
            PathSpan::Curve {
                plane,
                seg: seg @ Seg2::Arc { .. },
            } => PathSpan::of_sketch(&plane, &seg).starting_at(start, most),
            PathSpan::Curve { .. } => bezier(&self.space_bezier()?),
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => {
                let end = self.end();
                let (from, to) = (a - end, start - end);
                let (l0, l1) = (len3(from), len3(to));
                // The farthest point of the arc from its end: its start up to half a turn, then
                // the point across the circle. A point moves its distance from the end times the
                // gap over the chord.
                let far = if angle <= std::f64::consts::PI {
                    l0
                } else {
                    2.0 * len3(a - center)
                };
                if !(l0 > 0.0 && l1 > 0.0 && far * len3(gap) <= most * l0) {
                    return None;
                }
                // The turn of `from` onto `to`: its cosine, and its axis times its sine.
                let scale = 1.0 / (l0 * l1);
                let c = crate::vector::dot(from.into(), to.into()) * scale;
                if c.is_nan() || c <= 0.0 {
                    return None;
                }
                let k = cross3(from, to) * scale;
                let turned = |v: Vec3| {
                    v * c + cross3(k, v) + k * (crate::vector::dot(k.into(), v.into()) / (1.0 + c))
                };
                Some(PathSpan::Arc {
                    a: start,
                    center: end + turned(center - end) * (l1 / l0),
                    axis: turned(axis),
                    angle,
                })
            }
        }
    }

    /// The segment carried by the rigid motion `point` of points and `vector` of directions
    /// (a placement); `None` where a carried span no longer evaluates.
    #[must_use]
    pub fn mapped(
        &self,
        point: impl Fn(Vec3) -> Vec3,
        vector: impl Fn(Vec3) -> Vec3,
    ) -> Option<PathSpan> {
        Some(match *self {
            PathSpan::Line { a, b } => PathSpan::Line {
                a: point(a),
                b: point(b),
            },
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => PathSpan::Arc {
                a: point(a),
                center: point(center),
                axis: vector(axis),
                angle,
            },
            PathSpan::Curve { plane, seg } => PathSpan::Curve {
                plane: plane_new(point(plane.origin), vector(plane.x), vector(plane.y))?,
                seg,
            },
            PathSpan::Bezier(b) => PathSpan::Bezier(b.mapped(point)?),
        })
    }

    /// A sketch segment on `plane` as the path segment that is the same curve: a line, an arc
    /// about the plane's normal, or the free curve on its plane.
    #[must_use]
    pub fn of_sketch(plane: &Plane, s: &Seg2) -> PathSpan {
        let w = |p: Vec2| plane_to_world(plane, p);
        match *s {
            Seg2::Line { a, b } => PathSpan::Line { a: w(a), b: w(b) },
            Seg2::Arc { center, sweep, .. } => PathSpan::Arc {
                a: w(seg_start(s)),
                center: w(center),
                axis: plane_normal(plane) * sweep.signum(),
                angle: sweep.abs(),
            },
            Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. } => PathSpan::Curve {
                plane: *plane,
                seg: *s,
            },
        }
    }

    /// The path with each free-form curve as the lines of its polyline within 0.01 mm, as the
    /// sheet sweeps follow it.
    #[must_use]
    pub fn flattened(path: &[PathSpan]) -> Vec<PathSpan> {
        path.iter()
            .flat_map(|s| match *s {
                PathSpan::Curve { plane, seg } => seg_polyline(&seg, 1e-2)
                    .windows(2)
                    .filter_map(|q| match q {
                        [a, b] => Some(PathSpan::Line {
                            a: plane_to_world(&plane, *a),
                            b: plane_to_world(&plane, *b),
                        }),
                        _ => None,
                    })
                    .collect(),
                _ => vec![*s],
            })
            .collect()
    }

    /// Points along the segment (an arc within `tol` of its chords), without its start.
    #[must_use]
    pub fn points_after_start(&self, tol: f64) -> Vec<Vec3> {
        match *self {
            PathSpan::Line { b, .. } => vec![b],
            PathSpan::Curve { plane, seg } => seg_polyline(&seg, tol)
                .into_iter()
                .skip(1)
                .map(|q| plane_to_world(&plane, q))
                .collect(),
            PathSpan::Bezier(b) => b.polyline(tol),
            PathSpan::Arc {
                a,
                center,
                axis,
                angle,
            } => {
                let Some(k) = unit3(axis) else { return vec![a] };
                let r = len3(a - center);
                let step = if r > tol {
                    2.0 * crate::det::acos(1.0 - tol / r)
                } else {
                    angle.abs()
                };
                let n = ((angle.abs() / step.max(1e-6)).ceil() as usize).clamp(1, 512);
                (1..=n)
                    .map(|i| rotate_about(a, center, k, angle * i as f64 / n as f64))
                    .collect()
            }
        }
    }
}

/// Whether `path` runs square to `normal` all the way: at `samples + 1` evenly spaced stations of
/// every span ([`PathSpan::along`]), its direction of travel is within `tol` (the sine of the
/// angle) of square to the normal. `false` for an empty path, a zero normal, or a span that does
/// not evaluate. A profile on a plane with that normal, carried along such a path with the path's
/// turns, stays in its plane (#29057).
#[must_use]
pub fn runs_square_to(path: &[PathSpan], normal: Vec3, samples: usize, tol: f64) -> bool {
    let Some(n) = unit3(normal) else { return false };
    let samples = samples.max(1);
    !path.is_empty()
        && path.iter().all(|s| {
            (0..=samples).all(|i| {
                s.along(i as f64 / samples as f64)
                    .is_some_and(|(_, t)| crate::vector::dot(n.into(), t.into()).abs() < tol)
            })
        })
}

/// Where a path bends more tightly than a section swept along it allows ([`folding_bend`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FoldingBend {
    /// The point on the path.
    pub at: Vec3,
    /// The path's radius of curvature there.
    pub radius: f64,
    /// How far the section reaches from the path there towards the inside of the bend, square to
    /// the path.
    pub reach: f64,
    /// The most it may reach there, square to the path, tilted to the path as it is: `radius`
    /// for a section square to the path, less for a tilted one, which folds sooner.
    pub allowed: f64,
}

/// Stations a free-form span's curvature is read at by [`folding_bend`].
const BEND_STATIONS: u32 = 256;

/// The free-form bend of `path` at which a section swept along it, turning with it, folds back
/// through itself, the worst of them. The section is the outlines `segs` drawn on `plane`, where
/// the path starts.
///
/// Along a path in one plane the section keeps its offsets along the direction of travel `T` and
/// across it, `N = up × T`. A point carried at offsets `a` and `b` moves at `(1 − κb) T + κa N`,
/// which passes through the section's plane (normal `n`) as `n_T (1 − κ (b − a n_N / n_T))`: it
/// turns back where `κ` times its offset along `d = N − T n_N / n_T` exceeds one. The section
/// folds where that holds for part of it and not for the rest.
///
/// The offset along `d` decides, but it is a distance from the path only where the section is
/// square to it (`n_N = 0`). So the answer gives the reach along `N`, and as the most allowed
/// that reach shrunk in the ratio of the radius to the offset along `d`: the section scaled
/// about the start to that size folds no longer.
///
/// Curvature is read at 257 stations of each free-form span lying in a plane; lines
/// and arcs are not looked at (the sweep turns a section about an arc's own axis). `None` when no
/// station folds, when the path leaves a plane, or when the section lies along the path.
#[must_use]
pub fn folding_bend(path: &[PathSpan], plane: &Plane, segs: &[Seg2]) -> Option<FoldingBend> {
    let curve = |s: &PathSpan| match s.flat().unwrap_or(*s) {
        PathSpan::Curve {
            plane,
            seg: seg @ (Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. }),
        } => Some((plane, seg)),
        PathSpan::Curve { .. }
        | PathSpan::Line { .. }
        | PathSpan::Arc { .. }
        | PathSpan::Bezier(_) => None,
    };
    let up = plane_normal(&path.iter().find_map(curve)?.0);
    if !runs_square_to(path, up, 64, 1e-6) {
        return None;
    }
    let dot = |a: Vec3, b: Vec3| crate::vector::dot(a.into(), b.into());
    let t = path.first()?.tangents()?.0;
    let across = cross3(up, t);
    let n = unit3(plane_normal(plane))?;
    let through = dot(n, t);
    if through.abs() < 1e-6 {
        return None;
    }
    let d = across - t * (dot(n, across) / through);
    let start = path.first()?.start();
    let extent = |d: Vec3| section_reach(plane, segs, start, d);
    let (most, least) = (extent(d), -extent(d * -1.0));
    let mut worst: Option<(f64, FoldingBend)> = None;
    for (plane, seg) in path.iter().filter_map(curve) {
        for i in 0..=BEND_STATIONS {
            let u = f64::from(i) / f64::from(BEND_STATIONS);
            let ds = seg.derivatives(u, 2)?;
            let first = plane_dir_to_world(&plane, *ds.first()?);
            let second = plane_dir_to_world(&plane, *ds.get(1)?);
            let speed = len3(first);
            if speed <= 1e-9 {
                continue;
            }
            let k = dot(cross3(first, second), up) / (speed * speed * speed);
            let (far, near, offset, inward) = if k > 0.0 {
                (k * most, k * least, most, across)
            } else {
                (k * least, k * most, -least, across * -1.0)
            };
            if far > 1.0 + 1e-6 && near < 1.0 && worst.is_none_or(|(w, _)| far > w) {
                let radius = 1.0 / k.abs();
                let reach = extent(inward);
                let bend = FoldingBend {
                    at: plane_to_world(&plane, seg.point_at(u)),
                    radius,
                    reach,
                    allowed: radius * reach / offset,
                };
                worst = Some((far, bend));
            }
        }
    }
    worst.map(|(_, b)| b)
}

/// The farthest the outlines `segs` on `plane` reach from `start` along `d`, never more than
/// they really do: exactly for lines and arcs, by 65 points on a free-form piece.
fn section_reach(plane: &Plane, segs: &[Seg2], start: Vec3, d: Vec3) -> f64 {
    let along = |q: Vec2| crate::vector::dot((plane_to_world(plane, q) - start).into(), d.into());
    let toward = Vec2::new(
        crate::vector::dot(plane.x.into(), d.into()),
        crate::vector::dot(plane.y.into(), d.into()),
    );
    segs.iter().fold(f64::MIN, |most, seg| match *seg {
        Seg2::Line { a, b } => most.max(along(a)).max(along(b)),
        Seg2::Arc {
            center,
            radius,
            start: from,
            sweep,
        } => {
            let ends = most
                .max(along(seg.point_at(0.0)))
                .max(along(seg.point_at(1.0)));
            let at = crate::det::atan2(toward.y, toward.x);
            let turned = if sweep >= 0.0 { at - from } else { from - at };
            match toward.normalized() {
                Some(u) if turned.rem_euclid(std::f64::consts::TAU) <= sweep.abs() => {
                    ends.max(along(center + u * radius))
                }
                Some(_) | None => ends,
            }
        }
        Seg2::Cubic { .. } | Seg2::Conic { .. } | Seg2::Bezier { .. } => (0..=64)
            .map(|i| along(seg.point_at(f64::from(i) / 64.0)))
            .fold(most, f64::max),
    })
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
