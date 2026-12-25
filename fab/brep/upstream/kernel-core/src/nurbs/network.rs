//! Surfaces through curve networks (Boundary Surface): one non-rational B-spline surface through
//! curves in one direction (a loft that skins them), or through curves in two directions that
//! cross each other (a Gordon surface; with two curves each way, the bilinearly blended Coons
//! patch). A boundary curve may carry a continuity condition with a neighbouring face
//! ([`CrossFace`]): G1, the surface leaves that face tangent to it, or G2, with its normal
//! curvature as well.
//!
//! Upstream: none (not upstream; solidcore-native). Moved from SolidCraft's
//! `crates/kernel/src/network.rs` with its results (#23840): the method below is that
//! construction's, on the kernel's spline space ([`crate::geom::spline_space`]).
//!
//! | Rust                 | Upstream |
//! |----------------------|----------|
//! | [`network_surface`]  | none     |
//! | [`NetCurve`], [`PointCurve`], [`CrossFace`], [`FaceFrame`], [`Condition`] | none |
//! | [`NetworkSurfaceRefusal`]   | none     |
//!
//! Method:
//! - Each curve is measured by (normalised) arc length. Where curves of the two directions cross
//!   (`closest`: refused when they miss by more than the crossing tolerance, or cross twice),
//!   the crossing positions give the network's parameters: `ū_j` (where v-curve `j` crosses the
//!   u-curves) and `v̄_i` the other way, averages of the relative positions over the curves.
//!   With curves in one direction only, `v̄_i` is the mean distance between neighbours (chord
//!   length, NURBS Book §9.2.1 applied across).
//! - Each curve is reparameterised onto the network parameter by a monotone cubic through its
//!   crossings, so that every u-curve passes crossing `j` at `ū_j`; the small gap at a crossing
//!   (within tolerance) is closed by moving each curve onto the crossing's mid-point, the move
//!   spread linearly between crossings.
//! - All curves of one direction, and the cross-boundary derivative functions, are fitted in one
//!   common cubic spline space whose breaks include every crossing parameter (refined where a
//!   fit misses, until each is within tolerance at the quarter points and the midpoint of every
//!   span: a sampled check, not a bound, [`fit_direction`]): so they are compatible from the
//!   start and pass exactly through the crossing points.
//! - The surface is Gordon's `S = P_u + P_v − P_uv` (W. J. Gordon, "Spline-blended surface
//!   interpolation through curve networks", 1969; the NURBS Book, ch. 10, interpolation of a
//!   bidirectional curve network): `P_u` interpolates the u-curves across v (skinning: the same
//!   interpolation applied to every column of control points), `P_v` the v-curves across u, and
//!   `P_uv` the crossing points both ways, by the same two interpolation operators. `S` then
//!   reproduces every curve. Two curves each way and linear operators give the bilinearly blended
//!   Coons patch (S. A. Coons, 1967); curves in one direction only give `S = P_u`.
//! - A continuity condition enters the across-v operator as Hermite end conditions (NURBS Book
//!   §9.2.2): the surface's first (G1) and second (G2) v-derivatives along the boundary curve.
//!   The first lies in the face's tangent plane, pointing away from the face (or into it at the
//!   far end); the second has the normal component `II(T, T)` that matches the face's normal
//!   curvature in that direction (the face's second fundamental form). A curve that crosses
//!   such a boundary is part of the surface, so it must already leave the face tangent to it
//!   (G1) and with its curvature (G2), within tolerance; otherwise the network is refused,
//!   naming the curve.
//! - A condition carries a tangent strength `σ` ([`Condition::strength`], #24168): a factor on
//!   the length of the first cross derivative, `T_σ = σ T`. Tangency fixes the direction in
//!   which the surface leaves the face, not how far it runs that way before it turns; that
//!   length is `σ` times the step to the neighbouring curve. Between crossings the natural
//!   tangent's components `a` (outward) and `c` (along the curve) are both scaled, so the
//!   tangent keeps its direction. At a crossing the field is the crossing curve's derivative
//!   (the surface contains the curve), so that curve's speed where it ends on the conditioned
//!   curve is scaled too: its placement's end slope is `σ` times the end secant
//!   ([`Monotone::with_end_factors`]). Through three nodes or more the placement's end interval
//!   runs its strength-1 cubic at another speed (a quartic change of parameter), so the
//!   placement is as smooth at its inner nodes as at strength 1, and so is the surface. Scaling
//!   the end cubic's slope instead left a jump in the placement's second derivative at the
//!   first inner node: a misfit along the curve that the fit, with a simple knot there, met
//!   only at its finest refinement or not at all (#24168 review). A double knot there in the
//!   fitting space would fit that placement too, but it would leave the whole surface only C1
//!   along that parameter line. The corrections are `σ` times today's, and the whole field is
//!   `σ` times today's (to the shift that closes a crossing's gap, which is not scaled).
//!   Every `σ` in `(0, 3]` keeps the placement increasing for any network (Fritsch and
//!   Carlson's square through two nodes; the change of parameter for any `σ` below 5 through
//!   more), so the field and the crossing curves always agree and no strength in range is
//!   clamped or refused at a crossing; the one exception is a crossing curve between exactly
//!   two conditioned curves both at 3, which stands still at its middle: there it moves only
//!   by the shift that closes its crossings' gaps, and where that does not keep it moving the
//!   fold check below finds the surface without a normal. G2 uses the same `a` and `c`: the normal part
//!   of the second derivative is `II(σ d, σ d) = σ² II(d, d)`, so the normal curvature
//!   `II(d, d) / |d|²` across the curve is the face's at any `σ`. A crossing curve's normal
//!   curvature `d₂·n / |d₁|²` is unchanged by its new speed where it lies in the face; where it
//!   leans out of the face by `θ` (within 1°) its new acceleration along itself adds
//!   `sin θ s'' / s'²`. The G2 check therefore reads each crossing curve on its strength-1
//!   placement ([`Placement::ders_at_one`]): the same curve, so what it accepts does not depend
//!   on the strength, and at strength 1 it is the check as it was.
//! - Where conditions sit both ways, each family's strength speeds the other family's
//!   placements where they leave its curve: `σ_u` the v-curves at the u-curve, `σ_v` the
//!   u-curves at the v-curve. The twist each field asks for at a corner (its derivative along
//!   its own curve) is its strength times the derivative of the step to its neighbour, taken
//!   along curves that the other family's strength speeds there: both twists scale by
//!   `σ_u σ_v` (to the share of the corrections), not by one strength each. Between crossings
//!   a field is `σ`
//!   times its strength-1 value only where the other family's strength is 1: its natural part
//!   is the step between curves of its own family, whose placements the other strength speeds
//!   near the corners (at `[2, 2]` the field is 2.000 to 2.010 times strength 1's, its direction
//!   off by up to 3e-3 rad). The Gregory-weighted residuals take what that leaves as they take
//!   faces that bend differently. A strength of exactly 1 takes the path without it.
//! - A strength above 1 can fold the surface (#24168 review). A surface folds where its normal
//!   `N = S_s × S_t` (`s` along the conditioned curve, `t` across) vanishes: it has no tangent
//!   plane there and turns back over itself. `N` is continuous, so it cannot reverse without
//!   passing through 0: a vanishing normal is also the only way the surface turns inside out.
//!   Across two curves with one condition the section is `p + σ T v + (D − σ T) v²`, whose
//!   derivative `σ T (1 − 2v) + 2 D v` runs along the segment from `σ T` to `2 D − σ T`. With
//!   `T` the natural tangent (along the face's outward direction, as long as the step, at the
//!   angle `φ` to it) and the step square to the curve, its part square to `D` is
//!   `σ |T| sin φ (1 − 2v)`, 0 only at `v = ½`, where its part along `D` is `|D|`. So for
//!   `φ > 0` the section never stops: past `σ = 2 / cos φ` it runs beyond the neighbour and
//!   comes back to it, an overhang, and the surface is regular (its normal turns past 90° from
//!   the face's at large strengths, which is no fold). For `φ = 0` it stops at the neighbour at
//!   `σ = 2` and inside past it: a fold. Two conditions give the cubic Hermite of end slopes `α`
//!   and `β` along the step (in steps); in the plane of the step it stops inside only past
//!   Fritsch and Carlson's square, which `α, β ≤ 3` reach only at its corner `α = β = 3`. More
//!   curves give the operator's cubic through the inner curves as well, which can stop past
//!   the first of them: lines at y = 0, 2.5 and 10 with the edge at 0 stop at `v = 5/12` from
//!   `σ = 25/13`. With crossing curves the surface is not the operator: at each crossing it is
//!   the crossing curve, whose placement increases but between two conditioned curves at 3,
//!   and between crossings the operator carries only the field's part that the crossings do
//!   not (a Coons patch whose crossing lines run along the step does not fold at 3).
//!
//!   So the check ([`check_folds`]) reads the built surface wherever the strength changes it,
//!   which is in general every patch: the operator's basis for an end derivative is a cubic
//!   through the curves, 0 on no span, and the crossing curves' placements change on their end
//!   intervals. On each Bézier patch, in its own unit parameters, `S_s` and `S_t` are
//!   polynomials, and so is `q = |N|² − tol² |S_s|²` (of degrees (10, 10) on a bicubic). It is
//!   at most 0 where the part of `S_t` square to the curve, `|N| / |S_s|`, is within the
//!   field's fitting tolerance `tol` of 0 (1e-4 of the field's size, so the test does not
//!   depend on the network's size): there the construction does not tell the surface from a
//!   singular one. Its Bernstein coefficients bound it on the patch in both parameters
//!   (Farouki and Rajan), each computed with a bound of its rounding ([`Bounded`]: the
//!   extraction's knot insertions, the derivatives, every product): all above their bound,
//!   `q > 0` on the patch; a corner coefficient at or below minus its bound (the value there),
//!   `q ≤ 0` at that corner. A fold across a line has `q ≤ 0` only in a band about
//!   `tol / |∂_t S_t|` wide, which corners at a fixed level miss, so a cell where `N` turns over
//!   (`N·e` changes sign between two corners) while its part square to `e` stays within
//!   `tol |S_s|` everywhere also shows `q ≤ 0`, at the point between ([`folds_across`]). A
//!   cheaper sufficient test for `q > 0` runs first ([`regular_along`]): with `e` the unit
//!   normal at the cell's centre, `N·e` above `tol` times a bound of `|S_s|` on the whole cell.
//!   A patch that is neither shown regular nor shown to fold is quartered, at most
//!   [`FOLD_LEVELS`] times. An overhang's normal turns but does not vanish, so its cells are shown regular
//!   once they are small enough. A surface shown regular on every cell builds.
//!
//!   A defect strength 1 has too is not the strength's. A three-sided patch is singular at its
//!   apex at any strength (`S_s = 0` and `N = 0` there, so `q = 0` and no cell beside it is
//!   shown regular); a field singular on its curve is singular at strength 1 too (the strength
//!   lengthens it, it does not turn it). So where the requested surface is not shown regular
//!   everywhere, the surface with every strength at 1 is built too (the same curves,
//!   crossings and network parameters; its fold check is not run), and both are read in one
//!   space (their knot vectors merged and both nets embedded, so their patches are the same).
//!   A cell counts against the strengths only where strength 1 is shown regular on it. There a
//!   corner where the requested surface folds refuses the strength
//!   ([`NetworkSurfaceRefusal::StrengthFolds`]), and a last cell neither shown regular nor
//!   folded leaves it not proved ([`NetworkSurfaceRefusal::StrengthNotProved`]): building
//!   could build a fold, and refusing it as a fold would claim one that was not shown. A last
//!   cell where strength 1 is not shown regular either is strength 1's and is passed over.
//!   This needs no rule for exact crossings: a crossing curve that stands still has `S_t = 0`
//!   and `q = −tol² |S_s|² < 0` on its column, where strength 1's runs; one kept moving by its
//!   shift is regular where the shift is above the tolerance.
//!
//!   The largest strength that fits is estimated on the cells found: the surface at
//!   `1 + τ (σ − 1)` for each strength `σ` is taken as strength 1's plus `τ` times the change
//!   to the requested one, exact at both ends (and between them for a loft of G1 curves,
//!   linear in the strengths), and bisection gives the largest `τ` shown regular on those
//!   cells. It comes from the two surfaces, not from building again. The refusal names the
//!   checked curve nearest the cells that fold (the first of those as near).
//!
//!   The check's work is fixed: one cell per patch of each surface it reads and
//!   [`FOLD_EXTRA_CELLS`] more, counted over every cell it encloses, with the kernel's cancel
//!   token polled at each; it has no recursion. A cancel stops the construction. Work that
//!   runs out leaves the strength not proved, as the kernel's certificates refuse what they
//!   cannot certify (`docs/definitions-and-certificates.md`, invariant 12): only a strength
//!   above 1 reaches the check, so no network that built without a strength is refused by it.
//!
//!   The check runs only for strengths above 1 (a [`FoldCheck`] is made only there), so a
//!   network whose strengths are all at most 1 is never refused by it, and strength 1 builds
//!   without it, bit for bit the construction without a strength. Below 1 the sections derived
//!   above do not stop: across two curves the part of the section's derivative along `D` at
//!   `φ = 0` is `|D| (σ + 2 (1 − σ) v) ≥ σ |D|`, and two conditions stay inside Fritsch and
//!   Carlson's square.
//! - The three surfaces are brought into one space ([`embed`]: Bézier degree elevation and knot
//!   insertion) and summed.
//! - A side may collapse to a point ([`PointCurve`]: the apex of a three-sided patch, where the
//!   two sides beside it meet). The curves through it cross it at the point itself, so the side
//!   stays one point; the surface is singular there, as a three-sided tensor patch must be.
//!
//! - Conditions may sit on the first and last curves of both directions (#23840). Where two
//!   conditioned curves meet, the surface has one twist (its mixed second derivative), and each
//!   cross-boundary field has its own there. They agree only when the two faces bend alike at
//!   the corner (S. A. Coons, 1967: the twist compatibility of a patch with cross-boundary
//!   derivatives). So each field `T` is split into a coarse part `c` (its values at the
//!   crossings, and a twist `X` at a corner: the mean of the two fields' there) and a residual
//!   `ρ = T − c`. The coarse parts give a Boolean sum `C` as above, and each residual is added
//!   with a weight after Gregory (J. A. Gregory, "Smooth interpolation without twist
//!   constraints", 1974; R. E. Barnhill and J. A. Gregory, "Compatible smooth interpolation in
//!   triangles", 1975): `S = C + Σ β(t) ρ(s) a(s)² / (a(s)² + b(t)²)`, with `s` along the
//!   field's curve, `t` across, `β` the across operator's basis for the field's derivative, `a`
//!   the product of the distances to the conditioned crossing curves and `b` the same product
//!   over the conditioned curves of the field's own family ([`Weighted`]). The weights of the
//!   two families add to 1, so `X` cancels and the surface does not depend on it; each weight
//!   is 1 on its own curve and 0 on the crossing ones, so the surface takes each field exactly
//!   along its curve. The squares keep the surface from bending off a face just inside its
//!   edge, which a weight `a / (a + b)` does. A weighted term is not a polynomial: it is
//!   fitted ([`fit_weighted`]) on a mesh graded toward each corner, so that the misfit the two
//!   twists force stays in one small cell there, and a corner whose faces have no common
//!   tangent plane is refused ([`NetworkSurfaceRefusal::CreasedCorner`]). With conditions on
//!   one direction only there is nothing to weight: the construction is the one above. G2 on
//!   curves of both directions is not supported yet.
//! - Closed curves (#34061): curves of one direction that close on themselves (their ends within
//!   the crossing tolerance) are rings round a tube, and the surface is periodic along them. They
//!   are put in the u-direction. Each ring is read from a seam: with curves across, where the
//!   first of them (as the caller gave them) crosses it, so that the seam is that curve; with
//!   none (a loft of rings), the first ring's start and the nearest point of each next ring to
//!   the seam before it. Round a ring and back to its seam is one more crossing, the seam's
//!   again at `ū = 1`, so the network parameters and each ring's placement run from 0 to 1 as
//!   for an open curve; the placement takes its end slopes from the interval either side of the
//!   seam, so a ring runs through it at one speed. The u-direction's fit and the operator
//!   across the u-curves are then periodic cubic interpolation (values at the breaks but the
//!   last, the seam closing with value, slope and curvature: `Interpolant::periodic`), in the
//!   clamped space, so the rest of the construction (the skin across v, the embeddings, the
//!   Boolean sum) is the one above and the surface is C2 across its seam as at any other break.
//!   Its first and last control columns are then set equal, so its seam is one curve. Which way
//!   round each ring runs: its crossings' order with three curves across or more, else the way
//!   of the ring before it (the nearer way at equal arc length from the seams). A point may be
//!   a ring (a cone's apex). Not built yet, and refused naming the curves: closed curves both
//!   ways (a torus's network), a continuity condition on a ring; a condition on a curve across a
//!   tube is inside the network. A direction of closed and open curves is refused.
//!
//! Deviations: none (no upstream counterpart). Refusals are [`NetworkSurfaceRefusal`]s naming each
//! curve by its family and its index in the caller's list ([`CurveId`]), where the SolidCraft
//! copy formatted a message with its label. Input is hostile: sizes are capped, every
//! evaluation is checked, and nothing here panics. No recursion.

use crate::error::nurbs::NurbsFailure;
use crate::error::{Result, SolidError};
use crate::geom::certified::above;
use crate::geom::spline_space::{
    contract, embed, tensor_fit, Cond, Interpolant, Linear, Monotone, Space, MAX_END_FACTOR,
};
use crate::kernel::Kernel;
use crate::math::{clamp_to, det, Vec3, EFF_ZERO_PARAM};
use crate::nurbs::b_spline_surface::BSplineSurface;
use crate::nurbs::math::{gamma, CPoint};
use crate::nurbs::srf_basic::Surface;
use crate::nurbs::srf_tool::p1::decompose_to_bez;
use crate::offset::construction::bernstein::{
    cross_bounded, deriv_u3_bounded, deriv_v3_bounded, dot_bounded, Bernstein2, Binomials, Bounded,
    Bounded3,
};
use crate::query::api_queries::point_distance;

pub mod sources;

const OP: &str = "nurbs::network";

/// Whether `a > b` (false where either is NaN).
fn gt(a: f64, b: f64) -> bool {
    matches!(a.partial_cmp(&b), Some(core::cmp::Ordering::Greater))
}

/// Most curves in one direction of a network. 64 lets a surface run through many sections (a
/// texture lofted through 50 slices, #29082); the fit stays bounded by [`MAX_SPANS`] spans each way,
/// and the crossings to find by at most 64 × 64.
pub const MAX_NETWORK_CURVES: usize = 64;
/// Most spans of the common fitting space in one direction.
const MAX_SPANS: usize = 512;
/// Breaks closer than this are one break ([`sorted_breaks`]): the network parameter carries
/// about 1e-13 of rounding from the curves' crossings, so finer breaks resolve nothing. A
/// corner's graded mesh ([`fit_weighted`]) stops above it.
const BREAK_GAP: f64 = 1e-12;
/// Where the fits of one direction are checked in each span ([`fit_direction`]) and a corner's
/// weighted terms in each cell ([`fit_weighted`]), as fractions of the span or cell: the quarter
/// points and the midpoint. The error of a cubic that meets its data at a
/// cell's ends is `f⁗ h⁴ t²(1 − t)² / 24` (NURBS Book §9.2, Hermite remainder), largest at the
/// midpoint; at the quarter points alone a check sees `t²(1 − t)²` at 9/16 of that peak.
const SAMPLES: [f64; 3] = [0.25, 0.5, 0.75];
/// The largest value, over the cells of a mesh graded by halving toward an end ([`graded`]),
/// of the cubic spline with values 0 at every break, slope 1 at that end and slope 0 at the
/// other, in units of the smallest cell's width `ε` ([`fit_weighted`]). The slopes `m_k` at the
/// breaks follow from the continuity of the second derivative, `h_k m_(k−1) + 2 (h_(k−1) + h_k)
/// m_k + h_(k−1) m_(k+1) = 0`; on cells `ε, ε, 2ε, 4ε, …` they give `m_1 = −0.2743`, and the
/// first cell's cubic `ε (τ (1 − τ)² − m_1 τ² (1 − τ))` peaks at `0.1706 ε`. Each cell further
/// out is twice as wide and its slopes about 0.35 times as large, so the first cell holds the
/// peak (computed for 0 to 12 halvings, with spans beyond the graded ones from a quarter to
/// four times as wide as the last of them).
const CORNER_PEAK: f64 = 0.171;
/// The largest value in a fit's end span, in units of the span's width `h`, of the cubic spline
/// with values 0 at every break, slope 1 at that end and slope `m₁` at the next break: the
/// misfit a slope error of 1 at an end that gives one derivative leaves there
/// ([`fit_direction`]; two derivatives: [`G2_LEAN_PEAK`]). In the end span it
/// is `h (τ (1 − τ)² − m₁ τ² (1 − τ))`. The continuity of the second derivative at the next
/// break gives `2 (h + h₁) m₁ = −h₁ − h m₂`; with `|m₂|` below `|m₁|` (each slope a fraction of
/// the one before), `|m₁| < 1/2` for any next span `h₁` (`2 − √3` on even spans), and the cubic
/// stays below `0.193 h`.
const LEAN_PEAK: f64 = 0.2;
/// [`LEAN_PEAK`] at an end that gives two derivatives (G2). The end span has a knot at its
/// middle and no value there. In units of the span's width, the error with value 0, slope 1 and
/// second derivative 0 at the end is `e = τ + a τ³` up to `τ = 1/2`, and
/// `τ + a τ³ − 8 (1 + a) (τ − 1/2)³` past it (0 at `τ = 1`). Its slope there is `m₁ = −5 − 3a`
/// and its second derivative `−24 − 18a`, which continuity sets to `−λ m₁` for a `λ > 0` that
/// the spans beyond decide: `a = −(24 + 5λ) / (18 + 3λ)`, from −4/3 to −5/3 (−1.455 on even
/// spans). The peak, `(2/3) / √(−3a)`, is then at most 1/3. On even spans the error is 0.227,
/// 0.318 and 0.193 at the samples ([`SAMPLES`]).
const G2_LEAN_PEAK: f64 = 1.0 / 3.0;
/// The misfit a kink leaves at the quarter point nearer it, in units of `h J` (`h` the span's
/// width, `J` the jump of the slope), when the kink sits at a break of equal spans
/// ([`fit_direction`]'s length floor). Take `|x|` (`J = 2`) on breaks at the integers: the
/// spline is even, so its slope at 0 is 0 and the error `e = s − |x|` has the slope `m₀ = −1`
/// there from the right, values 0 at every break, and continuous second derivative at the
/// others: `m_(k−1) + 4 m_k + m_(k+1) = 0`, whose decaying solution is `m_k = m₀ (√3 − 2)^k`.
/// On `[0, 1]`, `e(τ) = m₀ τ (1 − τ)² − m₁ τ² (1 − τ)` with `m₁ = 2 − √3`, which is
/// `−(9 + 3 (2 − √3)) / 64 = −0.1532` at `τ = 1/4`: `0.0766 h J`. Between two pieces of speed
/// `σ` that meet at an angle `θ`, `J = 2 σ sin(θ/2)`, so the misfit is `2 · 0.0766 · L
/// sin(θ/2)` for a span of length `L = σ h`. At `τ = 1/2` the same error is
/// `−(1 + (2 − √3)) / 8`: `0.0792 h J`, 1.035 times this. The late-miss rules judge the quarter
/// points only ([`fit_direction`]).
///
/// It is that value, not a lower bound. Computed for the review of #24604: a kink inside a
/// span leaves as little as 0.060 `h J` on equal spans (17 % into the span), 0.040 on the
/// meshes grading makes, and less in the first spans from the network's end. So the floor
/// stops a kink above [`TANGENT_TOL`] at a break of equal spans; one up to about 1.3 times
/// `TANGENT_TOL` inside the network, and larger ones in the first spans from an end, can be
/// split far enough past the last level of equal spans to be fitted. A lower constant would
/// stop those too, but would also refuse valid smooth input that builds with this one: a line
/// with an arc of radius 1 mm between 20 mm lines, smooth 45° turns of radius 0.5 mm on curves
/// of 80 to 200 mm, at the fit tolerance of 1e-4 mm.
const KINK_QUARTER: f64 = 0.0766;
/// The narrowest half width of an end span where a target gives two derivatives (G2), once
/// the span is at [`fit_direction`]'s last level of equal spans or past it. Its interpolation
/// system has rows of second
/// derivatives that grow as the inverse square of that span's width, and the LU's pivot floor
/// (1e-13 of its largest entry, `crate::geom::spline_space`) refuses the system as singular,
/// an untyped failure, when the end span is about 2.7e-6 wide (a prototype of the system on
/// 8 spans with the end span halved, measured for the design in #24604). A miss
/// splits such an end span only while its half width is at least the floor, which leaves it at
/// least 1e-4 wide, 37 times that; grading leaves it at least 2e-4 wide. A miss that the leans
/// account for has its own floor ([`G2_LEAN_FLOOR`]).
const G2_END_FLOOR: f64 = 1e-4;
/// [`G2_END_FLOOR`] for a miss that the target's leans account for at every sample that misses
/// ([`lean_responses`]). Such a miss falls in proportion to the end span's width (at most
/// `h |d1| sin θ / 3`, [`G2_LEAN_PEAK`]), so the span that fits can be narrower than the
/// general floor leaves it: a line 10 long leaning 0.5° at strength 3 misses by 1.02e-5 at the
/// middle of a span `2^-13` wide, at a tolerance of 1e-5. Such a miss splits the end span while
/// its half width is at least this floor, which leaves it at least 2e-5 wide: 7 times the
/// singular width, so 55 times the pivot at which the LU refuses (it goes as the width squared).
/// Halving reaches a width below 4e-5, where a lean with `|d1| sin θ` up to 0.75 fits at 1e-5; a
/// larger one is refused.
const G2_LEAN_FLOOR: f64 = 2e-5;
/// A span of a cross-boundary field is refused as not fitted only when its half width (in the
/// network parameter) is below this, the width an end span with two derivatives is split to
/// ([`G2_END_FLOOR`]). A field has no tangent whose kink the length rule of a curve could
/// judge: it is made of the face's derivatives, which have a kink where the edge crosses a knot
/// line of the face, and the misfit there falls with the span's width. A field that jumps never
/// fits, and is refused at this width.
const FIELD_FLOOR: f64 = 1e-4;
/// Fewest spans the fitting starts with in one direction.
const MIN_SPANS: usize = 8;
/// Samples of a curve's arc-length table (its joints are added to them).
const TABLE: usize = 256;
/// Most joints of one curve ([`NetCurve::joints`]). A curve with more joints is refused
/// ([`NetworkSurfaceRefusal::TooManyPieces`]). It is above
/// [`sources::MAX_CHAIN_CURVES`], so every chain of sketch curves a source accepts fits; only a
/// chain of a body's edges, which has no limit of its own, can reach it.
const MAX_JOINTS: usize = 1024;
/// How far a curve that crosses a G1 or G2 boundary may lean out of the face's tangent plane
/// there (radians, about 1°).
const TANGENT_TOL: f64 = 0.0175;
/// How much a curve that crosses a G2 boundary may differ from the face's normal curvature in
/// its direction there, relative to that curvature (or to one over the network's size, when
/// larger).
const CURVATURE_TOL: f64 = 0.02;
/// The largest tangent strength ([`Condition::strength`]): the largest factor on a crossing
/// curve's end speed that keeps its placement increasing for any network
/// ([`MAX_END_FACTOR`], Fritsch and Carlson's square), except a crossing curve between exactly
/// two conditioned curves both at this strength, which stops at its middle (the fold check
/// refuses the surface there unless the shift that closes its crossings' gaps keeps it
/// moving). Past
/// it the largest strength that fits would depend on the slope beside the end, so a strength
/// would build on one network and be refused on the next. It bounds the placements only: the
/// section across a conditioned curve can fold at a lower strength (2 across two curves whose
/// step runs along the face), which is checked per network
/// ([`NetworkSurfaceRefusal::StrengthFolds`]).
pub const MAX_STRENGTH: f64 = MAX_END_FACTOR;
/// How many equal steps the check of a cross-boundary field takes along its curve
/// ([`EndCondition::scale`]).
const FIELD_STEPS: u32 = 32;
/// The smallest tangent strength ([`Condition::strength`]). The construction holds for every
/// strength above 0 (at 0 the crossing curves stand still at the face and the surface has no
/// tangent there); this bound is a choice of how sharp a turn the edge may take. Across two
/// curves the section is the quadratic `p + σ T v + (D − σ T) v²`, whose curvature at the edge
/// is `2 |T × D| / (σ² |T|³)`: it grows as `1 / σ²`. At 0.1 the surface turns 100 times as
/// sharply at the edge as at strength 1, a crease to the eye, while the length that leaves no
/// overshoot past a neighbour, the step's part along the face `D·b` (strength `cos φ`, `φ` the
/// angle between the face and the step), stays within reach for faces up to 84° to the step.
pub const MIN_STRENGTH: f64 = 0.1;

fn bad(reason: &'static str) -> SolidError {
    SolidError::invalid_input(OP, reason)
}

/// A curve of a network: its points along a parameter running over `[0, 1]` (any regular
/// parameterisation; the network measures its arc length).
pub trait NetCurve {
    /// The point at `t`, or `None` where the curve cannot be evaluated.
    fn point(&mut self, t: f64) -> Option<Vec3>;

    /// A side collapsed to a point (a three-sided patch: the apex where two sides meet). Any
    /// other curve of no length is refused.
    fn is_point(&self) -> bool {
        false
    }

    /// Where two of the curve's pieces meet with the largest change of direction, and that
    /// change (radians, from 0 for pieces that meet tangent to π for one that turns back): named
    /// when the curve cannot be fitted. `None` for a curve of one piece.
    fn sharpest_joint(&self) -> Option<(Vec3, f64)> {
        None
    }

    /// The parameters in `(0, 1)` where two of the curve's pieces meet. The curve may change
    /// speed there, and its derivatives may jump: the network measures it, and fits it, piece by
    /// piece. None for a curve of one piece.
    fn joints(&self) -> Vec<f64> {
        Vec::new()
    }
}

/// A side of a network collapsed to one point: the apex of a three-sided patch, where the two
/// sides beside it meet.
pub struct PointCurve(pub Vec3);

impl NetCurve for PointCurve {
    fn point(&mut self, _: f64) -> Option<Vec3> {
        Some(self.0)
    }

    fn is_point(&self) -> bool {
        true
    }
}

/// A face along a boundary curve, seen from a point of the curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceFrame {
    /// The face's unit normal there.
    pub normal: Vec3,
    /// A unit vector in the face's tangent plane, square to the curve, pointing away from the
    /// face (out across its edge).
    pub outward: Vec3,
    /// The face's second fundamental form against `normal` (`II(w, w)`: the normal component of
    /// the second derivative of a curve on the face with first derivative `w`), in the
    /// orthonormal basis of the tangent asked about `t` (made unit in the tangent plane, running
    /// the way it was given) and `outward` `b`: `[II(t, t), II(t, b), II(b, b)]`.
    pub form: [f64; 3],
}

/// The face a boundary curve runs along: its frame at a point of the curve (`tangent`: the
/// curve's direction there, either way).
pub trait CrossFace {
    /// The frame at `at`, or `None` where the face cannot be evaluated there.
    fn frame(&mut self, at: Vec3, tangent: Vec3) -> Option<FaceFrame>;
}

/// How smoothly a surface meets a neighbouring face across a boundary curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Continuity {
    /// Position only.
    #[default]
    G0,
    /// Tangent: the same tangent plane along the curve.
    G1,
    /// Curvature: the same tangent plane and normal curvature along the curve.
    G2,
}

impl Continuity {
    /// The number of cross-boundary derivatives it fixes.
    pub fn order(self) -> usize {
        match self {
            Continuity::G0 => 0,
            Continuity::G1 => 1,
            Continuity::G2 => 2,
        }
    }
}

/// A boundary curve's continuity with the face beside it.
pub struct Condition<'a> {
    /// How smoothly the surface meets the face.
    pub continuity: Continuity,
    /// The face.
    pub face: Box<dyn CrossFace + 'a>,
    /// The tangent strength (G1 and G2): a factor on the length of the surface's tangent across
    /// the curve, 1 for the step to the neighbouring curve. Less than 1 turns sooner after the
    /// edge, more than 1 follows the face further. From [`MIN_STRENGTH`] to [`MAX_STRENGTH`];
    /// the module documentation derives what it scales.
    pub strength: f64,
}

impl<'a> Condition<'a> {
    /// The condition with `continuity` against `face`, at strength 1.
    pub fn new(continuity: Continuity, face: Box<dyn CrossFace + 'a>) -> Condition<'a> {
        Condition {
            continuity,
            face,
            strength: 1.0,
        }
    }
}

/// One curve of a network: the curve, and its continuity with a face.
pub struct NetworkCurve<'a> {
    /// The curve.
    pub curve: Box<dyn NetCurve + 'a>,
    /// Its continuity with the face beside it, that face and the tangent strength.
    pub condition: Option<Condition<'a>>,
}

/// The two directions of a network, as the caller gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// The curves given first (`u`).
    U,
    /// The curves given second (`v`).
    V,
}

/// A curve of a network as the caller gave it: its family and its index in that list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurveId {
    /// Which list.
    pub family: Family,
    /// Its index there.
    pub index: usize,
}

/// The tolerances of a network (mm): how close curves must come to cross, and how far the fitted
/// curves may stray from the given ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tolerances {
    /// How close two curves must come to cross.
    pub cross: f64,
    /// How far a fitted curve may stray from the given one.
    pub fit: f64,
}

/// What a fit that could not be made close enough was fitting ([`NetworkSurfaceRefusal::NotFitted`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fitted {
    /// The curve itself.
    Curve(CurveId),
    /// The surface's cross-boundary tangent along the curve.
    CrossTangent(CurveId),
}

/// Why a network has no surface here, naming its curves as the caller gave them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NetworkSurfaceRefusal {
    /// The curve has more than [`MAX_JOINTS`] joints (one more piece than joints).
    TooManyPieces {
        /// The curve.
        curve: CurveId,
    },
    /// The curve cannot be evaluated somewhere along it.
    NotEvaluated {
        /// The curve.
        curve: CurveId,
    },
    /// A point (a side collapsed to a point) that moves.
    PointMoves {
        /// The point.
        curve: CurveId,
    },
    /// A point with a continuity condition.
    PointConditioned {
        /// The point.
        curve: CurveId,
    },
    /// A condition whose tangent strength is not a number from [`MIN_STRENGTH`] to
    /// [`MAX_STRENGTH`].
    StrengthOutOfRange {
        /// The conditioned curve.
        curve: CurveId,
        /// The strength it was given.
        strength: f64,
    },
    /// A curve of no length.
    NoLength {
        /// The curve.
        curve: CurveId,
    },
    /// Two curves that pass `gap` apart near `at`, more than the crossing tolerance `tol`.
    Miss {
        /// The u-curve.
        a: CurveId,
        /// The v-curve.
        b: CurveId,
        /// How far apart they pass (mm).
        gap: f64,
        /// Where they come closest.
        at: [f64; 3],
        /// The crossing tolerance (mm).
        tol: f64,
    },
    /// Two curves that cross more than once.
    CrossTwice {
        /// The u-curve.
        a: CurveId,
        /// The v-curve.
        b: CurveId,
    },
    /// A fit that cannot be made within its tolerance.
    NotFitted {
        /// What was being fitted.
        what: Fitted,
        /// How far off the best fit is (mm).
        off: f64,
        /// The curve's sharpest joint where it turns, and by how much (radians).
        joint: Option<([f64; 3], f64)>,
    },
    /// A curve crossed out of order.
    CrossedOutOfOrder {
        /// The curve.
        curve: CurveId,
    },
    /// More than [`MAX_NETWORK_CURVES`] curves in one direction.
    TooManyCurves,
    /// Closed curves in both directions (a network round a torus): the surface would be closed
    /// both ways, which is not built yet.
    ClosedBothWays {
        /// A closed curve of the u-direction.
        u: CurveId,
        /// A closed curve of the v-direction.
        v: CurveId,
    },
    /// A closed curve and an open one in the same direction: the curves of a direction are all
    /// closed (rings round a tube) or all open.
    ClosedAndOpen {
        /// The closed curve.
        closed: CurveId,
        /// The open curve.
        open: CurveId,
    },
    /// A continuity condition on a closed curve, which is not built yet.
    ClosedConditioned {
        /// The curve.
        curve: CurveId,
    },
    /// Continuity conditions on curves of both directions, with fewer than two curves in one of
    /// them.
    ConditionsBothWays,
    /// G2 on curves of both directions (their corners are not built yet).
    CurvatureBothWays,
    /// Two conditioned curves, one of each direction, that meet where their faces have no
    /// common tangent plane: no surface is tangent to both faces there.
    ///
    /// Faces closer than the 1° of [`NetworkSurfaceRefusal::LeavesFace`] share one here. Each
    /// curve at such a corner is then a crossing curve that leans out of the other's face by
    /// at most the angle between the faces, and is fitted as any such curve is, with that
    /// face's tangent as its end derivative: an angle that fit cannot take is refused as
    /// [`NetworkSurfaceRefusal::LeansOffFace`]. A corner that builds is off each face by at
    /// most the angle between them, at the corner, and tangent to it beyond the end span of
    /// the curve's fit.
    CreasedCorner {
        /// The u-curve.
        u: CurveId,
        /// The v-curve.
        v: CurveId,
        /// The angle between the two faces' normals there (degrees).
        degrees: f64,
    },
    /// The surface where two conditioned curves, one of each direction, meet cannot be fitted
    /// within its tolerance in the most spans allowed.
    CornerNotFitted {
        /// The u-curve.
        u: CurveId,
        /// The v-curve.
        v: CurveId,
        /// How far off the best fit is (mm, or mm per unit of the network parameter for a
        /// tangent).
        off: f64,
    },
    /// Fewer than two curves in one direction and no crossing curves.
    TooFewCurves,
    /// One curve in one direction, crossed, with no condition.
    OneCurve,
    /// A point that stands for more than one side, or with no curve running from it.
    PointMisplaced,
    /// A curve crossing the others out of order, or two of them at one point.
    OutOfOrder {
        /// The curve.
        curve: CurveId,
    },
    /// Two curves of a loft that meet at an end the other curves do not reach.
    MeetAtEnd {
        /// The first.
        a: CurveId,
        /// The second.
        b: CurveId,
    },
    /// A point inside the network.
    PointInside {
        /// The point.
        curve: CurveId,
    },
    /// A condition on a curve inside the network.
    ConditionInside {
        /// The curve.
        curve: CurveId,
    },
    /// A crossing curve that crosses the lone conditioned curve partway along.
    MustStartOn {
        /// The crossing curve.
        v: CurveId,
        /// The conditioned curve.
        u: CurveId,
    },
    /// A crossing curve with no direction where it meets the conditioned curve.
    NoDirection {
        /// The crossing curve.
        v: CurveId,
        /// The conditioned curve.
        u: CurveId,
    },
    /// A crossing curve that meets the conditioned curve at an angle to its face.
    LeavesFace {
        /// The crossing curve.
        v: CurveId,
        /// The conditioned curve.
        u: CurveId,
        /// The conditioned curve's continuity.
        continuity: Continuity,
        /// The angle to the face (degrees).
        degrees: f64,
    },
    /// A curve that crosses a conditioned curve with its tangent leaning out of that curve's
    /// face by less than [`NetworkSurfaceRefusal::LeavesFace`] refuses, but by more than its
    /// fit can take: the curve is fitted with the face's tangent as its end derivative, so the
    /// lean is a slope error at its end ([`LEAN_PEAK`]).
    LeansOffFace {
        /// The curve that leans.
        curve: CurveId,
        /// The conditioned curve whose face it leans out of.
        boundary: CurveId,
        /// The angle between its tangent and the face's tangent plane (degrees).
        degrees: f64,
        /// The conditioned curve's tangent strength ([`Condition::strength`]). The slope error
        /// is the lean times the crossing curve's speed there, which the strength scales: above
        /// 1 a lean that builds at strength 1 can be refused.
        strength: f64,
    },
    /// A crossing curve that turns back over the face of the conditioned curve.
    TurnsBack {
        /// The crossing curve.
        v: CurveId,
        /// The conditioned curve.
        u: CurveId,
    },
    /// A crossing curve whose normal curvature at the G2 curve is not the face's.
    CurvatureOff {
        /// The crossing curve.
        v: CurveId,
        /// The conditioned curve.
        u: CurveId,
        /// The crossing curve's normal curvature (per mm).
        got: f64,
        /// The face's (per mm).
        want: f64,
    },
    /// The surface's tangent across the conditioned curve would turn back over its face.
    TangentTurnsBack {
        /// The conditioned curve.
        curve: CurveId,
    },
    /// A tangent strength above 1 that would fold the surface: its normal would vanish (to the
    /// field's tolerance) where strength 1's does not, so it turns back over itself there
    /// ([`check_folds`]). A crossing curve that stops between two conditioned curves at
    /// [`MAX_STRENGTH`] ([`Monotone::with_end_factors`]) is one such place.
    StrengthFolds {
        /// The conditioned curve whose strength makes the fold: the checked one nearest it.
        curve: CurveId,
        /// The strength it was given.
        strength: f64,
        /// An estimate of the largest strength that fits there, the other strengths above 1
        /// brought toward 1 in the same proportion: the largest shown regular where the
        /// fold was found, on the surface taken as strength 1's plus the same part of the
        /// change to the requested one. For a loft of G1 curves that is the surface at that
        /// strength. Elsewhere (crossing curves, G2) a strength below it can still fold; it is
        /// checked again when it is given.
        largest: f64,
    },
    /// A tangent strength above 1 that the fold check could not decide ([`check_folds`]): the
    /// surface is not shown regular there and not shown to fold, while strength 1 is shown
    /// regular; or the check's work ran out, or strength 1's surface could not be made to
    /// compare with.
    StrengthNotProved {
        /// The conditioned curve.
        curve: CurveId,
        /// The strength it was given.
        strength: f64,
        /// The largest strength shown to fit where the check could decide (an estimate, as
        /// [`NetworkSurfaceRefusal::StrengthFolds`]'s); 1 where it could not.
        largest: f64,
    },
    /// The face along the conditioned curve cannot be evaluated at `at`.
    FaceNotEvaluated {
        /// The conditioned curve.
        curve: CurveId,
        /// Where.
        at: [f64; 3],
    },
    /// The face along the conditioned curve has no normal.
    FaceNoNormal {
        /// The conditioned curve.
        curve: CurveId,
    },
    /// The conditioned curve runs along its face's normal.
    AlongNormal {
        /// The conditioned curve.
        curve: CurveId,
    },
    /// The face along the conditioned curve has no outward direction.
    NoOutward {
        /// The conditioned curve.
        curve: CurveId,
    },
    /// A curve crosses the others at the end of some and partway along others.
    CrossEndAndPartway,
    /// The one curve across crosses the others at opposite ends: at the start of one and the end
    /// of another, so they can't be lined up through it.
    CrossOppositeEnds {
        /// The curve across.
        curve: CurveId,
    },
    /// The curves cross out of order.
    CrossOutOfOrder,
    /// Two curves cross the others at the same place.
    SamePlace,
    /// Two curves of a loft that lie on each other.
    OnEachOther {
        /// The first.
        a: CurveId,
        /// The second.
        b: CurveId,
    },
    /// The construction's spline space (`geom::spline_space`) failed on the network: a fit or an
    /// operator whose system is singular, whose knots or parameters it refuses, or that gives
    /// no finite answer. `failure` is the spline space's reason; `what` is the fit it was making
    /// where that fit is one curve's (a curve's reparametrisation, or the fit of a curve or of a
    /// cross-boundary tangent on the shared mesh), and `None` where it is shared by the curves
    /// of a direction.
    FitFailed {
        /// What the fit was fitting, where it is one curve's.
        what: Option<Fitted>,
        /// The spline space's reason.
        failure: NurbsFailure,
    },
}

/// The step error `e` of a fit of `what` (`None`: a fit the curves of a direction share): a
/// failure of the spline space becomes [`NetworkSurfaceRefusal::FitFailed`] with its reason,
/// so it is not passed on as a bare status; any other step error is passed on unchanged.
fn fit_failed(e: Stop, what: Option<Fitted>) -> Stop {
    match e {
        Stop::Failed(f) if f.operation() == crate::geom::spline_space::OP => {
            match f.nurbs_failure() {
                Some(&failure) => Stop::Refused(NetworkSurfaceRefusal::FitFailed { what, failure }),
                None => Stop::Failed(f),
            }
        }
        other => other,
    }
}

/// What stops a construction step: a refusal, or a failure of the kernel.
#[derive(Debug)]
enum Stop {
    Refused(NetworkSurfaceRefusal),
    Failed(SolidError),
}

impl From<SolidError> for Stop {
    fn from(e: SolidError) -> Self {
        Stop::Failed(e)
    }
}

impl From<NetworkSurfaceRefusal> for Stop {
    fn from(r: NetworkSurfaceRefusal) -> Self {
        Stop::Refused(r)
    }
}

type Step<T> = std::result::Result<T, Stop>;

fn refuse<T>(r: NetworkSurfaceRefusal) -> Step<T> {
    Err(Stop::Refused(r))
}

fn internal(reason: &'static str) -> Stop {
    Stop::Failed(bad(reason))
}

/// The curves the fitted functions share, borrowed for one use: a failure, not a panic, if
/// they are borrowed already.
fn borrowed<T>(cell: &std::cell::RefCell<T>) -> Step<std::cell::RefMut<'_, T>> {
    cell.try_borrow_mut()
        .map_err(|_| internal("the network's curves borrowed twice"))
}

/// Whether every component of `v` is finite.
fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// The shortest vector [`unit`] makes unit: the floor of the SolidCraft copy this construction
/// moved from (its `normalized`, at that crate's `EPS`), so a face frame refuses where that copy
/// refused (a normal, a tangent or an outward direction that all but vanishes).
const UNIT_FLOOR: f64 = 1e-9;

/// `v` made unit, or `None` for a vector no longer than [`UNIT_FLOOR`] or not finite.
fn unit(v: Vec3) -> Option<Vec3> {
    let len = v.length();
    (gt(len, UNIT_FLOOR) && len.is_finite()).then(|| v / len)
}

/// The distance from `p` to the segment from `a` to `b`.
fn dist_to_segment(p: Vec3, a: Vec3, b: Vec3) -> f64 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t).distance(p)
}

/// A curve measured by arc length: `point(s)` with `s` in `[0, 1]` (reversed when `flipped`).
///
/// The arc length is measured along a table of samples: evenly spaced in the curve's parameter,
/// with the curve's joints added. An inner even sample within half a cell of a joint is left out,
/// so no cell is longer than one and a half even cells and none between a joint and an even sample
/// is shorter than half of one: a cell much smaller than its neighbour would amplify the rounding
/// in its chord and in a piece's end slope read inside it, or make its piece's spline singular.
/// Between the samples the curve's parameter follows a cubic spline through them, one per piece
/// between joints ([`Piece`]), so the curve is as smooth along `s` as it is along its own
/// parameter.
struct Track<'a> {
    id: CurveId,
    curve: Box<dyn NetCurve + 'a>,
    /// Normalised arc length at each table sample, and the sample.
    s: Vec<f64>,
    pts: Vec<Vec3>,
    /// The map from `s` to the curve's parameter, piece by piece (none for a point).
    pieces: Vec<Piece>,
    /// Normalised arc length at each of the curve's joints (in its own direction).
    joints: Vec<f64>,
    length: f64,
    flipped: bool,
    /// A side collapsed to a point ([`PointCurve`]).
    point: bool,
    /// The finite-difference step of [`Track::ders`]: a quarter of the smallest cell between
    /// the evenly spaced samples the table keeps.
    step: f64,
    /// The curve's sharpest joint ([`NetCurve::sharpest_joint`]).
    joint: Option<(Vec3, f64)>,
    condition: Option<Condition<'a>>,
    /// A closed curve (its ends meet within the crossing tolerance): its parameter wraps, and it
    /// runs from `offset` (normalised arc length along the curve as given), its seam.
    closed: bool,
    offset: f64,
}

/// One piece of a curve, between two of its joints or ends: a cubic spline from normalised arc
/// length to the curve's parameter through the table samples on the piece, with its slopes at the
/// ends (interpolation with end derivatives and knots by averaging, the NURBS Book §9.2.1–9.2.2).
struct Piece {
    /// The piece's ends: arc length and parameter.
    s: [f64; 2],
    t: [f64; 2],
    space: Space,
    ctrl: Vec<f64>,
}

impl Piece {
    /// The piece through `nodes` (arc length, parameter), both increasing, with the slopes
    /// `dt/ds` at its ends (none where the curve stands still); a sample that doesn't move along
    /// the curve adds nothing and is left out. None for a piece of no length.
    fn new(nodes: &[(f64, f64)], slopes: [Option<f64>; 2]) -> Result<Option<Piece>> {
        let mut kept: Vec<(f64, f64)> = Vec::new();
        for &n in nodes {
            if kept.last().is_none_or(|l| n.0 > l.0) {
                kept.push(n);
            }
        }
        let (Some(&first), Some(&last)) = (kept.first(), kept.last()) else {
            return Ok(None);
        };
        if kept.len() < 2 {
            return Ok(None);
        }
        let mut conds: Vec<Cond> = kept.iter().map(|n| Cond { t: n.0, der: 0 }).collect();
        let mut data: Vec<f64> = kept.iter().map(|n| n.1).collect();
        for (at, slope) in [first.0, last.0].into_iter().zip(slopes) {
            if let Some(m) = slope {
                conds.push(Cond { t: at, der: 1 });
                data.push(m);
            }
        }
        let interp = Interpolant::lowest(conds, first.0, last.0)?;
        let ctrl = interp.fit(&data)?;
        Ok(Some(Piece {
            s: [first.0, last.0],
            t: [first.1, last.1],
            space: interp.space().clone(),
            ctrl,
        }))
    }

    /// The curve's parameter at arc length `s` (on the piece).
    fn param(&self, s: f64) -> Result<f64> {
        let t = self
            .space
            .eval(&self.ctrl, clamp_to(s, self.s[0], self.s[1]), 0)?;
        Ok(clamp_to(t, self.t[0], self.t[1]))
    }
}

impl<'a> Track<'a> {
    fn new(id: CurveId, c: NetworkCurve<'a>) -> Step<Track<'a>> {
        let NetworkCurve {
            mut curve,
            condition,
        } = c;
        if let Some(c) = &condition {
            if !(MIN_STRENGTH..=MAX_STRENGTH).contains(&c.strength) {
                return refuse(NetworkSurfaceRefusal::StrengthOutOfRange {
                    curve: id,
                    strength: c.strength,
                });
            }
        }
        let mut joints = curve.joints();
        if joints.len() > MAX_JOINTS {
            return refuse(NetworkSurfaceRefusal::TooManyPieces { curve: id });
        }
        joints.retain(|j| j.is_finite() && *j > 0.0 && *j < 1.0);
        joints.sort_by(f64::total_cmp);
        joints.dedup();
        // The evenly spaced samples and the joints. An inner sample within half a cell of a joint
        // is left out, so no cell between a joint and an even sample is shorter than half an even
        // cell, and none is longer than one and a half. An end sample is left out only for a
        // joint within 1e-9 of it.
        let half = 0.5 / TABLE as f64;
        let mut t: Vec<(f64, bool)> = (0..=TABLE)
            .filter(|&k| {
                let tk = k as f64 / TABLE as f64;
                let near = if k == 0 || k == TABLE { 1e-9 } else { half };
                !joints.iter().any(|j| (j - tk).abs() <= near)
            })
            .map(|k| (k as f64 / TABLE as f64, false))
            .chain(joints.iter().map(|j| (*j, true)))
            .collect();
        t.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (t, is_joint): (Vec<f64>, Vec<bool>) = t.into_iter().unzip();
        let point = curve.is_point();
        let mut at = |tk: f64| -> Step<Vec3> {
            curve.point(tk).filter(|p| finite(*p)).ok_or(Stop::Refused(
                NetworkSurfaceRefusal::NotEvaluated { curve: id },
            ))
        };
        let mut pts = Vec::new();
        for &tk in &t {
            pts.push(at(tk)?);
        }
        let mut s = vec![0.0];
        let mut acc = 0.0;
        for w in pts.windows(2) {
            if let [a, b] = w {
                acc += a.distance(*b);
            }
            s.push(acc);
        }
        if point {
            // Its parameter runs evenly: every value is the same point.
            if acc > 1e-9 || !acc.is_finite() {
                return refuse(NetworkSurfaceRefusal::PointMoves { curve: id });
            }
            if condition
                .as_ref()
                .is_some_and(|c| c.continuity != Continuity::G0)
            {
                return refuse(NetworkSurfaceRefusal::PointConditioned { curve: id });
            }
            let step = step(&t);
            return Ok(Track {
                id,
                curve,
                s: t,
                pts,
                pieces: Vec::new(),
                joints: Vec::new(),
                length: 0.0,
                flipped: false,
                point,
                step,
                joint: None,
                condition: None,
                closed: false,
                offset: 0.0,
            });
        }
        if !(acc > 1e-9 && acc.is_finite()) {
            return refuse(NetworkSurfaceRefusal::NoLength { curve: id });
        }
        for x in &mut s {
            *x /= acc;
        }
        // The pieces between joints, each through its samples (a joint ends one and starts the
        // next), with dt/ds at its ends: the normalised length over the curve's speed there, from
        // a one-sided difference of second order inside the piece, a 64th of its end cell long.
        let mut slope = |t0: f64, h: f64| -> Step<Option<f64>> {
            let (a, b, c) = (at(t0)?, at(t0 + h)?, at(t0 + 2.0 * h)?);
            let speed = ((b - a) * 4.0 - (c - a)).length() / (2.0 * h.abs());
            Ok((speed.is_finite() && speed > 1e-9 * acc).then(|| acc / speed))
        };
        let tt = |i: usize| t.get(i).copied().ok_or_else(|| internal("a table index"));
        let ss = |i: usize| s.get(i).copied().ok_or_else(|| internal("a table index"));
        let mut pieces = Vec::new();
        let mut from = 0;
        for k in 1..t.len() {
            if is_joint.get(k).copied().unwrap_or(false) || k + 1 == t.len() {
                let nodes: Vec<(f64, f64)> = (from..=k)
                    .map(|i| Ok((ss(i)?, tt(i)?)))
                    .collect::<Step<_>>()?;
                let (t0, t1, tk, tk1) = (tt(from)?, tt(from + 1)?, tt(k)?, tt(k - 1)?);
                let slopes = [slope(t0, (t1 - t0) / 64.0)?, slope(tk, -(tk - tk1) / 64.0)?];
                let piece = Piece::new(&nodes, slopes)
                    .map_err(|e| fit_failed(e.into(), Some(Fitted::Curve(id))))?;
                if let Some(piece) = piece {
                    pieces.push(piece);
                }
                from = k;
            }
        }
        let joints = s
            .iter()
            .zip(&is_joint)
            .filter(|(_, j)| **j)
            .map(|(x, _)| *x)
            .collect();
        let even: Vec<f64> = s
            .iter()
            .zip(&is_joint)
            .filter(|(_, j)| !**j)
            .map(|(x, _)| *x)
            .collect();
        let condition = condition.filter(|c| c.continuity != Continuity::G0);
        let step = step(&even);
        let joint = curve.sharpest_joint();
        Ok(Track {
            id,
            curve,
            s,
            pts,
            pieces,
            joints,
            length: acc,
            flipped: false,
            point,
            step,
            joint,
            condition,
            closed: false,
            offset: 0.0,
        })
    }

    /// The normalised arc length `s` in the curve's current direction and from its seam, of the
    /// one `raw` along the curve as given: the inverse of the map [`Track::point`] reads by.
    fn s_of_raw(&self, raw: f64) -> f64 {
        let r = if self.closed {
            (raw - self.offset).rem_euclid(1.0)
        } else {
            raw
        };
        if self.flipped {
            1.0 - r
        } else {
            r
        }
    }

    fn continuity(&self) -> Continuity {
        self.condition
            .as_ref()
            .map_or(Continuity::G0, |c| c.continuity)
    }

    /// The tangent strength of its condition (1 without one).
    fn strength(&self) -> f64 {
        self.condition.as_ref().map_or(1.0, |c| c.strength)
    }

    /// The point at normalised arc length `s` (clamped to `[0, 1]`; on a closed curve, from its
    /// seam, wrapping round).
    fn point(&mut self, s: f64) -> Step<Vec3> {
        let s = if self.flipped { 1.0 - s } else { s };
        let s = if self.closed {
            (s + self.offset).rem_euclid(1.0)
        } else {
            s.clamp(0.0, 1.0)
        };
        let k = self
            .pieces
            .partition_point(|p| p.s[1] < s)
            .min(self.pieces.len().saturating_sub(1));
        let t = match self.pieces.get(k) {
            Some(piece) => piece.param(s)?,
            // A point: every parameter is the point.
            None => s,
        };
        let id = self.id;
        self.curve
            .point(t)
            .filter(|p| finite(*p))
            .ok_or(Stop::Refused(NetworkSurfaceRefusal::NotEvaluated {
                curve: id,
            }))
    }

    /// Normalised arc length at the curve's joints, in its current direction.
    fn joint_params(&self) -> Vec<f64> {
        let mut out: Vec<f64> = self.joints.iter().map(|s| self.s_of_raw(*s)).collect();
        // A closed curve runs on from its end into its start, where it may turn (pieces that
        // join there, a drawn loop's corner), and its seam need not be there: its start is a
        // joint too, unless it is the seam (within the gap breaks are told apart by), where the
        // domain's ends already break it.
        if self.closed {
            let start = self.s_of_raw(0.0);
            if start > BREAK_GAP && start < 1.0 - BREAK_GAP {
                out.push(start);
            }
        }
        out
    }

    /// Normalised arc length at table sample `i` of [`Track::polyline`].
    fn sample_s(&self, i: usize) -> f64 {
        let n = self.s.len();
        if self.flipped {
            1.0 - self.s.get(n.saturating_sub(1 + i)).copied().unwrap_or(0.0)
        } else {
            self.s.get(i).copied().unwrap_or(1.0)
        }
    }

    /// The table's points in the curve's current direction.
    fn polyline(&self) -> Vec<Vec3> {
        if self.flipped {
            self.pts.iter().rev().copied().collect()
        } else {
            self.pts.clone()
        }
    }

    /// The first two derivatives by `s` at `s`, by finite differences within one table cell,
    /// read only from `[lo, hi]`, the part of the curve its placement keeps: one-sided near
    /// either end of it. A curve that runs on past its first or last crossing may turn there
    /// (a corner of a sketch), and a central difference would average the piece outside with
    /// the piece the surface uses (#24163). The step is at most a fifth of `[lo, hi]`, so each
    /// one-sided stencil (three steps from its end of the span, taken within two of it) stays
    /// inside: from `s < lo + 2h` the forward one reaches `s + 3h < lo + 5h <= hi`, and the
    /// backward one likewise.
    fn ders(&mut self, s: f64, [lo, hi]: [f64; 2]) -> Step<(Vec3, Vec3)> {
        let span = hi - lo;
        let h = if span > 0.0 {
            self.step.min(span / 5.0)
        } else {
            self.step
        };
        if s - 2.0 * h < lo {
            let (f0, f1, f2, f3) = (
                self.point(s)?,
                self.point(s + h)?,
                self.point(s + 2.0 * h)?,
                self.point(s + 3.0 * h)?,
            );
            Ok((
                (f0 * -3.0 + f1 * 4.0 - f2) / (2.0 * h),
                (f0 * 2.0 - f1 * 5.0 + f2 * 4.0 - f3) / (h * h),
            ))
        } else if s + 2.0 * h > hi {
            let (f0, f1, f2, f3) = (
                self.point(s)?,
                self.point(s - h)?,
                self.point(s - 2.0 * h)?,
                self.point(s - 3.0 * h)?,
            );
            Ok((
                (f0 * 3.0 - f1 * 4.0 + f2) / (2.0 * h),
                (f0 * 2.0 - f1 * 5.0 + f2 * 4.0 - f3) / (h * h),
            ))
        } else {
            let (a, b, c) = (self.point(s - h)?, self.point(s)?, self.point(s + h)?);
            Ok(((c - a) / (2.0 * h), (a - b * 2.0 + c) / (h * h)))
        }
    }
}

/// The finite-difference step along a table of parameters: a quarter of its smallest cell, at
/// most 1e-3.
fn step(s: &[f64]) -> f64 {
    let cell = s
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some(b - a),
            _ => None,
        })
        .filter(|d| *d > 0.0)
        .fold(f64::INFINITY, f64::min);
    (cell / 4.0).min(1e-3)
}

/// Where two curves cross: the arc-length positions on each and the mid-point between them.
#[derive(Clone, Copy, Debug)]
struct Crossing {
    s: f64,
    r: f64,
    at: Vec3,
}

/// The one place where `a` and `b` come within `tol` of each other. Refused when they don't, or
/// do at two places.
fn closest(a: &mut Track, b: &mut Track, tol: f64) -> Step<Crossing> {
    let (pa, pb) = (a.polyline(), b.polyline());
    let longest = |p: &[Vec3]| {
        p.windows(2)
            .filter_map(|w| match w {
                [x, y] => Some(x.distance(*y)),
                _ => None,
            })
            .fold(0.0, f64::max)
    };
    let near = tol + longest(&pa) + longest(&pb);
    // Distance from each sample of `a` to the polyline of `b`, and the nearest segment.
    let mut d: Vec<(f64, usize)> = Vec::new();
    for p in &pa {
        let mut best = (f64::INFINITY, 0usize);
        for (k, w) in pb.windows(2).enumerate() {
            if let [x, y] = w {
                let to = dist_to_segment(*p, *x, *y);
                if to < best.0 {
                    best = (to, k);
                }
            }
        }
        d.push(best);
    }
    let dk = |k: usize| d.get(k).map_or(f64::INFINITY, |x| x.0);
    // Runs of samples near `b`: one candidate crossing each, refined from its nearest sample.
    let n = d.len();
    let mut starts = Vec::new();
    let mut k = 0;
    while k < n {
        if dk(k) > near {
            k += 1;
            continue;
        }
        let mut m = k;
        while k < n && dk(k) <= near {
            if dk(k) < dk(m) {
                m = k;
            }
            k += 1;
        }
        starts.push(m);
    }
    if starts.is_empty() {
        starts.push((0..n).min_by(|x, y| dk(*x).total_cmp(&dk(*y))).unwrap_or(0));
    }
    let mut found: Vec<Crossing> = Vec::new();
    let mut miss: Option<(f64, Vec3)> = None;
    for m in starts {
        // From the sample of `a` and the middle of the nearest segment of `b`.
        let seg = d.get(m).map_or(0, |x| x.1);
        let (sa, rb) = (a.sample_s(m), (b.sample_s(seg) + b.sample_s(seg + 1)) / 2.0);
        let c = refine(a, b, sa, rb)?;
        let c = round_the_end(a, b, c)?;
        let gap = a.point(c.s)?.distance(b.point(c.r)?);
        if gap <= tol {
            // on a closed curve its two ends are one point: a crossing found from either is one
            let apart = |x: f64, y: f64, closed: bool| {
                let d = (x - y).abs();
                if closed {
                    d.min(1.0 - d)
                } else {
                    d
                }
            };
            if !found
                .iter()
                .any(|f| apart(f.s, c.s, a.closed) < 1e-6 && apart(f.r, c.r, b.closed) < 1e-6)
            {
                found.push(c);
            }
        } else if miss.is_none_or(|(g, _)| gap < g) {
            miss = Some((gap, c.at));
        }
    }
    match found.as_slice() {
        [c] => Ok(*c),
        [] => {
            let (gap, at) = miss.unwrap_or((f64::INFINITY, Vec3::ZERO));
            refuse(NetworkSurfaceRefusal::Miss {
                a: a.id,
                b: b.id,
                gap,
                at: at.to_array(),
                tol,
            })
        }
        _ => refuse(NetworkSurfaceRefusal::CrossTwice { a: a.id, b: b.id }),
    }
}

/// The crossing `c`, found with a closed curve's parameter held at an end ([`refine`]), looked
/// for from that curve's other end too: the two ends are one point, and the curves may cross
/// just round it. A ring whose start is a hair from the line crossing it has samples near the
/// line at both its ends, and the search from the end the crossing is not beside stops at that
/// end, within the tolerance of the line: the same crossing was read as two, and the network
/// refused ([`NetworkSurfaceRefusal::CrossTwice`]; tangency-labs/solidcraft#35147 review). The
/// nearer of the two is the crossing; one found at the same place stays as it is.
fn round_the_end(a: &mut Track, b: &mut Track, mut c: Crossing) -> Step<Crossing> {
    let held = |x: f64| x <= 0.0 || x >= 1.0;
    let gap = |a: &mut Track, b: &mut Track, c: &Crossing| -> Step<f64> {
        Ok(a.point(c.s)?.distance(b.point(c.r)?))
    };
    let apart = |x: f64, y: f64| {
        let d = (x - y).abs();
        d.min(1.0 - d)
    };
    if a.closed && held(c.s) {
        let round = refine(a, b, 1.0 - c.s, c.r)?;
        if apart(round.s, c.s) > BREAK_GAP && gap(a, b, &round)? < gap(a, b, &c)? {
            c = round;
        }
    }
    if b.closed && held(c.r) {
        let round = refine(a, b, c.s, 1.0 - c.r)?;
        if apart(round.r, c.r) > BREAK_GAP && gap(a, b, &round)? < gap(a, b, &c)? {
            c = round;
        }
    }
    Ok(c)
}

/// The closest points of `a` and `b` near `(s, r)`: Gauss–Newton on `|a(s) − b(r)|²`, the
/// parameters kept in `[0, 1]`.
fn refine(a: &mut Track, b: &mut Track, mut s: f64, mut r: f64) -> Step<Crossing> {
    let h = 1e-7;
    let slope = |t: &mut Track, x: f64| -> Step<Vec3> {
        let (x0, x1) = ((x - h).max(0.0), (x + h).min(1.0));
        Ok((t.point(x1)? - t.point(x0)?) / (x1 - x0))
    };
    for _ in 0..40 {
        let (pa, pb) = (a.point(s)?, b.point(r)?);
        let (da, db) = (slope(a, s)?, slope(b, r)?);
        let e = pa - pb;
        // Normal equations of the 3×2 system [da, −db]·(Δs, Δr) = −e.
        let (m11, m12, m22) = (da.dot(da), -da.dot(db), db.dot(db));
        let (g1, g2) = (-da.dot(e), db.dot(e));
        let det = m11 * m22 - m12 * m12;
        let (ds, dr) = if det.abs() > 1e-14 * (m11 * m22).max(1e-300) {
            ((g1 * m22 - m12 * g2) / det, (m11 * g2 - m12 * g1) / det)
        } else {
            // Parallel there: a plain step along the gradient.
            (g1 / m11.max(1e-300), g2 / m22.max(1e-300))
        };
        let (ns, nr) = ((s + ds).clamp(0.0, 1.0), (r + dr).clamp(0.0, 1.0));
        let done = (ns - s).abs() < 1e-13 && (nr - r).abs() < 1e-13;
        (s, r) = (ns, nr);
        if done {
            break;
        }
    }
    let (pa, pb) = (a.point(s)?, b.point(r)?);
    Ok(Crossing {
        s,
        r,
        at: (pa + pb) * 0.5,
    })
}

/// What an interpolation condition across the network is matched with: curve `i`'s value, the
/// `order`-th cross derivative at the first (`end` 0) or last (`end` 1) curve, or zero (the
/// slope that holds a single curve's value constant).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Datum {
    Curve(usize),
    Der { end: usize, order: usize },
    Zero,
}

/// An interpolation operator across a direction: values at `params`, cross derivatives of the
/// orders in `ders` at the first and last, on `[0, 1]`.
struct Across {
    interp: Interpolant,
    data: Vec<Datum>,
}

impl Across {
    fn new(params: &[f64], ders: [usize; 2]) -> Step<Across> {
        let mut conds = Vec::new();
        let mut data = Vec::new();
        for (i, &t) in params.iter().enumerate() {
            conds.push(Cond { t, der: 0 });
            data.push(Datum::Curve(i));
        }
        for (end, &count) in ders.iter().enumerate() {
            let t = if end == 0 {
                params.first()
            } else {
                params.last()
            };
            let Some(&t) = t else {
                return Err(internal("an operator across no curves"));
            };
            for order in 1..=count {
                conds.push(Cond { t, der: order });
                data.push(Datum::Der { end, order });
            }
        }
        let interp = Interpolant::lowest(conds, 0.0, 1.0)?;
        // A lone value gets a zero slope to hold it constant.
        data.resize(interp.conds().len(), Datum::Zero);
        Ok(Across { interp, data })
    }

    /// Periodic interpolation across a direction whose curves are closed the other way round
    /// (rings): values at `params` (the first at 0), a cubic spline with simple knots at them
    /// and at 1 that closes on itself at 1 with its slope and curvature
    /// ([`Interpolant::periodic`]).
    fn periodic(params: &[f64]) -> Step<Across> {
        let mut breaks = params.to_vec();
        breaks.push(1.0);
        let interp = Interpolant::periodic(Space::with_breaks(3, &breaks)?, params.to_vec())?;
        Ok(Across {
            interp,
            data: (0..params.len()).map(Datum::Curve).collect(),
        })
    }

    /// Interpolation of values given by `datum` (one per condition).
    fn fit<T: Linear>(&self, mut datum: impl FnMut(Datum) -> Step<T>) -> Step<Vec<T>> {
        let values: Vec<T> = self
            .data
            .iter()
            .map(|d| {
                if *d == Datum::Zero {
                    Ok(T::zero())
                } else {
                    datum(*d)
                }
            })
            .collect::<Step<_>>()?;
        Ok(self.interp.fit(&values)?)
    }

    fn space(&self) -> &Space {
        self.interp.space()
    }

    /// The interpolant's interior knots (the fitting space must contain them).
    fn knots(&self) -> Vec<f64> {
        let [a, b] = self.space().domain();
        self.space()
            .knots()
            .iter()
            .copied()
            .filter(|k| *k > a && *k < b)
            .collect()
    }
}

/// A function along one direction that is fitted: its values (and, at the ends, derivatives) and
/// how close the fit must come.
struct Target<'f> {
    what: Fitted,
    value: Box<dyn FnMut(f64) -> Step<Vec3> + 'f>,
    /// Derivatives (orders 1, 2, …) at the first and last parameter.
    ders: [Vec<Vec3>; 2],
    tol: f64,
    /// The sharpest joint of the curve it follows, named when it cannot be fitted.
    joint: Option<(Vec3, f64)>,
    /// The network parameters of the joints of the curve it follows (for a cross-boundary
    /// field, the conditioned curve's): breaks of the fit, where its derivatives may jump.
    joints: Vec<f64>,
    /// At each end, where the curve crosses a conditioned curve: how its own tangent leans out
    /// of that curve's face.
    lean: [Option<Lean>; 2],
}

/// How a curve's tangent leans out of a conditioned face where it crosses it: the conditioned
/// curve, the tangent's part along the face's normal (`|d1| sin θ`, per unit of the network
/// parameter: the slope error of the curve's fit there, which takes the face's tangent as end
/// derivative), the angle `θ` (degrees) and the conditioned curve's tangent strength.
#[derive(Clone, Copy, Debug)]
struct Lean {
    boundary: CurveId,
    slope: f64,
    degrees: f64,
    strength: f64,
}

/// The worst fit so far: how far past its tolerance, what, how far off, the joint to name, and
/// the lean that accounts for it ([`fit_direction`]).
type Worst = (f64, Fitted, f64, Option<(Vec3, f64)>, Option<Lean>);

/// The interpolation of one pattern of end conditions in a direction's space: values at the
/// breaks, the derivatives a target gives at each end, and in place of each derivative it does
/// not give, a value inside the end span (its midpoint for one).
struct EndFit {
    /// How many derivatives the targets it serves give at each end.
    given: [usize; 2],
    interp: Interpolant,
    /// What each condition takes: `(end, order)`, order 0 a value at the condition's parameter.
    kinds: Vec<(usize, usize)>,
}

impl EndFit {
    fn new(
        space: &Space,
        breaks: &[f64],
        ders: [usize; 2],
        given: [usize; 2],
        periodic: bool,
    ) -> Step<EndFit> {
        let spans = breaks.len().saturating_sub(1);
        if periodic {
            // values at the breaks but the last, which is the first round again; the seam
            // closes with the space's continuity ([`Interpolant::periodic`])
            let nodes: Vec<f64> = breaks.iter().take(spans).copied().collect();
            return Ok(EndFit {
                given,
                kinds: nodes.iter().map(|_| (0, 0)).collect(),
                interp: Interpolant::periodic(space.clone(), nodes)?,
            });
        }
        let br = |k: usize| breaks.get(k).copied().unwrap_or(0.0);
        let mid = |k: usize| (br(k) + br(k + 1)) / 2.0;
        let mut conds: Vec<Cond> = breaks.iter().map(|&t| Cond { t, der: 0 }).collect();
        let mut kinds: Vec<(usize, usize)> = breaks.iter().map(|_| (0, 0)).collect();
        for (end, (&count, &have)) in ders.iter().zip(&given).enumerate() {
            let t = if end == 0 { 0.0 } else { 1.0 };
            for order in 1..=have {
                conds.push(Cond { t, der: order });
                kinds.push((end, order));
            }
            // The end's other room: one basis function per derivative not given (at least one,
            // the room an end without conditions has), each matched with a value in the end span.
            let room = count.max(1).saturating_sub(have);
            let k = if end == 0 { 0 } else { spans.saturating_sub(1) };
            for j in 1..=room {
                let t = if room == 1 {
                    mid(k)
                } else {
                    br(k) + (br(k + 1) - br(k)) * j as f64 / (room + 1) as f64
                };
                conds.push(Cond { t, der: 0 });
                kinds.push((0, 0));
            }
        }
        Ok(EndFit {
            given,
            interp: Interpolant::new(space.clone(), conds)?,
            kinds,
        })
    }
}

/// One span of a direction's mesh ([`fit_direction`]): part `index` of base interval `interval`
/// cut into `m₀ 2^level` equal parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    interval: usize,
    level: u32,
    index: u64,
}

/// How many grading passes [`Mesh::grade`] makes at most. A pass splits every span more than
/// twice as wide as a refined neighbour, so a refinement's grading moves one span outward per
/// pass and needs at most as many passes as the mesh has levels. The levels stay below 40: a
/// span past the last equal level is split only while its half is at least `2 BREAK_GAP` wide
/// ([`fit_direction`]), and `2^-40` of an interval no wider than 1 is below that; a narrow base
/// interval's refined spans grade a wide neighbour down by one level per pass too, at most
/// `log₂(1 / BREAK_GAP)` (40) levels.
const GRADE_PASSES: usize = 64;

/// A direction's mesh: its base intervals, each cut into equal parts at the levels of its spans.
struct Mesh<'b> {
    base: &'b [f64],
    m0: u64,
    spans: Vec<Span>,
}

impl Mesh<'_> {
    /// How many parts of its interval a span at `level` is: `m₀ 2^level` (below `2^53`, so it
    /// and every index are exact as floats).
    fn parts(&self, level: u32) -> Step<u64> {
        1u64.checked_shl(level)
            .and_then(|p| p.checked_mul(self.m0))
            .filter(|p| *p < 1u64 << 53)
            .ok_or_else(|| internal("a span past the mesh's levels"))
    }

    /// The ends of base interval `i`.
    fn interval(&self, i: usize) -> Step<(f64, f64)> {
        match (self.base.get(i), self.base.get(i + 1)) {
            (Some(&a), Some(&b)) => Ok((a, b)),
            _ => Err(internal("a base interval index")),
        }
    }

    /// Break `i` of `interval` cut at `level`: `a + (b − a) i / (m₀ 2^level)`, and the
    /// interval's ends exactly. The equal cuts of the construction before refinement use the
    /// same expression, so a mesh that is not refined has its breaks bit for bit; and a break
    /// is the same float at every level that has it (`2i / 2n` rounds as `i / n`: both are
    /// the same quotient of exact values).
    fn at(&self, interval: usize, level: u32, i: u64) -> Step<f64> {
        let (a, b) = self.interval(interval)?;
        let n = self.parts(level)?;
        Ok(if i == 0 {
            a
        } else if i >= n {
            b
        } else {
            a + (b - a) * i as f64 / n as f64
        })
    }

    /// The breaks: each span's start and the last span's end.
    fn breaks(&self) -> Step<Vec<f64>> {
        let mut out = Vec::new();
        for s in &self.spans {
            out.push(self.at(s.interval, s.level, s.index)?);
        }
        if let Some(s) = self.spans.last() {
            out.push(self.at(s.interval, s.level, s.index.saturating_add(1))?);
        }
        Ok(out)
    }

    /// A span's width, from its interval and level (so spans of one interval compare exactly).
    fn width(&self, s: Span) -> Step<f64> {
        let (a, b) = self.interval(s.interval)?;
        Ok((b - a) / self.parts(s.level)? as f64)
    }

    /// The mesh with each span flagged in `cut` split into its two halves.
    fn split(&mut self, cut: &[bool]) -> Step<()> {
        let mut out = Vec::new();
        for (s, c) in self.spans.iter().zip(cut) {
            if *c {
                let level = s
                    .level
                    .checked_add(1)
                    .ok_or_else(|| internal("a span past the mesh's levels"))?;
                let index = s
                    .index
                    .checked_mul(2)
                    .ok_or_else(|| internal("a span past the mesh's levels"))?;
                self.parts(level)?;
                out.push(Span { level, index, ..*s });
                out.push(Span {
                    level,
                    index: index + 1,
                    ..*s
                });
            } else {
                out.push(*s);
            }
        }
        self.spans = out;
        Ok(())
    }

    /// Splits every span more than twice as wide as a neighbour that has been refined (level
    /// above 0), pass by pass, until none is or [`GRADE_PASSES`] are made. Neighbouring spans
    /// then differ by at most a factor 2 where the mesh was refined: the interpolant's
    /// Lebesgue constant on a mesh graded over 10 levels is 3.2 at ratio 2, 19 at ratio 3 and
    /// 153 at ratio 4 (computed for the design in #24604), so the misfit a span leaves does
    /// not grow into its coarser neighbours. Spans of the start mesh are not split for each
    /// other: neighbouring base intervals may differ by any factor, as without refinement. Nor
    /// are spans across a joint where a target breaks (`corners`, [`breaks_at`]): equal spans
    /// never graded across a base break, and a corner's misfit is judged on the spans its
    /// misses make ([`fit_direction`]). An end flagged in `floor` (a target gives two
    /// derivatives there) keeps an end span that halving would take below [`G2_END_FLOOR`] in
    /// half width: a neighbour refined for its own misses must not narrow it toward the width
    /// at which its interpolation system is singular.
    fn grade(&mut self, corners: &[f64], floor: [bool; 2]) -> Step<()> {
        for _ in 0..GRADE_PASSES {
            let widths: Vec<f64> = self
                .spans
                .iter()
                .map(|s| self.width(*s))
                .collect::<Step<_>>()?;
            let breaks = self.breaks()?;
            // the break between span `i` and span `i + 1` is a corner
            let corner = |i: usize| {
                breaks
                    .get(i + 1)
                    .is_some_and(|x| corners.iter().any(|c| (c - x).abs() <= BREAK_GAP))
            };
            let finer = |w: f64, j: Option<usize>| {
                j.and_then(|j| self.spans.get(j).zip(widths.get(j)))
                    .is_some_and(|(n, wn)| n.level > 0 && w > 2.0 * wn)
            };
            let last = widths.len().saturating_sub(1);
            let kept = |i: usize, w: f64| {
                w / 4.0 < G2_END_FLOOR && ((i == 0 && floor[0]) || (i == last && floor[1]))
            };
            let cut: Vec<bool> = widths
                .iter()
                .enumerate()
                .map(|(i, &w)| {
                    let left = i.checked_sub(1).filter(|&j| !corner(j));
                    let right = i.checked_add(1).filter(|_| !corner(i));
                    !kept(i, w) && (finer(w, left) || finer(w, right))
                })
                .collect();
            if !cut.contains(&true) {
                return Ok(());
            }
            self.split(&cut)?;
        }
        Ok(())
    }
}

/// Whether target `tg` breaks at its joint `j`: a curve whose one-sided tangents there turn by
/// more than [`TANGENT_TOL`] (a corner), or a field whose one-sided values there differ by more
/// than its tolerance. Each side is read with its own step, a 64th of `reach` on that side but
/// at most a 64th of the way to the next joint or the network's end (the step of the
/// arc-length table's end slopes, [`Track::new`]), so a short piece beside a long one is read
/// inside itself: the tangents by second-order one-sided differences, the values extrapolated
/// linearly from two points, off by about `|f‴| d²` or `|f″| d²` for the step `d`, against a
/// turn or a jump of the first order. Only a joint at the network's end itself has no side
/// there, and is no break. A tangent joint, where the misfit falls as `h²`, is split as any
/// span is.
fn breaks_at(tg: &mut Target, j: f64, reach: [f64; 2]) -> Step<bool> {
    let (mut below, mut above) = (0.0f64, 1.0f64);
    for &x in &tg.joints {
        if x < j - BREAK_GAP {
            below = below.max(x);
        } else if x > j + BREAK_GAP {
            above = above.min(x);
        }
    }
    let (gl, gr) = (j - below, above - j);
    if !(gt(gl, BREAK_GAP) && gt(gr, BREAK_GAP)) {
        return Ok(false);
    }
    let (a, b) = (reach[0].min(gl) / 64.0, reach[1].min(gr) / 64.0);
    let mut f = |x: f64| (tg.value)(x);
    let (m2, m1, c, p1, p2) = (
        f(j - 2.0 * a)?,
        f(j - a)?,
        f(j)?,
        f(j + b)?,
        f(j + 2.0 * b)?,
    );
    Ok(match tg.what {
        Fitted::Curve(_) => {
            let left = c * 3.0 - m1 * 4.0 + m2;
            let right = p1 * 4.0 - c * 3.0 - p2;
            // the angle between them; not a number (a side that stands still) breaks
            let angle = det::atan2(left.cross(right).length(), left.dot(right));
            angle.is_nan() || gt(angle, TANGENT_TOL)
        }
        Fitted::CrossTangent(_) => {
            let jump = (m1 * 2.0 - m2).distance(p1 * 2.0 - p2);
            jump.is_nan() || gt(jump, tg.tol)
        }
    })
}

/// Whether target `tg` breaks ([`breaks_at`]) at one of its joints at an end of the span
/// `[lo, hi]`, each side read within the span's width.
fn breaks_at_joint(tg: &mut Target, lo: f64, hi: f64) -> Step<bool> {
    let h = hi - lo;
    let near: Vec<f64> = tg
        .joints
        .iter()
        .copied()
        .filter(|j| (j - lo).abs() <= BREAK_GAP || (j - hi).abs() <= BREAK_GAP)
        .collect();
    for j in near {
        if breaks_at(tg, j, [h, h])? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The refusal for the worst fit: a curve whose misfit its lean out of a face accounts for is
/// refused as leaning; else not fitted, naming the curve's sharpest joint where it turns.
fn not_fitted((_, what, off, joint, lean): Worst) -> NetworkSurfaceRefusal {
    if let (Fitted::Curve(curve), Some(l)) = (what, lean) {
        return NetworkSurfaceRefusal::LeansOffFace {
            curve,
            boundary: l.boundary,
            degrees: l.degrees,
            strength: l.strength,
        };
    }
    NetworkSurfaceRefusal::NotFitted {
        what,
        off,
        joint: named(joint),
    }
}

/// A joint named in a refusal: only one that turns (pieces that meet tangent are no corner).
fn named(joint: Option<(Vec3, f64)>) -> Option<([f64; 3], f64)> {
    joint
        .filter(|(_, angle)| *angle > TANGENT_TOL)
        .map(|(p, a)| (p.to_array(), a))
}

/// A target's misfit past its tolerance in one span ([`fit_direction`]).
#[derive(Clone, Copy)]
struct Miss {
    span: usize,
    target: usize,
    /// The largest misfit past the tolerance at the span's samples ([`SAMPLES`]).
    off: f64,
    /// `off` over the target's tolerance.
    ratio: f64,
    /// The largest misfit past the tolerance at the span's quarter points; 0 where only the
    /// midpoint misses.
    quarter: f64,
    /// Every quarter point that misses does so by no more than the target's leans leave there
    /// ([`lean_responses`]).
    leaned: bool,
    /// The same of every sample that misses, the midpoint too ([`G2_LEAN_FLOOR`]).
    leaned_all: bool,
}

/// For each end of `tg` where it leans out of a face and takes a derivative, the spline of
/// the error that the lean leaves in its fit, in `fit`'s space.
///
/// The fit is linear in its data. The end derivative it takes, `D`, is the curve's own, `c′`,
/// without its part along the face's normal: `D = c′ − δ`, `|δ| = |d1| sin θ`
/// ([`Lean::slope`]). So the fit is the fit with `c′` as end derivative minus the spline `e`
/// with the same conditions, `δ` as that end derivative and 0 for all other data. `e = δ φ`,
/// `φ` the response to a unit slope, so `|e(t)| = |δ| |φ(t)|`: exact at every `t`, for the
/// mesh at hand. `e` is 0 at every break, and `φ` falls from each span to the next away from
/// the end (by `2 − √3` on even spans), but not to nothing: the spans beside the end span miss
/// by the lean too. By the triangle inequality a miss is at most the misfit of the fit with
/// `c′` plus `Σ |e(t)|` over the ends, so one past its tolerance by more than that sum is not
/// the leans' doing: a kink there is judged as anywhere else.
fn lean_responses(fit: &EndFit, tg: &Target) -> Step<Vec<Vec<Vec3>>> {
    let mut responses = Vec::new();
    for (e, lean) in tg.lean.iter().enumerate() {
        let (Some(l), Some(given)) = (lean, fit.given.get(e)) else {
            continue;
        };
        if *given == 0 {
            continue;
        }
        // any direction: only the length of `e` is read
        let data: Vec<Vec3> = fit
            .kinds
            .iter()
            .map(|&(end, order)| {
                let slope = if end == e && order == 1 { l.slope } else { 0.0 };
                Vec3::new(slope, 0.0, 0.0)
            })
            .collect();
        responses.push(fit.interp.fit(&data)?);
    }
    Ok(responses)
}

/// The common cubic space of a direction and each target's control points in it, refined
/// where the fit misses (#24604).
///
/// The start mesh cuts each interval of `base` (increasing, from 0 to 1) into `m₀` equal parts,
/// `m₀ = ⌈MIN_SPANS / intervals⌉`. Each round fits every target in the mesh's space and checks
/// it at [`SAMPLES`] of every span, the quarter points and the midpoint; every span where a
/// target is off by more than its tolerance at one of them is split in half, and the mesh is
/// graded ([`Mesh::grade`]). A G2 end gets one more knot in its end span, room for its second
/// derivative. `ders` counts the derivatives at each end; a target that gives fewer there (a
/// cross-boundary field at a corner, which is fitted free, #23840) is matched with values
/// inside the end span in their place. A mesh that fits on its start is the start mesh, so
/// such a network is built as with equal spans, bit for bit.
///
/// A fit that returns is within its tolerance at the quarter points and the midpoint of every
/// span. That is a sampled check, not a bound (`u` runs across a span):
/// - where the error has the shape of the Hermite remainder `u²(1 − u)²`, the midpoint is its
///   peak;
/// - where the target is a quartic on a span that the fit takes as one cubic piece, the error
///   there is `u (1 − u) q(u)` with `q` quadratic (the fit meets the target at every break),
///   and it is at most 1.8601 times the largest of its three samples: the Lebesgue constant
///   `max Σᵢ |u (1 − u) ℓᵢ(u) / (uᵢ (1 − uᵢ))|`, `ℓᵢ` the quadratic Lagrange basis on
///   `uᵢ = 1/4, 1/2, 3/4`, reached at `u = 0.128` and `0.872`. The quarter points alone give no
///   such constant: `u (1 − u)(u − 1/4)(u − 3/4)` is 0 at both;
/// - a feature narrower than a quarter of a span that lies between the samples and the breaks
///   is not seen.
///
/// The level `K` is the last one equal spans doubled reached: the smallest `k` with
/// `intervals m₀ 2^k · 2 > MAX_SPANS`. Up to it a span is split freely. The rules below judge a
/// span's misfit at its quarter points only. [`KINK_QUARTER`] and the length floor are
/// quarter-point values: the same kink reads 1.035 times as much at the midpoint, and so does a
/// lean's end-span misfit on equal spans. Judged with them, a midpoint miss refuses networks
/// that a check at the quarter points builds (a declared corner of 1.01° between lines of 18.4
/// to 18.8 mm, at 1e-4 mm). So a span at `K` or past it that misses only at its midpoint is
/// split, and refused as not fitted only where the floors of the last item forbid the split.
///
/// A span at `K` or past it that misses at a quarter point beside a joint where its target
/// breaks ([`breaks_at_joint`]: a corner, or a field that jumps) refuses the network at once:
/// the misfit there falls with `h` or not at all, and a coarser span across the joint only
/// lowers it on this side, so the miss is a miss on equal spans at this level too. A tangent
/// joint is split as any span is.
/// Any other miss at `K` or past it is judged only when both its neighbours are at `K` or past
/// it, as on equal spans at `K`: the misfit beside a jump of a derivative depends on the spans
/// on both sides, and a coarser neighbour makes it larger. A coarser neighbour is split with
/// it instead, and the miss is judged in a later round. A miss that is judged refuses the
/// network instead of splitting under the conditions below.
///
/// A span whose quarter-point misses the target's leaning ends account for is split instead,
/// down to the numerical floors below: the end span, and the spans beside it that the end
/// slope's error carries into ([`lean_responses`]). The error falls with the end span's width,
/// so narrowing compensates for an increased tangent strength without widening the tolerance.
/// An end span with two derivatives goes down to [`G2_LEAN_FLOOR`], not [`G2_END_FLOOR`], when
/// the leans account for every sample that misses, the midpoint included.
///
/// - half the target's polyline through the span's ends and its quarter points is shorter than
///   `L* = tol / (2 · 0.0766 sin(TANGENT_TOL / 2))` (about 746 tol). A kink of angle `θ` at a
///   break of equal spans leaves `2 · 0.0766 · L sin(θ/2)` in a span of length `L`
///   ([`KINK_QUARTER`]), so a span split only while half its polyline is at least `L*` does not
///   fit a kink above [`TANGENT_TOL`] there. Inside a span, on graded spans and near the
///   network's end a kink leaves less, so an undeclared kink up to about 1.3 times
///   `TANGENT_TOL`, and larger ones in the first spans from an end, can be fitted past `K`. The
///   polyline, not the chord, so that a hairpin is split. This length is a curve's; a
///   cross-boundary field whose polyline is that short is refused only where its half width is
///   below [`FIELD_FLOOR`] too;
/// - it is an end span at an end where a target gives two derivatives and its half width is
///   below [`G2_END_FLOOR`] ([`G2_LEAN_FLOOR`] for a miss the leans account for; the mesh is
///   shared, so a miss of any target there counts, and grading leaves an end span below the
///   general floor as it is), or any span whose half width is below `2 BREAK_GAP`
///   ([`BREAK_GAP`]).
///
/// More than [`MAX_SPANS`] spans refuse as the worst misfit of the round. Each round that does
/// not return splits a span or refuses, so at most `MAX_SPANS` rounds run; the kernel's cancel
/// token is polled each round and for each target.
#[allow(clippy::too_many_lines)] // one refinement loop: fit, check, refuse or split
fn fit_direction(
    k: &Kernel,
    base: &[f64],
    ders: [usize; 2],
    targets: &mut [Target],
    periodic: bool,
) -> Step<(Space, Vec<Vec<Vec3>>)> {
    let intervals = base.len().saturating_sub(1).max(1);
    // `intervals` is at least 1: a ceiling division, by a divisor that is never 0
    let m0 = (MIN_SPANS + intervals - 1)
        .checked_div(intervals)
        .unwrap_or(1);
    // The last level of equal spans: at most 6, as `intervals m₀` is at least MIN_SPANS.
    let mut last = 0u32;
    for level in 0..u32::BITS {
        last = level;
        let spans = intervals
            .checked_mul(m0)
            .and_then(|n| n.checked_mul(1usize.checked_shl(level)?))
            .and_then(|n| n.checked_mul(2));
        if spans.is_none_or(|n| n > MAX_SPANS) {
            break;
        }
    }
    let mut mesh = Mesh {
        base,
        m0: u64::try_from(m0).map_err(|_| internal("a span count"))?,
        spans: Vec::new(),
    };
    for interval in 0..base.len().saturating_sub(1) {
        for index in 0..mesh.m0 {
            mesh.spans.push(Span {
                interval,
                level: 0,
                index,
            });
        }
    }
    let kink = 2.0 * KINK_QUARTER * det::sin(TANGENT_TOL / 2.0);
    // The joints where a target breaks, each side read at the last level of equal spans of its
    // base interval: grading does not cross them.
    let mut corners: Vec<f64> = Vec::new();
    let level_k = mesh.parts(last)? as f64;
    for tg in targets.iter_mut() {
        k.check_cancelled(OP)?;
        let joints = tg.joints.clone();
        for j in joints {
            let at = base.iter().position(|b| (b - j).abs() <= BREAK_GAP);
            let side = |d: isize| {
                let i = at?;
                Some((base.get(i.checked_add_signed(d)?)? - base.get(i)?).abs())
            };
            let (Some(l), Some(r)) = (side(-1), side(1)) else {
                continue;
            };
            if breaks_at(tg, j, [l / level_k, r / level_k])? {
                corners.push(j);
            }
        }
    }
    let mut worst_seen: Option<Worst> = None;
    for _ in 0..=MAX_SPANS {
        k.check_cancelled(OP)?;
        let breaks = mesh.breaks()?;
        let spans = breaks.len().saturating_sub(1);
        let mut space = Space::with_breaks(3, &breaks)?;
        let br = |k: usize| breaks.get(k).copied().unwrap_or(0.0);
        let mid = |k: usize| (br(k) + br(k + 1)) / 2.0;
        let mut extra = Vec::new();
        if ders[0] >= 2 {
            extra.push(mid(0));
        }
        if ders[1] >= 2 {
            extra.push(mid(spans.saturating_sub(1)));
        }
        space = space.refined(&extra)?;
        let mut fits: Vec<EndFit> = Vec::new();
        let mut ctrls = Vec::new();
        let mut worst: Option<Worst> = None;
        let mut misses: Vec<Miss> = Vec::new();
        let mut givens: Vec<[usize; 2]> = Vec::new();
        for (ti, tg) in targets.iter_mut().enumerate() {
            k.check_cancelled(OP)?;
            let given = [0, 1].map(|e| {
                tg.ders
                    .get(e)
                    .map_or(0, Vec::len)
                    .min(ders.get(e).copied().unwrap_or(0))
            });
            givens.push(given);
            let fi = if let Some(fi) = fits.iter().position(|f| f.given == given) {
                fi
            } else {
                fits.push(EndFit::new(&space, &breaks, ders, given, periodic)?);
                fits.len() - 1
            };
            let fit = fits.get(fi).ok_or_else(|| internal("an end fit index"))?;
            let data: Vec<Vec3> = fit
                .interp
                .conds()
                .iter()
                .zip(&fit.kinds)
                .map(|(c, (end, order))| match order {
                    0 => (tg.value)(c.t),
                    o => tg
                        .ders
                        .get(*end)
                        .and_then(|d| d.get(o - 1))
                        .copied()
                        .ok_or_else(|| internal("a derivative is missing")),
                })
                .collect::<Step<_>>()?;
            let what = Some(tg.what);
            let ctrl = fit
                .interp
                .fit(&data)
                .map_err(|e| fit_failed(e.into(), what))?;
            let responses = lean_responses(fit, tg).map_err(|e| fit_failed(e, what))?;
            for s in 0..spans {
                let h = br(s + 1) - br(s);
                // A lean at the crossing this span ends at, if it accounts for a misfit here:
                // the end slope error leaves at most LEAN_PEAK h |d1| sin θ in the end span
                // (G2_LEAN_PEAK with two derivatives), and
                // that is at least the part of the misfit past the tolerance, so without the lean
                // the span would be within it.
                let end = match (s == 0, s + 1 == spans) {
                    (true, _) => Some(0),
                    (_, true) => Some(1),
                    _ => None,
                };
                let lean = end.and_then(|e| tg.lean.get(e).copied().flatten());
                let two = end.and_then(|e| given.get(e)).is_some_and(|n| *n >= 2);
                let peak = if two { G2_LEAN_PEAK } else { LEAN_PEAK };
                let (mut miss, mut quarter) = (0.0f64, 0.0f64);
                // only a target with a leaning end can have a miss the lean accounts for
                let mut leaned = !responses.is_empty();
                let mut leaned_all = leaned;
                for q in SAMPLES {
                    let t = br(s) + h * q;
                    let off = space.eval(&ctrl, t, 0)?.distance((tg.value)(t)?);
                    if off > tg.tol {
                        miss = miss.max(off);
                        let mut carried = 0.0;
                        for e in &responses {
                            carried += space.eval(e, t, 0)?.length();
                        }
                        let accounted = off - tg.tol <= carried;
                        leaned_all &= accounted;
                        // the late-miss rules judge the quarter points only
                        if q != 0.5 {
                            quarter = quarter.max(off);
                            leaned &= accounted;
                        }
                        if worst.as_ref().is_none_or(|(w, ..)| off / tg.tol > *w) {
                            let lean = lean.filter(|l| peak * h * l.slope >= off - tg.tol);
                            worst = Some((off / tg.tol, tg.what, off, tg.joint, lean));
                        }
                    }
                }
                if miss > 0.0 {
                    misses.push(Miss {
                        span: s,
                        target: ti,
                        off: miss,
                        ratio: miss / tg.tol,
                        quarter,
                        leaned,
                        leaned_all,
                    });
                }
            }
            ctrls.push(ctrl);
        }
        let Some(worst) = worst else {
            return Ok((space, ctrls));
        };
        // Misses at the last level of equal spans or past it, the worst first: refuse where
        // splitting would build what equal spans refused.
        let mut late: Vec<Miss> = misses
            .iter()
            .filter(|m| mesh.spans.get(m.span).is_some_and(|sp| sp.level >= last))
            .copied()
            .collect();
        late.sort_by(|a, b| b.ratio.total_cmp(&a.ratio));
        // An end where some target gives two derivatives: its end span has a floor.
        let g2 = [0, 1].map(|e| givens.iter().any(|g| g.get(e).is_some_and(|n| *n >= 2)));
        let mut cut = vec![false; mesh.spans.len()];
        for m in &misses {
            if let Some(c) = cut.get_mut(m.span) {
                *c = true;
            }
        }
        for Miss {
            span: s,
            target: ti,
            off,
            quarter,
            leaned,
            leaned_all,
            ..
        } in late
        {
            let (lo, hi) = (br(s), br(s + 1));
            let h = hi - lo;
            let end = match (s == 0, s + 1 == spans) {
                (true, _) => Some(0),
                (_, true) => Some(1),
                _ => None,
            };
            let two = end.and_then(|e| g2.get(e)).copied().unwrap_or(false);
            let g2_floor = if leaned_all {
                G2_LEAN_FLOOR
            } else {
                G2_END_FLOOR
            };
            let floor = (two && h / 2.0 < g2_floor) || h / 2.0 < 2.0 * BREAK_GAP;
            // A miss at the midpoint only is split, unless a floor forbids it: the rules below
            // take quarter-point values (KINK_QUARTER, the length floor).
            if quarter <= 0.0 {
                if floor {
                    let tg = targets.get(ti).ok_or_else(|| internal("a target index"))?;
                    return refuse(NetworkSurfaceRefusal::NotFitted {
                        what: tg.what,
                        off,
                        joint: named(tg.joint),
                    });
                }
                continue;
            }
            let off = quarter;
            {
                let tg = targets
                    .get_mut(ti)
                    .ok_or_else(|| internal("a target index"))?;
                // A corner first: a coarser span across it lowers the misfit on this side, so a
                // miss here is a miss on equal spans at this level too.
                if breaks_at_joint(tg, lo, hi)? {
                    return refuse(NetworkSurfaceRefusal::NotFitted {
                        what: tg.what,
                        off,
                        joint: named(tg.joint),
                    });
                }
            }
            // A miss is judged only between spans at the last level or past it, where equal
            // spans had the same mesh on both sides: the misfit beside a jump of a derivative
            // depends on the spans on both sides. A coarser neighbour is split with it instead.
            let mut coarse = false;
            for j in [s.checked_sub(1), s.checked_add(1)].into_iter().flatten() {
                if mesh.spans.get(j).is_some_and(|sp| sp.level < last) {
                    coarse = true;
                    if let Some(c) = cut.get_mut(j) {
                        *c = true;
                    }
                }
            }
            if coarse {
                continue;
            }
            let tg = targets
                .get_mut(ti)
                .ok_or_else(|| internal("a target index"))?;
            // Grade a lean's boundary layer rather than applying the interior kink's length
            // floor to it, within the numerical floors; the sampled fit decides when it is
            // close enough.
            if leaned && !floor {
                continue;
            }
            let refusal = NetworkSurfaceRefusal::NotFitted {
                what: tg.what,
                off,
                joint: named(tg.joint),
            };
            let mut length = 0.0;
            let mut prev: Option<Vec3> = None;
            for t in [lo, lo + h * 0.25, lo + h * 0.75, hi] {
                let p = (tg.value)(t)?;
                if let Some(q) = prev {
                    length += p.distance(q);
                }
                prev = Some(p);
            }
            let short = !gt(length / 2.0 * kink, tg.tol)
                && match tg.what {
                    Fitted::Curve(_) => true,
                    Fitted::CrossTangent(_) => h / 2.0 < FIELD_FLOOR,
                };
            if short || floor {
                return refuse(refusal);
            }
        }
        mesh.split(&cut)?;
        mesh.grade(&corners, g2)?;
        if mesh.spans.len() > MAX_SPANS {
            return refuse(not_fitted(worst));
        }
        worst_seen = Some(worst);
    }
    Err(worst_seen.map_or_else(
        || internal("a fit that neither fits nor misses"),
        |w| Stop::Refused(not_fitted(w)),
    ))
}

/// Linear interpolation at `x` of `values` given at the increasing parameters `xs` (held
/// constant beyond the first and last; a lone value everywhere).
fn lerp_between<T: Linear>(xs: &[f64], values: &[T], x: f64) -> T {
    let at = |i: usize| values.get(i).copied().unwrap_or_else(T::zero);
    match (xs.len(), values.len()) {
        (0, _) | (_, 0) => T::zero(),
        (1, _) | (_, 1) => at(0),
        (n, _) => {
            let k = xs.partition_point(|t| *t <= x).saturating_sub(1).min(n - 2);
            let (x0, x1) = (
                xs.get(k).copied().unwrap_or(0.0),
                xs.get(k + 1).copied().unwrap_or(0.0),
            );
            let w = if x1 > x0 {
                ((x - x0) / (x1 - x0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let next = values.get(k + 1).copied().unwrap_or_else(|| at(k));
            at(k).times(1.0 - w).plus(next.times(w))
        }
    }
}

/// How a curve runs over the network parameter: its arc-length position at network parameter
/// `x`, and the shift that puts it through the crossing points exactly.
struct Placement {
    map: Monotone,
    /// The map at strength 1 where an end of `map` is scaled by a tangent strength
    /// ([`Placement::ders_at_one`]).
    at_one: Option<Monotone>,
    /// The network parameters of the crossings and each crossing's shift.
    at: Vec<f64>,
    shift: Vec<Vec3>,
}

impl Placement {
    fn point(&self, track: &mut Track, x: f64) -> Step<Vec3> {
        Ok(track.point(self.map.eval(x)[0])? + lerp_between(&self.at, &self.shift, x))
    }

    /// The network parameter at which the curve is at arc length `s`: the map's inverse, by
    /// bisection (the map increases).
    fn param_of(&self, s: f64) -> f64 {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..64 {
            let mid = (lo + hi) / 2.0;
            if self.map.eval(mid)[0] < s {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo + hi) / 2.0
    }

    /// The first two derivatives by the network parameter at `x`.
    fn ders(&self, track: &mut Track, x: f64) -> Step<(Vec3, Vec3)> {
        self.ders_on(&self.map, track, x)
    }

    /// [`Placement::ders`] on the placement at strength 1: the same curve, run at the speed it
    /// has where no tangent strength scales its ends. The G2 check reads the curve here
    /// ([`end_conditions`]), so that what it accepts does not depend on the strength.
    fn ders_at_one(&self, track: &mut Track, x: f64) -> Step<(Vec3, Vec3)> {
        self.ders_on(self.at_one.as_ref().unwrap_or(&self.map), track, x)
    }

    fn ders_on(&self, map: &Monotone, track: &mut Track, x: f64) -> Step<(Vec3, Vec3)> {
        let [s, ds, dds] = map.eval(x);
        // The curve runs from its first node to its last (the map increases).
        let kept = [map.eval(0.0)[0], map.eval(1.0)[0]];
        let (p1, p2) = track.ders(s, kept)?;
        // The shift is linear between crossings: its slope on the span at x.
        let slope = match self.at.len() {
            0 | 1 => Vec3::ZERO,
            n => {
                let k = self
                    .at
                    .partition_point(|t| *t <= x)
                    .saturating_sub(1)
                    .min(n - 2);
                match (
                    self.at.get(k),
                    self.at.get(k + 1),
                    self.shift.get(k),
                    self.shift.get(k + 1),
                ) {
                    (Some(&x0), Some(&x1), Some(&s0), Some(&s1)) if x1 > x0 => {
                        (s1 - s0) / (x1 - x0)
                    }
                    _ => Vec3::ZERO,
                }
            }
        };
        Ok((p1 * ds + slope, p2 * (ds * ds) + p1 * dds))
    }
}

/// A placement through `nodes` (network parameter, arc-length position), with the shifts that
/// take the curve onto `targets` at the crossings `(x, s)` it was measured at. `ends` scales the
/// curve's speed at its first and last node: the tangent strength of the conditioned curve it
/// ends on there, 1 elsewhere ([`Monotone::with_end_factors`]; the strengths are in range, so
/// the map increases; through three nodes or more it is as smooth at the inner nodes as the
/// map at strength 1).
fn placement(
    track: &mut Track,
    nodes: &[(f64, f64)],
    crossings: &[(f64, f64, Vec3)],
    ends: [f64; 2],
    periodic: bool,
) -> Step<Placement> {
    let (mut xs, mut ys): (Vec<f64>, Vec<f64>) = (
        nodes.iter().map(|n| n.0).collect(),
        nodes.iter().map(|n| n.1).collect(),
    );
    if periodic {
        // Round a ring, from 0 back to 1: one node more each way, a period on, so that the
        // slopes at 0 and 1 are both the one from the last interval and the first (Fritsch and
        // Butland's at an inner node), and the ring runs on through its seam at one speed. The
        // slopes at the other nodes are as without them.
        let at = |v: &[f64], i: usize| v.get(i).copied();
        let n = xs.len();
        if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
            n.checked_sub(2).and_then(|i| at(&xs, i)),
            n.checked_sub(2).and_then(|i| at(&ys, i)),
            at(&xs, 1),
            at(&ys, 1),
        ) {
            xs = [x0 - 1.0].into_iter().chain(xs).chain([1.0 + x1]).collect();
            ys = [y0 - 1.0].into_iter().chain(ys).chain([1.0 + y1]).collect();
        }
    }
    let curve = track.id;
    let out_of_order =
        move |_: SolidError| Stop::Refused(NetworkSurfaceRefusal::CrossedOutOfOrder { curve });
    let (map, at_one) = if ends == [1.0, 1.0] {
        (Monotone::new(xs, ys).map_err(out_of_order)?, None)
    } else {
        let one = Monotone::new(xs.clone(), ys.clone()).map_err(out_of_order)?;
        (
            Monotone::with_end_factors(xs, ys, ends).map_err(out_of_order)?,
            Some(one),
        )
    };
    let mut at = Vec::new();
    let mut shift = Vec::new();
    for &(x, s, q) in crossings {
        at.push(x);
        shift.push(q - track.point(s)?);
    }
    Ok(Placement {
        map,
        at_one,
        at,
        shift,
    })
}

/// The frame of the face along conditioned curve `e`, with the tangent and outward directions
/// made orthonormal in its tangent plane.
struct Frame {
    n: Vec3,
    t: Vec3,
    b: Vec3,
    form: [f64; 3],
}

impl Frame {
    /// `II(w, w)` for `w = a·b + c·t`.
    fn second(&self, a: f64, c: f64) -> f64 {
        let [tt, tb, bb] = self.form;
        c * c * tt + 2.0 * a * c * tb + a * a * bb
    }
}

/// `ts[i]`, mutably.
fn track<'t, 'a>(ts: &'t mut [Track<'a>], i: usize) -> Step<&'t mut Track<'a>> {
    ts.get_mut(i).ok_or_else(|| internal("a curve index"))
}

/// `x[i][j]`.
fn cross_at(x: &[Vec<Crossing>], i: usize, j: usize) -> Step<Crossing> {
    x.get(i)
        .and_then(|row| row.get(j))
        .copied()
        .ok_or_else(|| internal("a crossing index"))
}

/// `xs[i]`.
fn param(xs: &[f64], i: usize) -> Step<f64> {
    xs.get(i)
        .copied()
        .ok_or_else(|| internal("a parameter index"))
}

/// The componentwise least and greatest of two points.
fn lo_hi(lo: Vec3, hi: Vec3, p: Vec3) -> (Vec3, Vec3) {
    (
        Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z)),
        Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z)),
    )
}

/// A surface through a curve network (see the module documentation): curves `u` in one
/// direction, `v` (possibly none) in the other. A refusal names the curves by their family and
/// their index in `u` or `v`.
///
/// # Errors
///
/// `InvalidInput` for tolerances that are not finite and positive; those of the surface's
/// construction. A failure of the spline space is not an error but the refusal
/// [`NetworkSurfaceRefusal::FitFailed`], which keeps its reason.
pub fn network_surface(
    k: &Kernel,
    u: Vec<NetworkCurve>,
    v: Vec<NetworkCurve>,
    tol: Tolerances,
) -> Result<std::result::Result<BSplineSurface, NetworkSurfaceRefusal>> {
    Ok(network_surface_with_sides(k, u, v, tol)?.map(|(s, _)| s))
}

/// [`network_surface`] with the curves at the surface's sides, as the network placed them
/// ([`NetworkSides`]): which curves a caller proves the sides on, and whether the surface is
/// closed round.
///
/// # Errors
///
/// As [`network_surface`].
pub fn network_surface_with_sides(
    k: &Kernel,
    u: Vec<NetworkCurve>,
    v: Vec<NetworkCurve>,
    tol: Tolerances,
) -> Result<std::result::Result<(BSplineSurface, NetworkSides), NetworkSurfaceRefusal>> {
    surface_within(k, u, v, tol, FOLD_EXTRA_CELLS)
}

/// The curves at the sides of a network surface, after the network has ordered, oriented and
/// (where a direction's curves are closed, or carry the conditions) swapped its curves: the
/// surface's u runs along its u-curves, which are at `v` = its first and last parameter, and
/// its v along the v-curves, at `u` = its first and last. A caller proves the sides on these
/// curves, and reads whether the surface is closed round from here rather than from the
/// curves' geometry, so that the two never disagree (a curve whose ends are within the
/// crossing tolerance is a ring here, whatever its ends' topology says).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkSides {
    /// The u-curves are rings round a tube: the surface is periodic in u, its seam at u's first
    /// and last parameter (one curve), and its two sides along u are rings, each closed on
    /// itself.
    pub closed: bool,
    /// The first and last u-curve (along the v-curves, or as given in a loft): the sides at the
    /// first and last v. A point stands for a side collapsed to it; with one u-curve, both are
    /// that curve.
    pub u_ends: [CurveId; 2],
    /// The first and last v-curve (along the u-curves): the sides at the first and last u. On a
    /// closed surface both are the seam curve, the first v-curve (the other v-curves lie
    /// inside). With one v-curve on an open surface, both are that curve where it crosses the
    /// u-curves at their ends. `None` where no v-curve is a side: there are none (a loft: its
    /// sides there are the curves' ends, or, round rings, the seam through their starts), or
    /// the one v-curve crosses the u-curves partway.
    pub v_ends: Option<[CurveId; 2]>,
}

/// [`network_surface_with_sides`] with `extra` cells of the fold check's work ([`check_folds`]).
fn surface_within(
    k: &Kernel,
    u: Vec<NetworkCurve>,
    v: Vec<NetworkCurve>,
    tol: Tolerances,
    extra: usize,
) -> Result<std::result::Result<(BSplineSurface, NetworkSides), NetworkSurfaceRefusal>> {
    match build(k, u, v, tol, extra).map_err(|e| fit_failed(e, None)) {
        Ok(s) => Ok(Ok(s)),
        Err(Stop::Refused(r)) => Ok(Err(r)),
        Err(Stop::Failed(e)) => Err(e),
    }
}

fn build(
    k: &Kernel,
    u: Vec<NetworkCurve>,
    v: Vec<NetworkCurve>,
    tol: Tolerances,
    extra: usize,
) -> Step<(BSplineSurface, NetworkSides)> {
    if !(tol.cross > 0.0 && tol.cross.is_finite() && tol.fit > 0.0 && tol.fit.is_finite()) {
        return Err(Stop::Failed(bad("the tolerances must be positive")));
    }
    if u.len() > MAX_NETWORK_CURVES || v.len() > MAX_NETWORK_CURVES {
        return refuse(NetworkSurfaceRefusal::TooManyCurves);
    }
    let id = |family: Family, index: usize| CurveId { family, index };
    let mut us: Vec<Track> = u
        .into_iter()
        .enumerate()
        .map(|(i, c)| Track::new(id(Family::U, i), c))
        .collect::<Step<_>>()?;
    let mut vs: Vec<Track> = v
        .into_iter()
        .enumerate()
        .map(|(i, c)| Track::new(id(Family::V, i), c))
        .collect::<Step<_>>()?;
    // Closed curves (their ends within the crossing tolerance) are the rings of a tube: the
    // surface is periodic along them. They go in the u-direction, whose curves are then all
    // closed (a point may stand for a ring of no size, the apex of a cone), and carry no
    // continuity condition yet; the curves across a tube lie inside the network, so they carry
    // none either. Closed curves both ways would close the surface both ways (a torus).
    for t in us.iter_mut().chain(vs.iter_mut()).filter(|t| !t.point) {
        t.closed = t
            .pts
            .first()
            .zip(t.pts.last())
            .is_some_and(|(a, b)| a.distance(*b) <= tol.cross);
    }
    let first_closed = |ts: &[Track]| ts.iter().find(|t| t.closed).map(|t| t.id);
    match (first_closed(&us), first_closed(&vs)) {
        (Some(u), Some(v)) => return refuse(NetworkSurfaceRefusal::ClosedBothWays { u, v }),
        (None, Some(_)) => std::mem::swap(&mut us, &mut vs),
        _ => {}
    }
    let closed = first_closed(&us).is_some();
    if closed {
        let open = us.iter().find(|t| !t.closed && !t.point).map(|t| t.id);
        if let (Some(closed), Some(open)) = (first_closed(&us), open) {
            return refuse(NetworkSurfaceRefusal::ClosedAndOpen { closed, open });
        }
        if let Some(t) = us.iter().find(|t| t.condition.is_some()) {
            return refuse(NetworkSurfaceRefusal::ClosedConditioned { curve: t.id });
        }
        if let Some(t) = vs.iter().find(|t| t.condition.is_some()) {
            return refuse(NetworkSurfaceRefusal::ConditionInside { curve: t.id });
        }
    }
    let conditioned = |ts: &[Track]| ts.iter().any(|t| t.condition.is_some());
    let both = conditioned(&us) && conditioned(&vs);
    if both {
        // Conditions on curves of both directions meet at corners: two curves each way, and
        // G1 only (the corners of G2 on both are not built yet).
        if us.len() < 2 || vs.len() < 2 {
            return refuse(NetworkSurfaceRefusal::ConditionsBothWays);
        }
        if us
            .iter()
            .chain(&vs)
            .any(|t| t.continuity() == Continuity::G2)
        {
            return refuse(NetworkSurfaceRefusal::CurvatureBothWays);
        }
    }
    // Conditions go on the u-curves (on both directions when both carry some), and there are
    // two u-curves where possible.
    if !closed
        && ((conditioned(&vs) && !both) || (us.len() < 2 && vs.len() >= 2 && !conditioned(&us)))
    {
        std::mem::swap(&mut us, &mut vs);
    }
    let size = us
        .iter()
        .chain(&vs)
        .flat_map(|t| t.pts.iter())
        .fold(None, |acc: Option<(Vec3, Vec3)>, p| {
            Some(acc.map_or((*p, *p), |(lo, hi)| lo_hi(lo, hi, *p)))
        });
    let size = size.map_or(0.0, |(lo, hi)| lo.distance(hi));
    match (us.len(), vs.len()) {
        (0, _) | (1, 0) => return refuse(NetworkSurfaceRefusal::TooFewCurves),
        (1, _) if !conditioned(&us) => return refuse(NetworkSurfaceRefusal::OneCurve),
        _ => {}
    }
    let (nu, nv) = (us.len(), vs.len());
    // A side collapsed to a point: one at most, with another curve beside it in its own direction,
    // and the curves the other way (if any) running from it to the far side.
    let points = |ts: &[Track]| ts.iter().filter(|t| t.point).count();
    match (points(&us), points(&vs)) {
        (0, 0) => {}
        (1, 0) if nu >= 2 && nv != 1 => {}
        (0, 1) if nv >= 2 && nu >= 2 => {}
        _ => return refuse(NetworkSurfaceRefusal::PointMisplaced),
    }

    // Crossings: x[i][j] where u-curve i meets v-curve j (s along u-curve i, r along v-curve j).
    // Where one of them is a point, the crossing is that point itself, so that every curve
    // through it is moved onto it and the side stays collapsed.
    let mut x: Vec<Vec<Crossing>> = Vec::new();
    for a in &mut us {
        let mut row = Vec::new();
        for b in &mut vs {
            let mut c = closest(a, b, tol.cross)?;
            if a.point {
                c.at = a.point(0.0)?;
            } else if b.point {
                c.at = b.point(0.0)?;
            }
            row.push(c);
        }
        x.push(row);
    }
    // The first curve of a direction that is not a point (orders are read along it).
    let first_curve = |ts: &[Track]| ts.iter().position(|t| !t.point).unwrap_or(0);
    if closed {
        seams(&mut us, &mut x, nv)?;
    }

    // Order and orient: the u-curves in their order along the first v-curve, each v-curve running
    // from the first u-curve to the last; likewise the v-curves along the first u-curve.
    if nv >= 1 && nu >= 2 {
        let mut order: Vec<usize> = (0..nu).collect();
        let j0 = first_curve(&vs);
        let r_at = |i: usize| cross_at(&x, i, j0).map_or(0.0, |c| c.r);
        order.sort_by(|a, b| r_at(*a).total_cmp(&r_at(*b)));
        us = reorder(us, &order);
        x = reorder(x, &order);
        for (j, vj) in vs.iter_mut().enumerate() {
            // A point runs no way: nothing to orient.
            if vj.point {
                continue;
            }
            let rs: Vec<f64> = (0..nu)
                .map(|i| cross_at(&x, i, j).map(|c| c.r))
                .collect::<Step<_>>()?;
            match direction(&rs) {
                Some(true) => {}
                Some(false) => {
                    vj.flipped = !vj.flipped;
                    for row in &mut x {
                        if let Some(c) = row.get_mut(j) {
                            c.r = 1.0 - c.r;
                        }
                    }
                }
                None => return refuse(NetworkSurfaceRefusal::OutOfOrder { curve: vj.id }),
            }
        }
    } else if nv >= 1 {
        // One conditioned u-curve: each v-curve starts on it.
        if let Some(row) = x.first_mut() {
            for (vj, c) in vs.iter_mut().zip(row.iter_mut()) {
                if c.r > 0.5 {
                    vj.flipped = !vj.flipped;
                    c.r = 1.0 - c.r;
                }
            }
        }
    }
    if nv >= 2 {
        let mut order: Vec<usize> = (0..nv).collect();
        let i0 = first_curve(&us);
        let s_at = |j: usize| cross_at(&x, i0, j).map_or(0.0, |c| c.s);
        order.sort_by(|a, b| s_at(*a).total_cmp(&s_at(*b)));
        vs = reorder(vs, &order);
        for row in &mut x {
            *row = reorder(std::mem::take(row), &order);
        }
        for (ui, row) in us.iter_mut().zip(x.iter_mut()) {
            if ui.point {
                continue;
            }
            if closed {
                // a ring's crossings run from its seam (the first curve across, at 0) round
                // it: three or more give its direction; fewer, [`ring_directions`]
                let ss: Vec<f64> = row.iter().skip(1).map(|c| c.s).collect();
                if nv >= 3 {
                    match direction(&ss) {
                        Some(true) => {}
                        Some(false) => flip_ring(ui, row),
                        None => return refuse(NetworkSurfaceRefusal::OutOfOrder { curve: ui.id }),
                    }
                }
                continue;
            }
            let ss: Vec<f64> = row.iter().map(|c| c.s).collect();
            match direction(&ss) {
                Some(true) => {}
                Some(false) => {
                    ui.flipped = !ui.flipped;
                    for c in row.iter_mut() {
                        c.s = 1.0 - c.s;
                    }
                }
                None => return refuse(NetworkSurfaceRefusal::OutOfOrder { curve: ui.id }),
            }
        }
    }
    if closed && nv < 3 {
        ring_directions(&mut us, &mut x)?;
    } else if nv < 2 {
        // No order along the u-curves: each runs the way the one before it does.
        for i in 1..nu {
            let (prev_point, this_point) = (track(&mut us, i - 1)?.point, track(&mut us, i)?.point);
            if this_point || prev_point {
                continue;
            }
            let prev = track(&mut us, i - 1)?;
            let (ps, pe) = (prev.point(0.0)?, prev.point(1.0)?);
            let this = track(&mut us, i)?;
            let (s, e) = (this.point(0.0)?, this.point(1.0)?);
            if s.distance(ps) + e.distance(pe) > s.distance(pe) + e.distance(ps) {
                this.flipped = !this.flipped;
                if let Some(row) = x.get_mut(i) {
                    for c in row.iter_mut() {
                        c.s = 1.0 - c.s;
                    }
                }
            }
        }
    }
    // Where every curve of a loft ends at one point, that point ([`Network::meet`]).
    let mut meet: [Option<Vec3>; 2] = [None, None];
    // (a ring has no ends)
    if nv == 0 && !closed {
        // A loft passes through the curves in turn, so along each end it runs through their ends
        // in turn. Two neighbours that meet at an end (cross there, within the crossing
        // tolerance) hold it still for one step; unless every curve ends at that point it then
        // has to move on, and a smooth path through a point it stands still at overshoots back
        // past it: the surface folds out past its curves. Curves that meet end to end are the
        // sides of a patch, not sections across it.
        for (slot, e) in meet.iter_mut().zip([0.0, 1.0]) {
            let ends: Vec<Vec3> = us.iter_mut().map(|t| t.point(e)).collect::<Step<_>>()?;
            if let Some(first) = common_end(&ends, tol.cross)? {
                // the side of a three-sided patch: the first curve's end stands for it
                if ends.len() >= 2 {
                    *slot = Some(first);
                }
                continue;
            }
            let meet =
                |a: Vec3, b: Vec3| -> Step<bool> { Ok(point_distance(a, b)?.value <= tol.cross) };
            for (i, w) in ends.windows(2).enumerate() {
                if let [a, b] = w {
                    if meet(*a, *b)? {
                        let (a, b) = (track(&mut us, i)?.id, track(&mut us, i + 1)?.id);
                        return refuse(NetworkSurfaceRefusal::MeetAtEnd { a, b });
                    }
                }
            }
        }
    }

    // A point is a side: the first or last curve of its direction.
    for ts in [&us, &vs] {
        for (i, t) in ts.iter().enumerate() {
            if t.point && i != 0 && i + 1 != ts.len() {
                return refuse(NetworkSurfaceRefusal::PointInside { curve: t.id });
            }
        }
    }
    // Conditions only on the first and last u-curve.
    for (i, t) in us.iter().enumerate() {
        if t.condition.is_some() && i != 0 && i + 1 != nu {
            return refuse(NetworkSurfaceRefusal::ConditionInside { curve: t.id });
        }
    }
    let end_order = [
        us.first().map_or(0, |t| t.continuity().order()),
        if nu >= 2 {
            us.last().map_or(0, |t| t.continuity().order())
        } else {
            0
        },
    ];
    // Conditions only on the first and last v-curve.
    for (j, t) in vs.iter().enumerate() {
        if t.condition.is_some() && j != 0 && j + 1 != nv {
            return refuse(NetworkSurfaceRefusal::ConditionInside { curve: t.id });
        }
    }
    let end_order_v = [
        vs.first().map_or(0, |t| t.continuity().order()),
        if nv >= 2 {
            vs.last().map_or(0, |t| t.continuity().order())
        } else {
            0
        },
    ];

    // Network parameters (a point has no positions along it to average).
    let rows: Vec<Vec<f64>> = x
        .iter()
        .zip(&us)
        .filter(|(_, t)| !t.point)
        .map(|(row, _)| row.iter().map(|c| c.s).collect())
        .collect();
    let v_ids: Vec<CurveId> = vs.iter().map(|t| t.id).collect();
    let ubar = if closed && nv >= 1 {
        // round a ring and back to its seam: the first curve across again, at 1
        let rows: Vec<Vec<f64>> = rows
            .iter()
            .map(|r| r.iter().copied().chain([1.0]).collect())
            .collect();
        let mut round = network_params(&rows, nv + 1, &v_ids)?;
        round.pop();
        round
    } else {
        network_params(&rows, nv, &v_ids)?
    };
    let vbar: Vec<f64> = if nv == 0 {
        chord_params(&mut us)?
    } else if nu >= 2 {
        let cols: Vec<Vec<f64>> = (0..nv)
            .filter(|j| vs.get(*j).is_some_and(|t| !t.point))
            .map(|j| {
                (0..nu)
                    .map(|i| cross_at(&x, i, j).map(|c| c.r))
                    .collect::<Step<_>>()
            })
            .collect::<Step<_>>()?;
        let u_ids: Vec<CurveId> = us.iter().map(|t| t.id).collect();
        network_params(&cols, nu, &u_ids)?
    } else {
        // One conditioned curve, crossed at the start of every v-curve.
        for (j, vj) in vs.iter().enumerate() {
            if cross_at(&x, 0, j)?.r * vj.length > tol.cross {
                let u0 = track(&mut us, 0)?.id;
                return refuse(NetworkSurfaceRefusal::MustStartOn { v: vj.id, u: u0 });
            }
        }
        vec![0.0]
    };
    // Likewise with curves both ways, where every u-curve ends at one point and no v-curve
    // crosses them there: two curves that meet at one end and a curve across their other ends
    // (solidcraft#17053). The side there is that point, as in a loft. Only one v-curve leaves
    // an end uncrossed: two or more cross at both ends, and one crossing at an end is placed
    // at it exactly ([`network_params`]).
    if !closed && nu >= 2 && nv >= 1 && points(&us) == 0 && points(&vs) == 0 {
        for (slot, e) in meet.iter_mut().zip([0.0, 1.0]) {
            if !ubar.contains(&e) {
                let ends: Vec<Vec3> = us.iter_mut().map(|t| t.point(e)).collect::<Step<_>>()?;
                *slot = common_end(&ends, tol.cross)?;
            }
        }
    }

    // A point is placed evenly: its crossings sit at the network parameters themselves.
    for (i, row) in x.iter_mut().enumerate() {
        for (j, c) in row.iter_mut().enumerate() {
            if us.get(i).is_some_and(|t| t.point) {
                c.s = ubar.get(j).copied().unwrap_or(c.s);
            }
            if vs.get(j).is_some_and(|t| t.point) {
                c.r = vbar.get(i).copied().unwrap_or(c.r);
            }
        }
    }

    let ends = |ts: &[Track]| Some([ts.first()?.id, ts.last()?.id]);
    let Some(u_ends) = ends(&us) else {
        return refuse(NetworkSurfaceRefusal::TooFewCurves);
    };
    // One open v-curve is a side only where it crosses the u-curves at their ends (its network
    // parameter is then that end exactly, [`network_params`]); crossing them partway, it lies
    // inside the surface.
    let inside = !closed && nv == 1 && ubar.first().is_some_and(|x| *x > 0.0 && *x < 1.0);
    let v_ends = ends(&vs)
        .filter(|_| !inside)
        .map(|[first, last]| [first, if closed { first } else { last }]);
    let sides = NetworkSides {
        closed,
        u_ends,
        v_ends,
    };
    let network = Network {
        x,
        ubar,
        vbar,
        nu,
        nv,
        size,
        end_order,
        end_order_v,
        both,
        meet,
        closed,
    };
    let mut made = construct(k, &mut us, &mut vs, &network, tol)?;
    if closed {
        // The seam: the clamped net's first and last columns are the surface at 0 and 1, the
        // same curve to rounding by the periodic fits; one curve exactly, so that the face's
        // seam edge is one edge.
        if let Some(first) = made.net.first().cloned() {
            if let Some(last) = made.net.last_mut() {
                *last = first;
            }
        }
    }
    if made.checks.is_empty() {
        return Ok((surface(&made.su, &made.sv, &made.net)?, sides));
    }
    let mut at_one = || at_strength_one(k, &mut us, &mut vs, &network, tol);
    check_folds(k, &made, &mut at_one, extra)?;
    Ok((surface(&made.su, &made.sv, &made.net)?, sides))
}

/// What [`build`] finds before the strengths enter: the crossings, the network parameters, the
/// counts, the network's size, the derivative orders at the ends of each family, and whether
/// conditions sit on both.
struct Network {
    x: Vec<Vec<Crossing>>,
    ubar: Vec<f64>,
    vbar: Vec<f64>,
    nu: usize,
    nv: usize,
    size: f64,
    end_order: [usize; 2],
    end_order_v: [usize; 2],
    both: bool,
    /// In a loft of curves in one direction, the point every curve ends at (within the
    /// crossing tolerance, as [`build`] finds them to meet), at their start and at their end:
    /// the collapsed side of a three-sided patch, the first curve's end standing for it.
    /// With curves in both directions, the same where every u-curve ends at one point and no
    /// v-curve crosses them there. `None` where the curves' ends are apart.
    meet: [Option<Vec3>; 2],
    /// The u-curves are closed (rings): the surface is periodic in u, its seam on the first
    /// v-curve (at `ū = 0`, and round again at 1) or, with no v-curves, at the start of the
    /// first ring and the nearest points of the others ([`seams`]).
    closed: bool,
}

/// The surface [`construct`] makes, before the fold check: its spaces and net, and the
/// conditioned ends whose strength is above 1.
pub struct Made {
    su: Space,
    sv: Space,
    net: Vec<Vec<Vec3>>,
    checks: Vec<FoldCheck>,
}

/// [`construct`] with every tangent strength set to 1, then put back: the surface the fold
/// check compares with ([`check_folds`]).
fn at_strength_one<'a>(
    kernel: &Kernel,
    us: &mut [Track<'a>],
    vs: &mut [Track<'a>],
    network: &Network,
    tol: Tolerances,
) -> Step<Made> {
    let mut given = Vec::new();
    for t in us.iter_mut().chain(vs.iter_mut()) {
        if let Some(c) = t.condition.as_mut() {
            given.push(c.strength);
            c.strength = 1.0;
        }
    }
    let made = construct(kernel, us, vs, network, tol);
    let mut given = given.into_iter();
    for t in us.iter_mut().chain(vs.iter_mut()) {
        if let Some(c) = t.condition.as_mut() {
            c.strength = given.next().unwrap_or(1.0);
        }
    }
    made
}

/// The strength-dependent part of [`build`]: the placements, the operators, the conditions'
/// fields, the fits and the sum, as a net with its spaces.
#[allow(clippy::too_many_lines)] // one construction, kept in the shape it was moved in
fn construct<'a>(
    kernel: &Kernel,
    mut us: &mut [Track<'a>],
    mut vs: &mut [Track<'a>],
    network: &Network,
    tol: Tolerances,
) -> Step<Made> {
    let Network {
        x,
        ubar,
        vbar,
        nu,
        nv,
        size,
        end_order,
        end_order_v,
        both,
        meet,
        closed: _,
    } = network;
    let (nu, nv, size, end_order, end_order_v, both) =
        (*nu, *nv, *size, *end_order, *end_order_v, *both);
    // Placements: each curve through its crossings at the network parameters, its speed where
    // it ends on a conditioned curve of the other direction scaled by that curve's tangent
    // strength. Conditions sit only on first and last curves: a curve's first node is its
    // crossing with the first curve across (network parameter 0), its last node its crossing
    // with the last one (1) where there are two or more ([`place_nodes`]).
    let ends_on = |ts: &[Track]| {
        let n = ts.len();
        [
            ts.first().map_or(1.0, Track::strength),
            if n >= 2 {
                ts.last().map_or(1.0, Track::strength)
            } else {
                1.0
            },
        ]
    };
    let (ends_u, ends_v) = (ends_on(vs), ends_on(us));
    let mut up = Vec::new();
    let periodic = network.closed;
    for (i, t) in us.iter_mut().enumerate() {
        let mut cross: Vec<(f64, f64, Vec3)> = (0..nv)
            .map(|j| {
                let c = cross_at(x, i, j)?;
                Ok((param(ubar, j)?, c.s, c.at))
            })
            .collect::<Step<_>>()?;
        // round a ring and back to its seam
        let count = match cross.first() {
            Some(&(_, _, at)) if periodic => {
                cross.push((1.0, 1.0, at));
                nv + 1
            }
            _ => nv,
        };
        let nodes = place_nodes(&cross, count);
        up.push(placement(t, &nodes, &cross, ends_u, periodic)?);
    }
    let mut vp = Vec::new();
    for (j, t) in vs.iter_mut().enumerate() {
        let cross: Vec<(f64, f64, Vec3)> = (0..nu)
            .map(|i| {
                let c = cross_at(x, i, j)?;
                Ok((param(vbar, i)?, c.r, c.at))
            })
            .collect::<Step<_>>()?;
        let nodes = place_nodes(&cross, nu);
        vp.push(placement(t, &nodes, &cross, ends_v, false)?);
    }

    // The operators across: Π_v over the u-curves and Π_u over the v-curves, each with the end
    // conditions of the curves it interpolates; and the plain ones (values at the crossings only)
    // the corrections are interpolated with. With conditions on the u-curves only, Π_u is plain.
    let across_v = Across::new(vbar, end_order)?;
    // Round rings, both periodic: the v-curves carry no conditions there.
    let across_u = match nv {
        0 => None,
        _ if periodic => Some(Across::periodic(ubar)?),
        _ => Some(Across::new(ubar, end_order_v)?),
    };
    let plain_u = match nv {
        0 => None,
        _ if periodic => Some(Across::periodic(ubar)?),
        _ => Some(Across::new(ubar, [0, 0])?),
    };
    let plain_v = if end_order_v == [0, 0] {
        None
    } else {
        Some(Across::new(vbar, [0, 0])?)
    };
    // A corner where conditioned curves of both directions meet needs one tangent plane for the
    // two faces (#23840). It is checked before the crossing curves are checked against each
    // face, which would otherwise name one of the two curves as leaving the other's face.
    for (eu, &ou) in end_order.iter().enumerate() {
        for (ev, &ov) in end_order_v.iter().enumerate() {
            if ou == 0 || ov == 0 {
                continue;
            }
            let i = if eu == 0 { 0 } else { nu.saturating_sub(1) };
            let j = if ev == 0 { 0 } else { nv.saturating_sub(1) };
            let fu = end_frame(us, &up, i, param(ubar, j)?)?;
            let fv = end_frame(vs, &vp, j, param(vbar, i)?)?;
            // the angle between the two tangent planes, whichever way each normal points
            let sin = fu.n.cross(fv.n).length().clamp(0.0, 1.0);
            if sin > det::sin(TANGENT_TOL) {
                return refuse(NetworkSurfaceRefusal::CreasedCorner {
                    u: track(us, i)?.id,
                    v: track(vs, j)?.id,
                    degrees: det::asin(sin).to_degrees(),
                });
            }
        }
    }

    // Cross-boundary conditions: for each conditioned end, the frame along it, the natural
    // derivatives, and the corrections that make them agree with the crossing curves.
    let ends = end_conditions(
        us,
        &up,
        vbar,
        vs,
        &vp,
        ubar,
        end_order,
        size,
        plain_u.as_ref(),
    )?;
    let ends_v = if end_order_v == [0, 0] {
        vec![None, None]
    } else {
        end_conditions(
            vs,
            &vp,
            ubar,
            us,
            &up,
            vbar,
            end_order_v,
            size,
            plain_v.as_ref(),
        )?
    };

    // The v-direction fields at each u-curve's crossing: the end derivatives of its fit.
    let mut cross_ders_v: Vec<[Vec3; 2]> = vec![[Vec3::ZERO; 2]; nu];
    for cond in ends_v.iter().flatten() {
        for (i, cd) in cross_ders_v.iter_mut().enumerate() {
            let (d1, _) = cond.derivatives(vs, &vp, plain_v.as_ref(), param(vbar, i)?)?;
            if let Some(slot) = cd.get_mut(cond.end) {
                *slot = d1;
            }
        }
    }
    // The fitting tolerance of each field (first cross derivative): 1e-4 of its size; and per
    // conditioned end of each family, for the fold check.
    let mut field_tols: Vec<f64> = Vec::new();
    let (mut tol_u, mut tol_v) = ([0.0f64; 2], [0.0f64; 2]);
    // How each curve leans out of the faces of the conditioned curves it crosses, at its ends.
    let (u_ids, v_ids): (Vec<CurveId>, Vec<CurveId>) = (
        us.iter().map(|t| t.id).collect(),
        vs.iter().map(|t| t.id).collect(),
    );
    let leans = |ends: &[Option<EndCondition>], ids: &[CurveId], k: usize| {
        [0, 1].map(|e| {
            let c = ends.get(e)?.as_ref()?;
            let &(slope, degrees) = c.lean.get(k)?;
            Some(Lean {
                boundary: *ids.get(c.curve)?,
                slope,
                degrees,
                strength: c.strength,
            })
        })
    };

    // Fit the u-direction: the u-curves, then each condition's first and second derivatives.
    // The fields take no derivative at their ends: at a corner the surface's twist is not theirs.
    let mut base_u: Vec<f64> = vec![0.0, 1.0];
    base_u.extend(ubar.iter().copied());
    if let Some(au) = &across_u {
        base_u.extend(au.knots());
    }
    if let Some(au) = &plain_u {
        base_u.extend(au.knots());
    }
    let u_joints = joint_breaks(us, &up, tol.cross);
    base_u.extend(u_joints.iter().flatten());
    let base_u = sorted_breaks(base_u);
    let (u_space, u_ctrl) = {
        let us_cell = std::cell::RefCell::new(&mut us);
        let up_ref = &up;
        let mut targets: Vec<Target> = Vec::new();
        for i in 0..nu {
            let (cid, joint) = {
                let tracks = borrowed(&us_cell)?;
                let t = tracks.get(i).ok_or_else(|| internal("a curve index"))?;
                (t.id, t.joint)
            };
            let cell = &us_cell;
            let cd = cross_ders_v.get(i).copied().unwrap_or([Vec3::ZERO; 2]);
            // the v-direction field where a conditioned v-curve ends this curve
            let ders = [0, 1].map(|e| {
                if end_order_v.get(e).copied().unwrap_or(0) >= 1 {
                    cd.get(e).copied().into_iter().collect()
                } else {
                    Vec::new()
                }
            });
            targets.push(Target {
                what: Fitted::Curve(cid),
                value: Box::new(move |t| {
                    let mut tracks = borrowed(cell)?;
                    let place = up_ref.get(i).ok_or_else(|| internal("a placement index"))?;
                    place.point(track(&mut tracks, i)?, t)
                }),
                ders,
                tol: tol.fit,
                joint,
                joints: u_joints.get(i).cloned().unwrap_or_default(),
                lean: leans(&ends_v, &v_ids, i),
            });
        }
        for cond in ends.iter().flatten() {
            let cid = borrowed(&us_cell)?
                .get(cond.curve)
                .map(|t| t.id)
                .ok_or_else(|| internal("a curve index"))?;
            let scale = cond.scale(&mut borrowed(&us_cell)?, up_ref, plain_u.as_ref())?;
            for order in 1..=cond.order {
                let cell = &us_cell;
                let au = plain_u.as_ref();
                let tolerance = scale.get(order - 1).copied().unwrap_or(1e-9) * 1e-4;
                if order == 1 {
                    field_tols.push(tolerance);
                    if let Some(slot) = tol_u.get_mut(cond.end) {
                        *slot = tolerance;
                    }
                }
                targets.push(Target {
                    what: Fitted::CrossTangent(cid),
                    value: Box::new(move |t| {
                        let mut tracks = borrowed(cell)?;
                        let (d1, d2) = cond.derivatives(&mut tracks, up_ref, au, t)?;
                        Ok(if order == 1 { d1 } else { d2 })
                    }),
                    ders: [Vec::new(), Vec::new()],
                    tol: tolerance,
                    joint: None,
                    joints: u_joints.get(cond.curve).cloned().unwrap_or_default(),
                    lean: [None, None],
                });
            }
        }
        fit_direction(kernel, &base_u, end_order_v, &mut targets, periodic)?
    };
    // Which fitted function is which: the u-curves, then per conditioned end its derivatives.
    let mut der_index: [[Option<usize>; 2]; 2] = [[None; 2]; 2];
    let mut next = nu;
    for cond in ends.iter().flatten() {
        for order in 1..=cond.order {
            if let Some(slot) = der_index
                .get_mut(cond.end)
                .and_then(|e| e.get_mut(order - 1))
            {
                *slot = Some(next);
            }
            next += 1;
        }
    }
    // The derivative data at each crossing of a conditioned boundary, exactly as the fitted
    // functions take them there.
    let mut cross_ders: Vec<[[Vec3; 2]; 2]> = vec![[[Vec3::ZERO; 2]; 2]; nv];
    for cond in ends.iter().flatten() {
        for (j, cd) in cross_ders.iter_mut().enumerate() {
            let (d1, d2) = cond.derivatives(us, &up, plain_u.as_ref(), param(ubar, j)?)?;
            if let Some(slot) = cd.get_mut(cond.end) {
                *slot = [d1, d2];
            }
        }
    }
    // The u-conditions whose strength is above 1, for the fold check on the built surface.
    let mut folds: Vec<FoldCheck> = Vec::new();
    for cond in ends.iter().flatten().filter(|c| c.strength > 1.0) {
        folds.push(FoldCheck {
            curve: track(us, cond.curve)?.id,
            strength: cond.strength,
            along_u: true,
            end: cond.end,
            tol: tol_u.get(cond.end).copied().unwrap_or(0.0),
        });
    }
    let nu_ctrl = u_space.count();
    let v_op_space = across_v.space().clone();
    let Some(across_u) = across_u else {
        // Curves in one direction only: the skinned surface.
        let mut pu = skinned(&across_v, &u_ctrl, &der_index, &[None, None], nu_ctrl)?;
        // Where every curve ends at one point the patch has three sides, and the side there
        // is that point: stored once, in every row. Each curve is fitted from its own end,
        // and two curves that end in one point, computed apart, end a rounding apart (one
        // sketch point read through two sketch planes: 9e-13 on a body 7000 long,
        // solidcraft#24714). Left so, the net has a fourth side of that length whose
        // direction is the rounding's: the surface turns through an angle along it, its
        // normal there is not the patch's, and no offset of the face is regular, while the
        // face over it has one vertex there. The curves' ends are within the crossing
        // tolerance of the point, as `build` found them to meet; what the surface leaves
        // each curve by is for the caller's bound of the curve from the surface, as the fit's is.
        collapse_sides(&mut pu, meet);
        return Ok(Made {
            su: u_space,
            sv: v_op_space,
            net: pu,
            checks: folds,
        });
    };

    // Fit the v-direction: the v-curves, with the conditioned ends' derivatives.
    let mut base_v: Vec<f64> = vec![0.0, 1.0];
    base_v.extend(vbar.iter().copied());
    base_v.extend(across_v.knots());
    if let Some(av) = &plain_v {
        base_v.extend(av.knots());
    }
    let v_joints = joint_breaks(vs, &vp, tol.cross);
    base_v.extend(v_joints.iter().flatten());
    let base_v = sorted_breaks(base_v);
    let (v_space, v_ctrl) = {
        let vs_cell = std::cell::RefCell::new(&mut vs);
        let vp_ref = &vp;
        let mut targets: Vec<Target> = Vec::new();
        for (j, cd) in cross_ders.iter().enumerate() {
            let (cid, joint) = {
                let tracks = borrowed(&vs_cell)?;
                let t = tracks.get(j).ok_or_else(|| internal("a curve index"))?;
                (t.id, t.joint)
            };
            let cell = &vs_cell;
            let take = |e: usize| -> Vec<Vec3> {
                let n = end_order.get(e).copied().unwrap_or(0);
                cd.get(e)
                    .map(|d| d.iter().take(n).copied().collect())
                    .unwrap_or_default()
            };
            let ders = [take(0), take(1)];
            targets.push(Target {
                what: Fitted::Curve(cid),
                value: Box::new(move |t| {
                    let mut tracks = borrowed(cell)?;
                    let place = vp_ref.get(j).ok_or_else(|| internal("a placement index"))?;
                    place.point(track(&mut tracks, j)?, t)
                }),
                ders,
                tol: tol.fit,
                joint,
                joints: v_joints.get(j).cloned().unwrap_or_default(),
                lean: leans(&ends, &u_ids, j),
            });
        }
        for cond in ends_v.iter().flatten() {
            let cid = borrowed(&vs_cell)?
                .get(cond.curve)
                .map(|t| t.id)
                .ok_or_else(|| internal("a curve index"))?;
            let scale = cond.scale(&mut borrowed(&vs_cell)?, vp_ref, plain_v.as_ref())?;
            let cell = &vs_cell;
            let av = plain_v.as_ref();
            let tolerance = scale.first().copied().unwrap_or(1e-9) * 1e-4;
            field_tols.push(tolerance);
            if let Some(slot) = tol_v.get_mut(cond.end) {
                *slot = tolerance;
            }
            targets.push(Target {
                what: Fitted::CrossTangent(cid),
                value: Box::new(move |t| {
                    let mut tracks = borrowed(cell)?;
                    cond.derivatives(&mut tracks, vp_ref, av, t).map(|d| d.0)
                }),
                ders: [Vec::new(), Vec::new()],
                tol: tolerance,
                joint: None,
                joints: v_joints.get(cond.curve).cloned().unwrap_or_default(),
                lean: [None, None],
            });
        }
        fit_direction(kernel, &base_v, end_order, &mut targets, false)?
    };
    // Which fitted function is which: the v-curves, then per conditioned end its field.
    let mut der_index_v: [Option<usize>; 2] = [None; 2];
    for (k, cond) in ends_v.iter().flatten().enumerate() {
        if let Some(slot) = der_index_v.get_mut(cond.end) {
            *slot = Some(nv + k);
        }
    }
    for cond in ends_v.iter().flatten().filter(|c| c.strength > 1.0) {
        folds.push(FoldCheck {
            curve: track(vs, cond.curve)?.id,
            strength: cond.strength,
            along_u: false,
            end: cond.end,
            tol: tol_v.get(cond.end).copied().unwrap_or(0.0),
        });
    }
    // The twist at each corner where conditioned curves of both directions meet
    // (`twist[eu][ev]`, #23840): the mean of the two fitted fields' derivatives there, exact from
    // their splines. The weights add to 1 ([`Weighted`]), so the twist cancels from the surface
    // and any value gives the same surface up to the fit. The mean is chosen because it makes
    // each residual's slope at the corner half the faces' disagreement, not all of it on one
    // side: that halves the misfit the corner cell holds and so doubles the cell
    // ([`fit_weighted`]).
    let mut twist = [[Vec3::ZERO; 2]; 2];
    if both {
        for cu in ends.iter().flatten() {
            for cv in ends_v.iter().flatten() {
                let fu = der_index
                    .get(cu.end)
                    .and_then(|e| e.first())
                    .copied()
                    .flatten()
                    .and_then(|k| u_ctrl.get(k))
                    .ok_or_else(|| internal("a u-field"))?;
                let fv = der_index_v
                    .get(cv.end)
                    .copied()
                    .flatten()
                    .and_then(|k| v_ctrl.get(k))
                    .ok_or_else(|| internal("a v-field"))?;
                let du = u_space.eval(fu, cv.end as f64, 1)?;
                let dv = v_space.eval(fv, cu.end as f64, 1)?;
                if let Some(slot) = twist.get_mut(cu.end).and_then(|r| r.get_mut(cv.end)) {
                    *slot = (du + dv) * 0.5;
                }
            }
        }
    }
    let twist_at = |eu: usize, ev: usize| {
        twist
            .get(eu)
            .and_then(|r| r.get(ev))
            .copied()
            .unwrap_or(Vec3::ZERO)
    };
    // With conditions both ways, each u-field's coarse part: its values at the crossings and the
    // corners' twists (Π_u of those data), in the u-direction's space.
    let mut coarse_u: [Option<Vec<Vec3>>; 2] = [None, None];
    if both {
        for cond in ends.iter().flatten() {
            let c = across_u.fit(|d| match d {
                Datum::Curve(j) => cross_ders
                    .get(j)
                    .and_then(|cd| cd.get(cond.end))
                    .map(|e| e[0])
                    .ok_or_else(|| internal("a crossing")),
                Datum::Der { end, order: 1 } => Ok(twist_at(cond.end, end)),
                _ => Ok(Vec3::ZERO),
            })?;
            if let Some(slot) = coarse_u.get_mut(cond.end) {
                *slot = Some(embed(across_u.space(), &c, &u_space)?);
            }
        }
    }
    let pu = skinned(&across_v, &u_ctrl, &der_index, &coarse_u, nu_ctrl)?;
    // Each v-field's coarse part across v (Π_v of its values at the u-curves and the corners'
    // twists): P_uv's data along that end, and with conditions both ways the field P_v carries
    // (in the v-direction's space).
    let mut cols_v: [Option<Vec<Vec3>>; 2] = [None, None];
    let mut coarse_v: [Option<Vec<Vec3>>; 2] = [None, None];
    for cond in ends_v.iter().flatten() {
        let col = across_v.fit(|d| match d {
            Datum::Curve(i) => Ok(cross_ders_v
                .get(i)
                .and_then(|cd| cd.get(cond.end))
                .copied()
                .unwrap_or(Vec3::ZERO)),
            Datum::Der { end, order: 1 } => Ok(twist_at(end, cond.end)),
            _ => Ok(Vec3::ZERO),
        })?;
        if both {
            if let Some(slot) = coarse_v.get_mut(cond.end) {
                *slot = Some(embed(&v_op_space, &col, &v_space)?);
            }
        }
        if let Some(slot) = cols_v.get_mut(cond.end) {
            *slot = Some(col);
        }
    }
    let nv_ctrl = v_space.count();
    // P_v: across u, row by row of the v-direction control points.
    let mut pv_rows: Vec<Vec<Vec3>> = Vec::new();
    for b in 0..nv_ctrl {
        pv_rows.push(across_u.fit(|d| {
            match d {
                Datum::Curve(j) => v_ctrl
                    .get(j)
                    .and_then(|c| c.get(b))
                    .copied()
                    .ok_or_else(|| internal("a v-curve")),
                Datum::Der { end, order: 1 } => {
                    if let Some(c) = coarse_v.get(end).and_then(Option::as_ref) {
                        return Ok(c.get(b).copied().unwrap_or(Vec3::ZERO));
                    }
                    Ok(der_index_v
                        .get(end)
                        .copied()
                        .flatten()
                        .and_then(|k| v_ctrl.get(k))
                        .and_then(|c| c.get(b))
                        .copied()
                        .unwrap_or(Vec3::ZERO))
                }
                _ => Ok(Vec3::ZERO),
            }
        })?);
    }
    // P_uv: the crossing points (and cross derivatives) across v, then across u.
    let mut cols: Vec<Vec<Vec3>> = Vec::new();
    for (j, cd) in cross_ders.iter().enumerate() {
        cols.push(across_v.fit(|d| {
            match d {
                Datum::Curve(i) => cross_at(x, i, j).map(|c| c.at),
                Datum::Der { end, order } => Ok(cd
                    .get(end)
                    .and_then(|e| e.get(order.wrapping_sub(1)))
                    .copied()
                    .unwrap_or(Vec3::ZERO)),
                Datum::Zero => Ok(Vec3::ZERO),
            }
        })?);
    }
    let nvop = v_op_space.count();
    let mut puv_rows: Vec<Vec<Vec3>> = Vec::new();
    for b in 0..nvop {
        puv_rows.push(across_u.fit(|d| {
            match d {
                Datum::Curve(j) => cols
                    .get(j)
                    .and_then(|c| c.get(b))
                    .copied()
                    .ok_or_else(|| internal("a crossing")),
                Datum::Der { end, order: 1 } => Ok(cols_v
                    .get(end)
                    .and_then(Option::as_ref)
                    .and_then(|c| c.get(b))
                    .copied()
                    .unwrap_or(Vec3::ZERO)),
                _ => Ok(Vec3::ZERO),
            }
        })?);
    }
    // Into the common space KU × KV and summed.
    let u_op_space = across_u.space().clone();
    let pu_full: Vec<Vec<Vec3>> = pu
        .iter()
        .map(|col| embed(&v_op_space, col, &v_space))
        .collect::<Result<_>>()?;
    let pv_cols = transpose(
        &pv_rows
            .iter()
            .map(|row| embed(&u_op_space, row, &u_space))
            .collect::<Result<Vec<_>>>()?,
    );
    let puv_rows_u: Vec<Vec<Vec3>> = puv_rows
        .iter()
        .map(|row| embed(&u_op_space, row, &u_space))
        .collect::<Result<_>>()?;
    let puv_cols: Vec<Vec<Vec3>> = transpose(&puv_rows_u)
        .iter()
        .map(|col| embed(&v_op_space, col, &v_space))
        .collect::<Result<_>>()?;
    let mut net = Vec::new();
    for a in 0..nu_ctrl {
        let col: Vec<Vec3> = (0..nv_ctrl)
            .map(|b| {
                let get = |m: &Vec<Vec<Vec3>>| {
                    m.get(a)
                        .and_then(|c| c.get(b))
                        .copied()
                        .unwrap_or(Vec3::ZERO)
                };
                get(&pu_full) + get(&pv_cols) - get(&puv_cols)
            })
            .collect();
        net.push(col);
    }
    // A side where every u-curve ends at one point is that point, as in a loft above.
    collapse_sides(&mut net, meet);
    if !both {
        return Ok(Made {
            su: u_space,
            sv: v_space,
            net,
            checks: folds,
        });
    }

    // Conditions both ways (#23840): `net` is the coarse Boolean sum C. Each field's residual
    // over its coarse part is added with Gregory's weight ([`Weighted`]).
    let flag = |order: [usize; 2]| [order[0] >= 1, order[1] >= 1];
    let mut terms: Vec<Weighted> = Vec::new();
    let mut rho_u: [Option<Vec<Vec3>>; 2] = [None, None];
    let mut rho_v: [Option<Vec<Vec3>>; 2] = [None, None];
    for cond in ends.iter().flatten() {
        let field = der_index
            .get(cond.end)
            .and_then(|e| e.first())
            .copied()
            .flatten()
            .and_then(|k| u_ctrl.get(k))
            .ok_or_else(|| internal("a u-field"))?;
        let coarse = coarse_u
            .get(cond.end)
            .and_then(Option::as_ref)
            .ok_or_else(|| internal("a coarse u-field"))?;
        let rho: Vec<Vec3> = field.iter().zip(coarse).map(|(f, c)| *f - *c).collect();
        let datum = Datum::Der {
            end: cond.end,
            order: 1,
        };
        let beta = across_v.fit(|d| Ok(if d == datum { 1.0 } else { 0.0 }))?;
        terms.push(Weighted {
            along_u: true,
            beta_space: v_op_space.clone(),
            beta,
            rho_space: u_space.clone(),
            rho: rho.clone(),
            family: flag(end_order),
            crossing: flag(end_order_v),
        });
        if let Some(slot) = rho_u.get_mut(cond.end) {
            *slot = Some(rho);
        }
    }
    for cond in ends_v.iter().flatten() {
        let field = der_index_v
            .get(cond.end)
            .copied()
            .flatten()
            .and_then(|k| v_ctrl.get(k))
            .ok_or_else(|| internal("a v-field"))?;
        let coarse = coarse_v
            .get(cond.end)
            .and_then(Option::as_ref)
            .ok_or_else(|| internal("a coarse v-field"))?;
        let rho: Vec<Vec3> = field.iter().zip(coarse).map(|(f, c)| *f - *c).collect();
        let datum = Datum::Der {
            end: cond.end,
            order: 1,
        };
        let beta = across_u.fit(|d| Ok(if d == datum { 1.0 } else { 0.0 }))?;
        terms.push(Weighted {
            along_u: false,
            beta_space: u_op_space.clone(),
            beta,
            rho_space: v_space.clone(),
            rho: rho.clone(),
            family: flag(end_order_v),
            crossing: flag(end_order),
        });
        if let Some(slot) = rho_v.get_mut(cond.end) {
            *slot = Some(rho);
        }
    }
    // The corners, each with the size of its smallest cell: along each edge the fit's cross
    // derivative is off by at most CORNER_PEAK |ρ'| ε ([`fit_weighted`]), with ρ' the other
    // field's residual slope at the corner, kept within the fields' tolerance.
    let tol_der = field_tols.iter().copied().fold(f64::INFINITY, f64::min);
    let mut corners: Vec<Corner> = Vec::new();
    for cu in ends.iter().flatten() {
        for cv in ends_v.iter().flatten() {
            let at = [cv.end as f64, cu.end as f64];
            let slope = |rho: &[Option<Vec<Vec3>>; 2], end: usize, space: &Space, x: f64| {
                rho.get(end)
                    .and_then(Option::as_ref)
                    .map_or(Ok(0.0), |r| space.eval(r, x, 1).map(Vec3::length))
            };
            let steep = slope(&rho_u, cu.end, &u_space, at[0])?
                .max(slope(&rho_v, cv.end, &v_space, at[1])?);
            corners.push(Corner {
                u: track(us, cu.curve)?.id,
                v: track(vs, cv.curve)?.id,
                at,
                cell: if gt(steep, 0.0) {
                    tol_der / (CORNER_PEAK * steep)
                } else {
                    f64::INFINITY
                },
            });
        }
    }
    let (fu, fv, weighted) = fit_weighted(&terms, &corners, &u_space, &v_space, tol.fit, tol_der)?;
    let mut net = embed_net(&net, &u_space, &v_space, &fu, &fv)?;
    for (col, add) in net.iter_mut().zip(&weighted) {
        for (p, w) in col.iter_mut().zip(add) {
            *p += *w;
        }
    }
    collapse_sides(&mut net, meet);
    Ok(Made {
        su: fu,
        sv: fv,
        net,
        checks: folds,
    })
}

/// The point the curves' `ends` (at one end of each) meet at, within `tol` of the first one:
/// the side there of a three-sided patch ([`Network::meet`]); none if one ends apart.
fn common_end(ends: &[Vec3], tol: f64) -> Step<Option<Vec3>> {
    let Some(&first) = ends.first() else {
        return Ok(None);
    };
    let mut all_meet = true;
    for p in ends {
        all_meet &= point_distance(*p, first)?.value <= tol;
    }
    Ok(all_meet.then_some(first))
}

/// The first and last columns of `net` (along u) each made the one point `meet` gives for
/// that end, where it gives one ([`Network::meet`]).
fn collapse_sides(net: &mut [Vec<Vec3>], meet: &[Option<Vec3>; 2]) {
    for (end, point) in meet.iter().enumerate() {
        let column = if end == 0 {
            net.first_mut()
        } else {
            net.last_mut()
        };
        if let (Some(point), Some(column)) = (point, column) {
            for c in column.iter_mut() {
                *c = *point;
            }
        }
    }
}

/// `P_u`: across v, column by column of the `count` u-direction control points. A field's data
/// is its coarse part where it has one (conditions both ways, #23840), else its fit.
fn skinned(
    across_v: &Across,
    u_ctrl: &[Vec<Vec3>],
    der_index: &[[Option<usize>; 2]; 2],
    coarse_u: &[Option<Vec<Vec3>>; 2],
    count: usize,
) -> Step<Vec<Vec<Vec3>>> {
    let u_fn = |d: Datum, a: usize| -> Step<Vec3> {
        if let Datum::Der { end, order: 1 } = d {
            if let Some(c) = coarse_u.get(end).and_then(Option::as_ref) {
                return Ok(c.get(a).copied().unwrap_or(Vec3::ZERO));
            }
        }
        let k = match d {
            Datum::Curve(i) => Some(i),
            Datum::Der { end, order } => der_index
                .get(end)
                .and_then(|e| e.get(order.wrapping_sub(1)))
                .copied()
                .flatten(),
            Datum::Zero => None,
        };
        Ok(k.and_then(|k| u_ctrl.get(k))
            .and_then(|c| c.get(a))
            .copied()
            .unwrap_or(Vec3::ZERO))
    };
    (0..count).map(|a| across_v.fit(|d| u_fn(d, a))).collect()
}

/// The conditioned ends of the curves `ts` (placed by `tp`, at `own` across them), crossed by
/// the curves `os` (placed by `op`, at `along` on each curve of `ts`): at each, the face's frame,
/// the crossing curves' derivatives checked against it, and the corrections that make the
/// natural derivatives agree with them, interpolated by `plain` (values at `along` only).
#[allow(clippy::too_many_arguments)]
fn end_conditions(
    ts: &mut [Track],
    tp: &[Placement],
    own: &[f64],
    os: &mut [Track],
    op: &[Placement],
    along: &[f64],
    order: [usize; 2],
    size: f64,
    plain: Option<&Across>,
) -> Step<Vec<Option<EndCondition>>> {
    // Cross-boundary conditions: for each conditioned end, the frame along it, the natural
    // derivatives, and the corrections that make them agree with the v-curves at the crossings.
    let (nu, nv) = (ts.len(), os.len());
    let mut ends: Vec<Option<EndCondition>> = vec![None, None];
    for (end, &order) in order.iter().enumerate() {
        if order == 0 {
            continue;
        }
        let i = if end == 0 { 0 } else { nu - 1 };
        let mut cond = EndCondition {
            end,
            curve: i,
            order,
            strength: track(ts, i)?.strength(),
            neighbour: None,
            at: Vec::new(),
            corr: [None, None, None, None],
            lean: Vec::new(),
        };
        if nu >= 2 {
            let k = if end == 0 { 1 } else { nu - 2 };
            cond.neighbour = Some((k, (param(own, k)? - param(own, i)?).abs()));
        }
        let ul = track(ts, i)?.id;
        let continuity = track(ts, i)?.continuity();
        // The v-curves where they meet this boundary: their derivatives, checked against the face.
        let mut values: Vec<[f64; 4]> = Vec::new();
        for j in 0..nv {
            let xj = param(along, j)?;
            let frame = end_frame(ts, tp, i, xj)?;
            let vt = track(os, j)?;
            let vl = vt.id;
            let place = op.get(j).ok_or_else(|| internal("a placement index"))?;
            let (d1, d2) = place.ders(vt, param(own, i)?)?;
            let len = d1.length();
            if !gt(len, 0.0) {
                return refuse(NetworkSurfaceRefusal::NoDirection { v: vl, u: ul });
            }
            let lean = d1.dot(frame.n).abs();
            let degrees = det::asin((lean / len).clamp(0.0, 1.0)).to_degrees();
            if lean > det::sin(TANGENT_TOL) * len {
                return refuse(NetworkSurfaceRefusal::LeavesFace {
                    v: vl,
                    u: ul,
                    continuity,
                    degrees,
                });
            }
            let a = d1.dot(frame.b);
            let outward = if end == 0 { a } else { -a };
            if outward <= det::sin(TANGENT_TOL) * len {
                return refuse(NetworkSurfaceRefusal::TurnsBack { v: vl, u: ul });
            }
            let c = d1.dot(frame.t);
            let (mut kb, mut kt) = (0.0, 0.0);
            if order >= 2 {
                let tproj = frame.b * a + frame.t * c;
                let want = frame.second(a, c) / tproj.length_squared();
                // the curve read on its strength-1 placement (the same at strength 1)
                let (e1, e2) = place.ders_at_one(vt, param(own, i)?)?;
                let got = e2.dot(frame.n) / e1.length_squared();
                let scale = want.abs().max(1.0 / size.max(1e-9));
                if (got - want).abs() > CURVATURE_TOL * scale {
                    return refuse(NetworkSurfaceRefusal::CurvatureOff {
                        v: vl,
                        u: ul,
                        got,
                        want,
                    });
                }
                kb = d2.dot(frame.b);
                kt = d2.dot(frame.t);
            }
            values.push([a, c, kb, kt]);
            cond.lean.push((lean, degrees));
        }
        cond.at = values;
        if let Some(slot) = ends.get_mut(end) {
            *slot = Some(cond);
        }
    }
    // Corrections: Π_u through (crossing value − natural value), so each function hits the
    // v-curves' own derivatives at the crossings.
    if let Some(au) = plain {
        for slot in &mut ends {
            let Some(mut cond) = slot.take() else {
                continue;
            };
            let mut diffs: [Vec<f64>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
            for (&xj, at) in along.iter().zip(&cond.at) {
                let frame = end_frame(ts, tp, cond.curve, xj)?;
                let natural = cond.natural(ts, tp, &frame, xj)?;
                for ((d, a), n) in diffs.iter_mut().zip(at).zip(natural) {
                    d.push(a - n);
                }
            }
            for (k, d) in diffs.iter().enumerate() {
                let ctrl = au.fit(|datum| match datum {
                    Datum::Curve(j) => d.get(j).copied().ok_or_else(|| internal("a crossing")),
                    _ => Ok(0.0),
                })?;
                if let Some(c) = cond.corr.get_mut(k) {
                    *c = Some(ctrl);
                }
            }
            *slot = Some(cond);
        }
    }
    Ok(ends)
}

/// A cross-boundary field's residual with a Gregory-type weight, where conditioned curves of
/// both directions meet (#23840; J. A. Gregory, "Smooth interpolation without twist
/// constraints", 1974; R. E. Barnhill and J. A. Gregory, 1975):
/// `W(s, t) = β(t) ρ(s) a(s)² / (a(s)² + b(t)²)`, with `s` the network parameter along the
/// field's curve and `t` across it.
///
/// `ρ` is the field less its coarse part (zero at every crossing), `β` the across operator's
/// basis for the field's derivative (zero at every curve across, slope 1 at the field's own).
/// Conditions sit only on the first and last curve of a direction, at network parameter 0 and 1
/// ([`network_params`] puts them there). `a` is the product of the distances to the conditioned
/// curves that cross the field's curve: `s`, `1 − s` or `s (1 − s)`. `b` is the same product
/// over the conditioned curves of the field's own family, in `t`: `t`, `1 − t` or `t (1 − t)`.
/// So with `A(u)` the product over the conditioned v-curves and `B(v)` the one over the
/// conditioned u-curves, every u-field has the weight `w_u = A² / (A² + B²)` and every v-field
/// `w_v = B² / (A² + B²)`. They add to 1 for any number of conditioned sides, so the twists of
/// the coarse parts cancel from the surface: the coarse sum gains `X β(u) β(v)` at a corner and
/// the two terms there lose `X β(u) β(v) (w_u + w_v)`. Each weight is 1 along its field's curve
/// (`b` = 0) and 0 along a conditioned crossing curve (`a` = 0): the surface takes each field
/// there and adds nothing to the other's.
///
/// Why squares. Along a u-curve at `v = 0`, the v-field's term `β(u) ρ_v(v) w_v` adds nothing
/// to the value or the cross derivative (`ρ_v(0) = 0`, `w_v = 0`). Its second cross derivative
/// is `β(u) (ρ_v'' w_v + 2 ρ_v' ∂_v w_v + ρ_v ∂_vv w_v)`, at `v = 0` just `2 β(u) D ∂_v w_v`
/// with `D = ρ_v'(0) = T_v'(0) − X` (with the mean twist, half the faces' twist
/// disagreement). With the weight `B / (A + B)`, `∂_v w_v = 1 / A` there: the surface bends off
/// the face just inside the edge by `2 D β(u) / u` (one conditioned v-curve, at `u = 0`), all
/// along the edge, whatever the faces' bend radius. With squares, `∂_v w_v = 2 B B' A² /
/// (A² + B²)²` is 0 at `B = 0`, and so is the second cross derivative. The first term left is
/// in the third, `3 ρ_v' ∂_vv w_v = 6 β D / A²` (`∂_vv w_v = 2 / A²` at `B = 0`), which tilts
/// the cross derivative a distance `δ` inside the edge by `3 β D δ² / u²`.
struct Weighted {
    /// The field's curve runs along u (a u-curve); else along v.
    along_u: bool,
    beta_space: Space,
    beta: Vec<f64>,
    rho_space: Space,
    rho: Vec<Vec3>,
    /// Which ends of the across parameter carry a conditioned curve of the field's own family
    /// (its own curve's end is one of them).
    family: [bool; 2],
    /// Which ends of the field's own parameter carry a conditioned crossing curve.
    crossing: [bool; 2],
}

/// The product of the distances from `x` to the ends of `[0, 1]` flagged in `ends`, and its
/// derivative. An empty product is 1.
fn distance_product(ends: [bool; 2], x: f64) -> [f64; 2] {
    match ends {
        [true, true] => [x * (1.0 - x), 1.0 - 2.0 * x],
        [true, false] => [x, 1.0],
        [false, true] => [1.0 - x, -1.0],
        [false, false] => [1.0, 0.0],
    }
}

/// A squared distance product `d²` and its derivative `2 d d'`.
fn squared([d, dd]: [f64; 2]) -> [f64; 2] {
    [d * d, 2.0 * d * dd]
}

/// A weighted term at one parameter along its field: `ρ` and `ρ'`, `a²` and `(a²)'`.
#[derive(Clone, Copy)]
struct AlongField {
    rho: [Vec3; 2],
    a: [f64; 2],
}

/// A weighted term at one parameter across its field: `β` and `β'`, `b²` and `(b²)'`.
#[derive(Clone, Copy)]
struct AcrossField {
    beta: [f64; 2],
    b: [f64; 2],
}

impl Weighted {
    fn along(&self, s: f64) -> Step<AlongField> {
        let rho = [
            self.rho_space.eval(&self.rho, s, 0)?,
            self.rho_space.eval(&self.rho, s, 1)?,
        ];
        // no conditioned crossing curve: the weight is 1 ([`Weighted::partial`])
        let a = squared(distance_product(self.crossing, s));
        Ok(AlongField { rho, a })
    }

    fn across(&self, t: f64) -> Step<AcrossField> {
        let beta = [
            self.beta_space.eval(&self.beta, t, 0)?,
            self.beta_space.eval(&self.beta, t, 1)?,
        ];
        let b = squared(distance_product(self.family, t));
        Ok(AcrossField { beta, b })
    }

    /// The `(ds, dt)`-th partial derivative of `W` (each order 0 or 1). With `P = a²` and
    /// `Q = b²` the weight is `P / (P + Q)`. Where `P + Q = 0` (a corner, where the weight has
    /// no value) the weight is taken as on the field's own curve: 1, with no slope. At the
    /// corner of the field's own curve `β = 0` and `ρ = 0`, so only the twist `β' ρ'` is left,
    /// which keeps the field exact along its curve; the other curve's side is the misfit the
    /// corner cell holds ([`fit_weighted`]). At a corner away from its own curve `β` and `β'`
    /// are both 0 and the term is 0 to first order.
    fn partial(&self, p: &AlongField, q: &AcrossField, ds: usize, dt: usize) -> Vec3 {
        let ([a, da], [b, db]) = (p.a, q.b);
        let sum = a + b;
        let (w, ws, wt, wst) = if self.crossing == [false, false] || !gt(sum, 0.0) {
            (1.0, 0.0, 0.0, 0.0)
        } else {
            let sum2 = sum * sum;
            (
                a / sum,
                da * b / sum2,
                -a * db / sum2,
                da * db * (a - b) / (sum2 * sum),
            )
        };
        let ([r, dr], [be, dbe]) = (p.rho, q.beta);
        match (ds, dt) {
            (0, 0) => r * (be * w),
            (_, 0) => (dr * w + r * ws) * be,
            (0, _) => r * (dbe * w + be * wt),
            _ => (dr * w + r * ws) * dbe + (dr * wt + r * wst) * be,
        }
    }
}

/// A corner where conditioned curves of both directions meet: the two curves, where it is
/// (`[u, v]`, each 0 or 1), and the width its smallest cell needs.
struct Corner {
    u: CurveId,
    v: CurveId,
    at: [f64; 2],
    cell: f64,
}

/// The breaks of a space with simple knots: its distinct knots.
fn breaks_of(space: &Space) -> Vec<f64> {
    let mut b = space.knots().to_vec();
    b.dedup();
    b
}

/// Adds the breaks `new` inside `(0, 1)` that are not within [`BREAK_GAP`] of one already there,
/// keeping them sorted; how many were added.
fn add_breaks(breaks: &mut Vec<f64>, new: impl IntoIterator<Item = f64>) -> usize {
    let mut added = 0;
    for x in new {
        let fresh = x.is_finite()
            && x > 0.0
            && x < 1.0
            && !breaks.iter().any(|b| (b - x).abs() < BREAK_GAP);
        if fresh {
            breaks.push(x);
            added += 1;
        }
    }
    breaks.sort_by(f64::total_cmp);
    added
}

/// Breaks graded geometrically toward the end `at` (0 or 1) of sorted `breaks`: at `w/2`,
/// `w/4`, … from it, `w` the end span's width, until the smallest cell is at most `cell` wide
/// (and no narrower than twice [`BREAK_GAP`]).
fn graded(breaks: &mut Vec<f64>, at: f64, cell: f64) {
    let end = if at <= 0.0 {
        breaks.first().zip(breaks.get(1)).map(|(a, b)| b - a)
    } else {
        let n = breaks.len();
        breaks
            .get(n.saturating_sub(1))
            .zip(breaks.get(n.saturating_sub(2)))
            .map(|(z, y)| z - y)
    };
    let mut width = end.unwrap_or(0.0);
    let mut new = Vec::new();
    while gt(width, cell) && width >= 4.0 * BREAK_GAP {
        width /= 2.0;
        new.push(if at <= 0.0 { width } else { 1.0 - width });
    }
    add_breaks(breaks, new);
}

/// A point where a fit is checked: its span, its parameter, and the space's basis functions and
/// their first derivatives there.
struct Sample {
    span: usize,
    at: f64,
    basis: [(usize, Vec<f64>); 2],
}

/// The points [`SAMPLES`] of every span of a space with simple knots at `breaks`.
fn samples(space: &Space, breaks: &[f64]) -> Step<Vec<Sample>> {
    let mut out = Vec::new();
    for (span, w) in breaks.windows(2).enumerate() {
        if let [a, b] = w {
            for q in SAMPLES {
                let at = a + (b - a) * q;
                out.push(Sample {
                    span,
                    at,
                    basis: [space.basis(at, 0)?, space.basis(at, 1)?],
                });
            }
        }
    }
    Ok(out)
}

/// `Σ N_k ctrl[first + k]` for the basis functions `n`.
fn dot(ctrl: &[Vec3], n: &(usize, Vec<f64>)) -> Vec3 {
    n.1.iter()
        .zip(ctrl.iter().skip(n.0))
        .fold(Vec3::ZERO, |sum, (nk, c)| sum + *c * *nk)
}

/// The weighted terms at a grid of parameters: each term's values along its field and across
/// it, at the u-parameters `us` and the v-parameters `vs`.
struct TermGrid {
    along: Vec<Vec<AlongField>>,
    across: Vec<Vec<AcrossField>>,
}

impl TermGrid {
    fn new(terms: &[Weighted], us: &[f64], vs: &[f64]) -> Step<TermGrid> {
        let mut along = Vec::new();
        let mut across = Vec::new();
        for term in terms {
            let (s, t) = if term.along_u { (us, vs) } else { (vs, us) };
            along.push(s.iter().map(|x| term.along(*x)).collect::<Step<_>>()?);
            across.push(t.iter().map(|x| term.across(*x)).collect::<Step<_>>()?);
        }
        Ok(TermGrid { along, across })
    }

    /// The sum of the terms' `(du, dv)`-th partial derivatives at grid point `(i, j)`.
    fn sum(&self, terms: &[Weighted], i: usize, j: usize, du: usize, dv: usize) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for ((term, along), across) in terms.iter().zip(&self.along).zip(&self.across) {
            let (s, t, ds, dt) = if term.along_u {
                (i, j, du, dv)
            } else {
                (j, i, dv, du)
            };
            if let (Some(p), Some(q)) = (along.get(s), across.get(t)) {
                sum += term.partial(p, q, ds, dt);
            }
        }
        sum
    }
}

/// The weighted terms (#23840) summed and fitted as one tensor-product cubic spline: the spaces
/// along u and v and the net.
///
/// The spaces are the directions' fitting spaces, graded toward each corner ([`graded`]) to its
/// cell width. The sum is interpolated ([`Interpolant::complete`]) from its values at the
/// breaks and its first derivatives at the ends. Interpolation is linear, so this is the sum of each term's
/// interpolant. Along a term's field's curve it takes value 0 and the residual as cross
/// derivative, which the space holds exactly (the field's own control points less its coarse
/// part's), so the surface's tangent there is exact; along a conditioned crossing curve, value
/// 0 and cross derivative 0. At the corner the two ask for different twists, and each term
/// takes its own field's ([`Weighted::partial`]). Along an edge the interpolant's cross
/// derivative is the one-direction interpolant of the edge's data (the tensor interpolant's
/// cross-derivative condition there), and the data are the field's own except the end slope at
/// the corner, which is off by the other field's residual slope `ρ'`. So the cross derivative
/// is off by `ρ'` times the cubic spline that is 0 at every break with slope 1 at the corner:
/// at most [`CORNER_PEAK`] `|ρ'| ε` on the mesh graded to a smallest cell `ε`. The weight does
/// not enter (it is 1 on the field's own edge and 0 on the other, with no slope across either).
/// The caller sets `ε = tol_der / (CORNER_PEAK |ρ'|)`, `|ρ'|` the larger of the two residual
/// slopes at the corner, so that this is within the fields' tolerance `tol_der`; the grading
/// stops at a cell between `ε / 2` and `ε`.
///
/// The sum, which is what the surface carries, is checked at [`SAMPLES`] of every cell: its
/// value against `tol_pos` and its first derivatives against `tol_der`. A term alone is not
/// checked: each term holds a part `X β β w` of the corner's twist that only cancels in the
/// sum. A cell out of tolerance is split in the directions its misfit comes from and the sum is
/// fitted again. A split that takes a direction past its fitting space's breaks and [`MAX_SPANS`]
/// more (about twice `MAX_SPANS` basis functions, within the dense solve's
/// [`crate::geom::spline_space::MAX_SPACE_DIMENSION`]), or one that adds no break, is refused,
/// naming the corner nearest the worst cell.
fn fit_weighted(
    terms: &[Weighted],
    corners: &[Corner],
    su: &Space,
    sv: &Space,
    tol_pos: f64,
    tol_der: f64,
) -> Step<(Space, Space, Vec<Vec<Vec3>>)> {
    let (mut ub, mut vb) = (breaks_of(su), breaks_of(sv));
    // the most breaks in each direction: the fitting space's and MAX_SPANS more
    let cap = [ub.len() + MAX_SPANS, vb.len() + MAX_SPANS];
    for c in corners {
        graded(&mut ub, c.at[0], c.cell);
        graded(&mut vb, c.at[1], c.cell);
    }
    loop {
        let (fu, fv) = (Space::with_breaks(3, &ub)?, Space::with_breaks(3, &vb)?);
        let (iu, iv) = (
            Interpolant::complete(fu.clone(), &ub)?,
            Interpolant::complete(fv.clone(), &vb)?,
        );
        let params = |i: &Interpolant| i.conds().iter().map(|c| c.t).collect::<Vec<_>>();
        let grid = TermGrid::new(terms, &params(&iu), &params(&iv))?;
        let (cu, cv) = (iu.conds(), iv.conds());
        let net = tensor_fit(&iu, &iv, |k, l| match (cu.get(k), cv.get(l)) {
            (Some(c), Some(d)) => grid.sum(terms, k, l, c.der, d.der),
            _ => Vec3::ZERO,
        })?;
        let (gu, gv) = (samples(&fu, &ub)?, samples(&fv, &vb)?);
        let pts = |g: &[Sample]| g.iter().map(|s| s.at).collect::<Vec<_>>();
        let grid = TermGrid::new(terms, &pts(&gu), &pts(&gv))?;
        let mut failing: Vec<(usize, usize)> = Vec::new();
        // the worst misfit: past its tolerance by, how far off, and where (u, v)
        let mut worst: Option<(f64, f64, [f64; 2])> = None;
        for (i, su_i) in gu.iter().enumerate() {
            for (j, sv_j) in gv.iter().enumerate() {
                let [n0, n1] = &su_i.basis;
                let [m0, m1] = &sv_j.basis;
                let off = [
                    contract(&net, n0, m0).distance(grid.sum(terms, i, j, 0, 0)) / tol_pos,
                    contract(&net, n1, m0).distance(grid.sum(terms, i, j, 1, 0)) / tol_der,
                    contract(&net, n0, m1).distance(grid.sum(terms, i, j, 0, 1)) / tol_der,
                ];
                let (k, ratio) = off.iter().copied().enumerate().fold((0, 0.0), |m, (k, r)| {
                    if gt(r, m.1) {
                        (k, r)
                    } else {
                        m
                    }
                });
                if ratio > 1.0 || ratio.is_nan() {
                    failing.push((i, j));
                    if worst.is_none_or(|w| gt(ratio, w.0)) {
                        let scale = if k == 0 { tol_pos } else { tol_der };
                        worst = Some((ratio, ratio * scale, [su_i.at, sv_j.at]));
                    }
                }
            }
        }
        let Some((_, off, at)) = worst else {
            return Ok((fu, fv, net));
        };
        // Which direction each failing sample's misfit comes from: the misfit of interpolation
        // along u alone (through the sum at the sample's v, and its v-derivative), `E_u`, and
        // along v alone, `E_v`. The tensor interpolant is `I_u I_v`, and `1 − I_u I_v = (1 − I_u)
        // + I_u (1 − I_v)`: its misfit is `E_u` plus `E_v` carried along u by `I_u`, which is
        // `E_v` to within `I_u`'s own misfit on it. So a misfit past the tolerance has `E_u` or
        // `E_v` past half of it, unless `I_u` carries `E_v` poorly. A cell is split in each
        // direction whose own misfit is past half the tolerance, and in both where neither is
        // (the misfit then comes from the two directions together).
        let rows = TermGrid::new(terms, &params(&iu), &pts(&gv))?;
        let cols = TermGrid::new(terms, &pts(&gu), &params(&iv))?;
        let line = |interp: &Interpolant, f: &dyn Fn(usize) -> Vec3| -> Step<Vec<Vec3>> {
            let data: Vec<Vec3> = (0..interp.conds().len()).map(f).collect();
            Ok(interp.fit(&data)?)
        };
        let order = |c: &[Cond], k: usize| c.get(k).map_or(0, |c| c.der);
        let mut split_u = vec![false; ub.len().saturating_sub(1)];
        let mut split_v = vec![false; vb.len().saturating_sub(1)];
        let mut along_v: Vec<Option<[Vec<Vec3>; 2]>> = vec![None; gv.len()];
        let mut along_u: Vec<Option<[Vec<Vec3>; 2]>> = vec![None; gu.len()];
        for &(i, j) in &failing {
            let (Some(su_i), Some(sv_j)) = (gu.get(i), gv.get(j)) else {
                continue;
            };
            let exact = |du: usize, dv: usize| grid.sum(terms, i, j, du, dv);
            // along u at v_j: the sum and its v-derivative
            if along_v.get(j).is_some_and(Option::is_none) {
                let f0 = line(&iu, &|k| rows.sum(terms, k, j, order(cu, k), 0))?;
                let f1 = line(&iu, &|k| rows.sum(terms, k, j, order(cu, k), 1))?;
                if let Some(slot) = along_v.get_mut(j) {
                    *slot = Some([f0, f1]);
                }
            }
            if along_u.get(i).is_some_and(Option::is_none) {
                let f0 = line(&iv, &|l| cols.sum(terms, i, l, 0, order(cv, l)))?;
                let f1 = line(&iv, &|l| cols.sum(terms, i, l, 1, order(cv, l)))?;
                if let Some(slot) = along_u.get_mut(i) {
                    *slot = Some([f0, f1]);
                }
            }
            let [n0, n1] = &su_i.basis;
            let [m0, m1] = &sv_j.basis;
            let misfit = |fits: Option<&[Vec<Vec3>; 2]>,
                          b0: &(usize, Vec<f64>),
                          b1: &(usize, Vec<f64>),
                          cross: [usize; 2]| {
                fits.map_or(f64::INFINITY, |[f0, f1]| {
                    let [d0, d1] = cross;
                    let along = if d0 == 1 { (0, 1) } else { (1, 0) };
                    (dot(f0, b0).distance(exact(0, 0)) / tol_pos)
                        .max(dot(f0, b1).distance(exact(along.0, along.1)) / tol_der)
                        .max(dot(f1, b0).distance(exact(d0, d1)) / tol_der)
                })
            };
            let ru = misfit(along_v.get(j).and_then(Option::as_ref), n0, n1, [0, 1]);
            let rv = misfit(along_u.get(i).and_then(Option::as_ref), m0, m1, [1, 0]);
            let (cut_u, cut_v) = match (ru > 0.5, rv > 0.5) {
                (false, false) => (true, true),
                both => both,
            };
            if cut_u {
                if let Some(x) = split_u.get_mut(su_i.span) {
                    *x = true;
                }
            }
            if cut_v {
                if let Some(x) = split_v.get_mut(sv_j.span) {
                    *x = true;
                }
            }
        }
        let mids = |b: &[f64], split: &[bool]| -> Vec<f64> {
            b.windows(2)
                .zip(split)
                .filter_map(|(w, s)| match w {
                    [x, y] if *s => Some((x + y) / 2.0),
                    _ => None,
                })
                .collect()
        };
        let (mu, mv) = (mids(&ub, &split_u), mids(&vb, &split_v));
        let added = add_breaks(&mut ub, mu) + add_breaks(&mut vb, mv);
        if added == 0 || ub.len() > cap[0] || vb.len() > cap[1] {
            let near = corners.iter().min_by(|a, b| {
                let d = |c: &Corner| (c.at[0] - at[0]).abs().max((c.at[1] - at[1]).abs());
                d(a).total_cmp(&d(b))
            });
            let Some(c) = near else {
                return Err(internal("a weighted term without a corner"));
            };
            return refuse(NetworkSurfaceRefusal::CornerNotFitted {
                u: c.u,
                v: c.v,
                off,
            });
        }
    }
}

/// A net in the spaces `su` × `sv` (`net[a][b]`, a along u) in the spaces `tu` × `tv` that
/// contain them.
fn embed_net(
    net: &[Vec<Vec3>],
    su: &Space,
    sv: &Space,
    tu: &Space,
    tv: &Space,
) -> Step<Vec<Vec<Vec3>>> {
    let cols: Vec<Vec<Vec3>> = net
        .iter()
        .map(|c| embed(sv, c, tv))
        .collect::<Result<_>>()?;
    let rows: Vec<Vec<Vec3>> = transpose(&cols)
        .iter()
        .map(|r| embed(su, r, tu))
        .collect::<Result<_>>()?;
    Ok(transpose(&rows))
}

/// A conditioned end of a direction: which curve, the derivative orders, its neighbouring
/// curve (and the parameter gap to it) for the natural tangent, the scalar values the v-curves
/// give at each crossing (`[a, c, kb, kt]`: the tangent's outward and along-curve components, the
/// second derivative's), and the corrections to the natural values (control values across u).
struct EndCondition {
    end: usize,
    curve: usize,
    order: usize,
    /// The curve's tangent strength: a factor on the natural tangent ([`Condition::strength`]).
    strength: f64,
    neighbour: Option<(usize, f64)>,
    at: Vec<[f64; 4]>,
    corr: [Option<Vec<f64>>; 4],
    /// Each crossing curve's lean out of the face there: `|d1| sin θ` and `θ` (degrees).
    lean: Vec<(f64, f64)>,
}

impl EndCondition {
    /// The natural `[a, c, kb, kt]` at `x`: the tangent as long as the step to the neighbouring
    /// curve times the strength, outward from the face (into it at the far end), sheared along
    /// the curve as that step is; no tangential second derivative.
    fn natural(&self, us: &mut [Track], up: &[Placement], frame: &Frame, x: f64) -> Step<[f64; 4]> {
        let Some((k, gap)) = self.neighbour else {
            return Ok([0.0; 4]);
        };
        let place = |i: usize| up.get(i).ok_or_else(|| internal("a placement index"));
        let p = place(self.curve)?.point(track(us, self.curve)?, x)?;
        let q = place(k)?.point(track(us, k)?, x)?;
        let step = if self.end == 0 { q - p } else { p - q };
        let gap = gap.max(1e-12);
        let mut a = step.length() / gap * if self.end == 0 { 1.0 } else { -1.0 };
        let mut c = step.dot(frame.t) / gap;
        // the whole tangent scaled, so it keeps its direction (strength 1 left as it was)
        if self.strength != 1.0 {
            a *= self.strength;
            c *= self.strength;
        }
        Ok([a, c, 0.0, 0.0])
    }

    /// The first and second v-derivatives of the surface along this boundary at `x`.
    fn derivatives(
        &self,
        us: &mut [Track],
        up: &[Placement],
        across_u: Option<&Across>,
        x: f64,
    ) -> Step<(Vec3, Vec3)> {
        self.derivatives_framed(us, up, across_u, x)
            .map(|(d1, d2, _)| (d1, d2))
    }

    /// [`EndCondition::derivatives`] with the face's frame there (projecting onto the face is
    /// the costly part: it is done once).
    fn derivatives_framed(
        &self,
        us: &mut [Track],
        up: &[Placement],
        across_u: Option<&Across>,
        x: f64,
    ) -> Step<(Vec3, Vec3, Frame)> {
        let frame = end_frame(us, up, self.curve, x)?;
        let mut v = self.natural(us, up, &frame, x)?;
        if let Some(au) = across_u {
            for (vk, c) in v.iter_mut().zip(&self.corr) {
                if let Some(c) = c {
                    *vk += au.space().eval(c, x, 0)?;
                }
            }
        }
        let [a, c, kb, kt] = v;
        let d1 = frame.b * a + frame.t * c;
        let d2 = frame.n * frame.second(a, c) + frame.b * kb + frame.t * kt;
        Ok((d1, d2, frame))
    }

    /// Typical sizes of the first and second derivatives along the boundary (for fitting
    /// tolerances), checking that the tangent never turns back along it.
    fn scale(
        &self,
        us: &mut [Track],
        up: &[Placement],
        across_u: Option<&Across>,
    ) -> Step<[f64; 2]> {
        let mut big = [0.0f64; 2];
        for k in 0..=FIELD_STEPS {
            let x = f64::from(k) / f64::from(FIELD_STEPS);
            let (d1, d2, frame) = self.derivatives_framed(us, up, across_u, x)?;
            let out = d1.dot(frame.b) * if self.end == 0 { 1.0 } else { -1.0 };
            if !gt(out, 0.0) {
                let curve = track(us, self.curve)?.id;
                return refuse(NetworkSurfaceRefusal::TangentTurnsBack { curve });
            }
            big = [big[0].max(d1.length()), big[1].max(d2.length())];
        }
        Ok([big[0].max(1e-9), big[1].max(big[0] * 1e-3).max(1e-9)])
    }
}

/// The face's frame along conditioned u-curve `i` at network parameter `x`.
fn end_frame(us: &mut [Track], up: &[Placement], i: usize, x: f64) -> Step<Frame> {
    let place = up.get(i).ok_or_else(|| internal("a placement index"))?;
    let t = track(us, i)?;
    let p = place.point(t, x)?;
    let (d1, _) = place.ders(t, x)?;
    let curve = t.id;
    let face = t
        .condition
        .as_mut()
        .map(|c| &mut c.face)
        .ok_or_else(|| internal("a conditioned curve without its face"))?;
    let f = face.frame(p, d1).ok_or_else(|| {
        Stop::Refused(NetworkSurfaceRefusal::FaceNotEvaluated {
            curve,
            at: p.to_array(),
        })
    })?;
    let n = unit(f.normal).ok_or(Stop::Refused(NetworkSurfaceRefusal::FaceNoNormal { curve }))?;
    let t = unit(d1 - n * d1.dot(n))
        .ok_or(Stop::Refused(NetworkSurfaceRefusal::AlongNormal { curve }))?;
    let mut b = f.outward - n * f.outward.dot(n);
    b = unit(b - t * b.dot(t)).ok_or(Stop::Refused(NetworkSurfaceRefusal::NoOutward { curve }))?;
    Ok(Frame {
        n,
        t,
        b,
        form: f.form,
    })
}

/// A conditioned end whose tangent strength is above 1, for the fold check on the built
/// surface ([`check_folds`]).
struct FoldCheck {
    curve: CurveId,
    strength: f64,
    /// The conditioned curve runs along u (the surface's first parameter); else along v.
    along_u: bool,
    /// The end of its family it is: on the parameter line 0 across (end 0) or 1 (end 1).
    end: usize,
    /// The field's fitting tolerance: a derivative across whose part square to the curve is
    /// within it of 0 is singular to the construction.
    tol: f64,
}

/// How many times [`check_folds`] quarters a patch's cell that it has not decided: the last
/// cells are 1/64 of a patch each way. A fixed loop count, the levels 0 to 6 the kernel's
/// certificates take (`docs/definitions-and-certificates.md`, invariant 12).
const FOLD_LEVELS: usize = 6;

/// The cells [`check_folds`] may enclose beyond one per patch of each surface it reads: room
/// for the quarters near a fold (a curve across the patches, `2^6` last cells along it per
/// patch it crosses) and for the bisection's cells.
const FOLD_EXTRA_CELLS: usize = 1 << 16;

/// The bisection steps of the largest strength that fits: `2^-24` of the strength's range.
const FOLD_BISECTIONS: usize = 24;

/// The operation path of the fold check's cancel polls.
const OP_FOLDS: &str = "nurbs::network::check_folds";

/// The fold check's work: the kernel's cancel token, polled once per cell, and the cells left.
struct FoldWork<'k> {
    k: &'k Kernel,
    left: usize,
}

impl FoldWork<'_> {
    /// One cell's work: `Ok(false)` when the budget has run out; a cancel stops the
    /// construction.
    fn spend(&mut self) -> Step<bool> {
        self.k.check_cancelled(OP_FOLDS)?;
        if self.left == 0 {
            return Ok(false);
        }
        self.left -= 1;
        Ok(true)
    }
}

/// One Bézier patch of a surface: the first derivatives of its polynomial by the patch's own
/// unit parameters, with their arithmetic bounds, and its rectangle of surface parameters
/// `[u0, u1, v0, v1]`.
struct FoldPatch {
    d: [Bounded3; 2],
    rect: [f64; 4],
}

/// The Bézier patches of the surface of `net` over `su × sv` ([`decompose_to_bez`]), in its
/// order: column by column along u, each from v's start. Each coefficient is within `e0` of
/// the exact patch's: the extraction's knot insertions, at most `γ_{16 (p + q)}` of the net's
/// largest coordinate (the count [`crate::query::distance_bound`] derives for The NURBS Book's
/// A5.6), plus `extra` (an earlier embedding's). The derivatives' bounds are
/// [`Bounded::deriv_u`]'s and [`Bounded::deriv_v`]'s.
fn fold_patches(su: &Space, sv: &Space, net: &[Vec<Vec3>], extra: f64) -> Step<Vec<FoldPatch>> {
    let (p, q) = (su.degree(), sv.degree());
    let size = net.iter().flatten().fold(0.0f64, |m, c| {
        m.max(c.x.abs()).max(c.y.abs()).max(c.z.abs())
    });
    let e0 = (gamma(16 * (p + q)) * size + extra) * (1.0 + gamma(2));
    if !e0.is_finite() {
        return Err(internal("a net that is not finite"));
    }
    let rows: Vec<Vec<CPoint>> = net
        .iter()
        .map(|col| col.iter().copied().map(CPoint::from_point).collect())
        .collect();
    let s = Surface::new(rows, p, q, su.knots().to_vec(), sv.knots().to_vec())?;
    let mut out = Vec::new();
    for column in decompose_to_bez(&s)? {
        for patch in column {
            let (pu, pv) = patch.degrees();
            let (uk, vk) = (patch.u_knots(), patch.v_knots());
            let (Some(&u0), Some(&u1), Some(&v0), Some(&v1)) =
                (uk.first(), uk.last(), vk.first(), vk.last())
            else {
                return Err(internal("a patch without knots"));
            };
            let mut c: [Vec<f64>; 3] = Default::default();
            for row in patch.rows() {
                for cp in row {
                    for (dst, x) in c.iter_mut().zip([cp.x, cp.y, cp.z]) {
                        dst.push(x);
                    }
                }
            }
            let [x, y, z] = c;
            let coordinate = |c: Vec<f64>| -> Result<Bounded> {
                Ok(Bounded {
                    f: Bernstein2::new(pu, pv, c)?,
                    err: e0,
                })
            };
            let at = [coordinate(x)?, coordinate(y)?, coordinate(z)?];
            out.push(FoldPatch {
                d: [deriv_u3_bounded(&at), deriv_v3_bounded(&at)],
                rect: [u0, u1, v0, v1],
            });
        }
    }
    Ok(out)
}

/// How the computed `q` of a cell decides its sign ([`fold_q`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FoldSign {
    /// Every coefficient is above its bound: `q > 0` on the cell.
    Regular,
    /// A corner coefficient (the value at that corner) is at or below minus its bound:
    /// `q ≤ 0` there.
    Folds,
    /// Neither, or a coefficient or bound is not finite.
    Open,
}

/// `q = |N|² − (tol h_t)² |S_s|²` on a cell, `N = d_u × d_v` (given as `n`) from the
/// derivatives `d` by the patch's unit parameters, `S_s` the one along the conditioned curve
/// (`d_u` when `along_u`), `h_t` the patch's width across; with its bound ([`Bounded`]). It is
/// `h_s² h_t²` times [`check_folds`]'s `q` in the surface's parameters, so it has that sign.
/// `(tol h_t)²` is the predicate's constant: its two roundings move the tolerance by an ulp, not
/// the sign of the `q` it defines.
fn fold_q(
    n: &Bounded3,
    d: &[Bounded3; 2],
    along_u: bool,
    tol: f64,
    h: [f64; 2],
    b: &Binomials,
) -> Result<Bounded> {
    let [du, dv] = d;
    let along = if along_u { du } else { dv };
    let x = tol * if along_u { h[1] } else { h[0] };
    dot_bounded(n, n, b)?.add_scaled(&dot_bounded(along, along, b)?, -(x * x), b)
}

/// A cheaper test that `q > 0` on a cell, tried first ([`cell_sign`]): with `e` the unit normal
/// at the cell's centre, every coefficient of `N·e` above its bound plus `tol h_t` times a bound
/// of `|S_s|` on the cell. Then `|N| ≥ N·e > tol h_t |S_s|` everywhere on it (`|e|` is 1 to two
/// roundings, which the last factor takes). `|S_s|` is at most its coefficients' largest length
/// (they bound it: their convex hull holds it) plus their bounds, the length's own rounding in
/// the same factor. A cell it does not show regular is decided on `q` itself.
fn regular_along(
    n: &Bounded3,
    d: &[Bounded3; 2],
    along_u: bool,
    tol: f64,
    h: [f64; 2],
    b: &Binomials,
) -> Result<bool> {
    let [nx, ny, nz] = n;
    let Some(e) = unit(Vec3::new(
        nx.f.eval(0.5, 0.5),
        ny.f.eval(0.5, 0.5),
        nz.f.eval(0.5, 0.5),
    )) else {
        return Ok(false);
    };
    let ne = nx
        .scale(e.x)
        .add(&ny.scale(e.y), b)?
        .add(&nz.scale(e.z), b)?;
    let [du, dv] = d;
    let [sx, sy, sz] = if along_u { du } else { dv };
    let largest =
        sx.f.coefficients()
            .iter()
            .zip(sy.f.coefficients())
            .zip(sz.f.coefficients())
            .map(|((x, y), z)| Vec3::new(*x, *y, *z).length())
            .fold(0.0f64, f64::max);
    let across = if along_u { h[1] } else { h[0] };
    let floor = (ne.err + tol * across * (largest + sx.err + sy.err + sz.err)) * (1.0 + gamma(8));
    Ok(ne.is_finite() && floor.is_finite() && ne.f.coefficients().iter().all(|c| above(*c, floor)))
}

/// [`FoldSign`] of a computed `q`: the coefficients decide the sign on the cell (they bound it,
/// Farouki and Rajan), each moved by at most the bound from the exact polynomial's.
fn fold_sign(q: &Bounded) -> FoldSign {
    if !q.is_finite() {
        return FoldSign::Open;
    }
    let (c, e) = (q.f.coefficients(), q.err);
    if c.iter().all(|x| above(*x, e)) {
        return FoldSign::Regular;
    }
    let (du, dv) = q.f.degrees();
    let corners = [0, dv, du * (dv + 1), du * (dv + 1) + dv];
    // `x + e`, rounded, is at or below 0 only if the exact sum is: rounding is monotone and
    // keeps 0
    if corners
        .iter()
        .any(|&i| c.get(i).is_some_and(|x| x + e <= 0.0))
    {
        return FoldSign::Folds;
    }
    FoldSign::Open
}

/// The sign of a cell for every orientation the checks need: regular when it is regular for
/// all, folded when it folds for one.
fn cell_sign(
    d: &[Bounded3; 2],
    orients: &[(bool, f64)],
    h: [f64; 2],
    b: &Binomials,
) -> Result<FoldSign> {
    let [du, dv] = d;
    let n = cross_bounded(du, dv, b)?;
    let mut out = FoldSign::Regular;
    for &(along_u, tol) in orients {
        if regular_along(&n, d, along_u, tol, h, b)? {
            continue;
        }
        match fold_sign(&fold_q(&n, d, along_u, tol, h, b)?) {
            FoldSign::Regular => {}
            FoldSign::Folds => return Ok(FoldSign::Folds),
            FoldSign::Open if folds_across(&n, d, along_u, tol, h, b)? => {
                return Ok(FoldSign::Folds);
            }
            FoldSign::Open => out = FoldSign::Open,
        }
    }
    Ok(out)
}

/// Whether the normal turns over inside the cell, which shows `q ≤ 0` at a point no corner
/// need fall on: a surface that folds across a line has `|N| / |S_s|` within `tol` only in a band
/// about `tol / |∂_t S_t⊥|` wide, which corners at a fixed level miss. With `e` the unit normal
/// at the corner where `|N|` is largest: `N·e` above its bound there and at or below minus its
/// bound at another corner, so `N·e = 0` at some point `m` of the cell (it is continuous and the
/// cell connected); and `|N × e|² ≤ (tol h_t)² |S_s|²` on the whole cell, from the largest
/// coefficient of `|N × e|²` and the least of `|S_s|²` with their bounds. At `m`, `N` is all
/// square to `e`, so `|N|² = |N × e|²`, and `q(m) ≤ 0`. The comparison takes four roundings of
/// its own sides in its factor.
fn folds_across(
    n: &Bounded3,
    d: &[Bounded3; 2],
    along_u: bool,
    tol: f64,
    h: [f64; 2],
    b: &Binomials,
) -> Result<bool> {
    let [nx, ny, nz] = n;
    let (du, dv) = nx.f.degrees();
    let corners = [0, dv, du * (dv + 1), du * (dv + 1) + dv];
    let at = |i: usize| {
        let c = |p: &Bounded| p.f.coefficients().get(i).copied().unwrap_or(0.0);
        Vec3::new(c(nx), c(ny), c(nz))
    };
    let Some(top) = corners
        .iter()
        .copied()
        .max_by(|a, b| at(*a).length().total_cmp(&at(*b).length()))
    else {
        return Ok(false);
    };
    let Some(e) = unit(at(top)) else {
        return Ok(false);
    };
    let ne = nx
        .scale(e.x)
        .add(&ny.scale(e.y), b)?
        .add(&nz.scale(e.z), b)?;
    let value = |i: usize| ne.f.coefficients().get(i).copied().unwrap_or(f64::NAN);
    let turns = above(value(top), ne.err) && corners.iter().any(|&i| value(i) + ne.err <= 0.0);
    if !turns || !ne.is_finite() {
        return Ok(false);
    }
    // `N × e`, its components linear in `N`
    let side = [
        ny.scale(e.z).sub(&nz.scale(e.y), b)?,
        nz.scale(e.x).sub(&nx.scale(e.z), b)?,
        nx.scale(e.y).sub(&ny.scale(e.x), b)?,
    ];
    let off = dot_bounded(&side, &side, b)?;
    let [du3, dv3] = d;
    let along = if along_u { du3 } else { dv3 };
    let speed = dot_bounded(along, along, b)?;
    let x = tol * if along_u { h[1] } else { h[0] };
    let most = (off.f.max_coefficient() + off.err) * (1.0 + gamma(4));
    let least = speed.f.min_coefficient() - speed.err;
    Ok(off.is_finite() && speed.is_finite() && above(least, 0.0) && most <= x * x * least)
}

/// A cell of a patch: its rectangle of surface parameters, the patch's widths, its level of
/// quartering, and the derivatives on it of the surface at the requested strengths and, where
/// read, at strength 1 (both by the patch's unit parameters).
struct FoldCell {
    rect: [f64; 4],
    h: [f64; 2],
    level: usize,
    d: [Bounded3; 2],
    one: Option<[Bounded3; 2]>,
}

/// The quarter of the derivatives `d` ([`Bounded::quarter`]).
fn quarter(d: &[Bounded3; 2], upper_u: bool, upper_v: bool) -> [Bounded3; 2] {
    d.clone().map(|c| c.map(|x| x.quarter(upper_u, upper_v)))
}

impl FoldCell {
    fn quarters(&self) -> Vec<FoldCell> {
        let [u0, u1, v0, v1] = self.rect;
        let (um, vm) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
        [(false, false), (true, false), (false, true), (true, true)]
            .into_iter()
            .map(|(hu, hv)| FoldCell {
                rect: [
                    if hu { um } else { u0 },
                    if hu { u1 } else { um },
                    if hv { vm } else { v0 },
                    if hv { v1 } else { vm },
                ],
                h: self.h,
                level: self.level + 1,
                d: quarter(&self.d, hu, hv),
                one: self.one.as_ref().map(|o| quarter(o, hu, hv)),
            })
            .collect()
    }
}

/// The first cells of `patches`, with the matching patches at strength 1 where given (the
/// same grid).
fn first_cells(patches: Vec<FoldPatch>, one: Option<Vec<FoldPatch>>) -> Step<Vec<FoldCell>> {
    let mut ones = one.map(Vec::into_iter);
    let mut out = Vec::new();
    for p in patches {
        let one = match ones.as_mut() {
            Some(it) => Some(
                it.next()
                    .ok_or_else(|| internal("the patches at strength 1"))?
                    .d,
            ),
            None => None,
        };
        let [u0, u1, v0, v1] = p.rect;
        out.push(FoldCell {
            rect: p.rect,
            h: [u1 - u0, v1 - v0],
            level: 0,
            d: p.d,
            one,
        });
    }
    Ok(out)
}

/// The two sorted knot vectors merged, each value as many times as the more of the two has it:
/// the least space that contains both.
fn merged_knots(a: &[f64], b: &[f64]) -> Vec<f64> {
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    loop {
        let next = match (a.get(i), b.get(j)) {
            (Some(&x), Some(&y)) => x.min(y),
            (Some(&x), None) => x,
            (None, Some(&y)) => y,
            (None, None) => break,
        };
        let count = |v: &[f64], k: usize| {
            v.get(k..)
                .map_or(0, |r| r.iter().take_while(|x| **x == next).count())
        };
        let (ca, cb) = (count(a, i), count(b, j));
        if ca + cb == 0 {
            break;
        }
        out.extend(std::iter::repeat_n(next, ca.max(cb)));
        i += ca;
        j += cb;
    }
    out
}

/// What the cells of [`check_folds`] showed.
enum FoldOutcome {
    /// Every cell is regular, or strength 1 is not shown regular there either.
    Regular,
    /// Cells where strength 1 is regular and the requested strengths are not shown to be,
    /// each with whether it folds there.
    Strength { cells: Vec<(FoldCell, bool)> },
    /// The work ran out first.
    Spent,
}

/// The checks' orientations, each with the least tolerance of its checks (the predicate that
/// refuses least).
fn orientations(checks: &[FoldCheck]) -> Vec<(bool, f64)> {
    let mut out: Vec<(bool, f64)> = Vec::new();
    for c in checks {
        match out.iter_mut().find(|o| o.0 == c.along_u) {
            Some(o) => o.1 = o.1.min(c.tol),
            None => out.push((c.along_u, c.tol)),
        }
    }
    out
}

/// The surface at strength 1 that [`check_folds`] compares with, from `at_one`'s step. A
/// refusal of strength 1's geometry leaves `first`'s strength not proved; a failed fit of the
/// spline space ([`NetworkSurfaceRefusal::FitFailed`]) is the cause and passes on with its
/// reason (#34253 review), as a failure of the kernel does.
fn compared_with(one: Step<Made>, first: &FoldCheck) -> Step<Made> {
    match one {
        Err(Stop::Refused(r)) if !matches!(r, NetworkSurfaceRefusal::FitFailed { .. }) => {
            refuse(NetworkSurfaceRefusal::StrengthNotProved {
                curve: first.curve,
                strength: first.strength,
                largest: 1.0,
            })
        }
        other => other,
    }
}

/// A tangent strength above 1 that folds the built surface is refused (see the module
/// documentation for the derivation): [`NetworkSurfaceRefusal::StrengthFolds`] where the
/// surface is shown to fold at the requested strengths and to be regular at strength 1, with
/// the largest strength shown to fit; [`NetworkSurfaceRefusal::StrengthNotProved`] where
/// neither is shown, or the work ran out. `at_one` builds the surface with every strength at
/// 1, only when the requested surface is not shown regular everywhere. `extra` is the cells
/// the check may enclose beyond one per patch of each surface ([`FOLD_EXTRA_CELLS`]).
fn check_folds(
    k: &Kernel,
    made: &Made,
    at_one: &mut dyn FnMut() -> Step<Made>,
    extra: usize,
) -> Step<()> {
    let Some(first) = made.checks.first() else {
        return Ok(());
    };
    let orients = orientations(&made.checks);
    let b = Binomials::new();
    let mut work = FoldWork { k, left: extra };
    let not_proved = |c: &FoldCheck, largest: f64| {
        refuse(NetworkSurfaceRefusal::StrengthNotProved {
            curve: c.curve,
            strength: c.strength,
            largest,
        })
    };
    // At the requested strengths alone: a surface shown regular on every cell builds.
    let patches = fold_patches(&made.su, &made.sv, &made.net, 0.0)?;
    work.left = work.left.saturating_add(patches.len());
    let mut stack = first_cells(patches, None)?;
    let mut shown = true;
    while let Some(cell) = stack.pop() {
        if !work.spend()? {
            return not_proved(first, 1.0);
        }
        match cell_sign(&cell.d, &orients, cell.h, &b)? {
            FoldSign::Regular => {}
            _ if cell.level < FOLD_LEVELS => stack.extend(cell.quarters()),
            _ => {
                shown = false;
                break;
            }
        }
    }
    if shown {
        return Ok(());
    }
    // Against strength 1, both surfaces in one space so that their patches are the same.
    let one = compared_with(at_one(), first)?;
    let (Ok(cu), Ok(cv)) = (
        Space::new(
            made.su.degree(),
            merged_knots(made.su.knots(), one.su.knots()),
        ),
        Space::new(
            made.sv.degree(),
            merged_knots(made.sv.knots(), one.sv.knots()),
        ),
    ) else {
        return not_proved(first, 1.0);
    };
    // Boehm insertion: each insertion moves a coefficient by at most `8 u M` (`M` the net's
    // largest coordinate, which convex combinations keep) and carries its error in a convex
    // combination: at most `γ_{9 n}` of `M` after `n` insertions each way.
    let common = |m: &Made| -> Step<Vec<FoldPatch>> {
        let size = m.net.iter().flatten().fold(0.0f64, |a, c| {
            a.max(c.x.abs()).max(c.y.abs()).max(c.z.abs())
        });
        let inserted = cu.knots().len().saturating_sub(m.su.knots().len())
            + cv.knots().len().saturating_sub(m.sv.knots().len());
        let net = embed_net(&m.net, &m.su, &m.sv, &cu, &cv)?;
        fold_patches(&cu, &cv, &net, gamma(9 * inserted) * size)
    };
    let (Ok(at_sigma), Ok(at_one)) = (common(made), common(&one)) else {
        return not_proved(first, 1.0);
    };
    work.left = work.left.saturating_add(at_sigma.len());
    let mut stack = first_cells(at_sigma, Some(at_one))?;
    let mut cells: Vec<(FoldCell, bool)> = Vec::new();
    let outcome = loop {
        let Some(cell) = stack.pop() else {
            break if cells.is_empty() {
                FoldOutcome::Regular
            } else {
                FoldOutcome::Strength {
                    cells: std::mem::take(&mut cells),
                }
            };
        };
        if !work.spend()? {
            break FoldOutcome::Spent;
        }
        let sigma = cell_sign(&cell.d, &orients, cell.h, &b)?;
        if sigma == FoldSign::Regular {
            continue;
        }
        let one = match &cell.one {
            Some(o) => cell_sign(o, &orients, cell.h, &b)?,
            None => FoldSign::Open,
        };
        if one == FoldSign::Regular && (sigma == FoldSign::Folds || cell.level == FOLD_LEVELS) {
            cells.push((cell, sigma == FoldSign::Folds));
        } else if cell.level < FOLD_LEVELS {
            stack.extend(cell.quarters());
        }
        // else strength 1 is not shown regular on this last cell either: not the strength's
    };
    let cells = match outcome {
        FoldOutcome::Regular => return Ok(()),
        FoldOutcome::Spent => return not_proved(first, 1.0),
        FoldOutcome::Strength { cells } => cells,
    };
    let folds = cells.iter().any(|c| c.1);
    // The largest strength that fits: the surface at `1 + τ (σ − 1)` for every strength `σ` is
    // estimated as strength 1's plus `τ` times the change to the requested one, exact at both
    // ends (and for a loft of G1 curves, which is linear in the strengths). On the cells found
    // it is regular at τ = 0; bisection gives the largest τ shown regular on all of them.
    let (mut good, mut bad) = (0.0, 1.0);
    'bisect: for _ in 0..FOLD_BISECTIONS {
        let mid = (good + bad) / 2.0;
        let mut fits = true;
        'cells: for (cell, _) in &cells {
            let Some(one) = &cell.one else {
                fits = false;
                break;
            };
            let blend = |o: &Bounded, s: &Bounded| -> Result<Bounded> {
                o.add_scaled(&s.sub(o, &b)?, mid, &b)
            };
            let mut d = [one[0].clone(), one[1].clone()];
            for (slot, (o, s)) in d.iter_mut().zip(one.iter().zip(&cell.d)) {
                let [ox, oy, oz] = o;
                let [sx, sy, sz] = s;
                *slot = [blend(ox, sx)?, blend(oy, sy)?, blend(oz, sz)?];
            }
            let mut stack = vec![FoldCell {
                rect: cell.rect,
                h: cell.h,
                level: cell.level,
                d,
                one: None,
            }];
            while let Some(c) = stack.pop() {
                if !work.spend()? {
                    break 'bisect;
                }
                match cell_sign(&c.d, &orients, c.h, &b)? {
                    FoldSign::Regular => {}
                    _ if c.level < FOLD_LEVELS => stack.extend(c.quarters()),
                    _ => {
                        fits = false;
                        break 'cells;
                    }
                }
            }
        }
        if fits {
            good = mid;
        } else {
            bad = mid;
        }
    }
    // Named: the check nearest the cells that fold (all found, if none folds), across its
    // curve; the first of those as near.
    let gap = |c: &FoldCheck| {
        cells
            .iter()
            .filter(|(_, f)| *f == folds)
            .map(|(cell, _)| {
                let [u0, u1, v0, v1] = cell.rect;
                let (lo, hi) = if c.along_u { (v0, v1) } else { (u0, u1) };
                let line = c.end as f64;
                (lo - line).abs().min((hi - line).abs())
            })
            .fold(f64::INFINITY, f64::min)
    };
    let named = made
        .checks
        .iter()
        .fold(first, |n, c| if gap(c) < gap(n) { c } else { n });
    let largest = 1.0 + good * (named.strength - 1.0);
    if folds {
        refuse(NetworkSurfaceRefusal::StrengthFolds {
            curve: named.curve,
            strength: named.strength,
            largest,
        })
    } else {
        not_proved(named, largest)
    }
}

/// `true` when `xs` increase strictly, `false` when they decrease strictly, `None` otherwise.
fn direction(xs: &[f64]) -> Option<bool> {
    let gap = 1e-9;
    let pairs = || {
        xs.windows(2).filter_map(|w| match w {
            [a, b] => Some((*a, *b)),
            _ => None,
        })
    };
    if pairs().all(|(a, b)| b - a > gap) {
        Some(true)
    } else if pairs().all(|(a, b)| a - b > gap) {
        Some(false)
    } else {
        None
    }
}

/// Each ring's seam ([`Network::closed`]), before the rings are ordered: with curves across,
/// where the first of them (as the caller gave them) crosses it, its crossings then measured
/// round it from there (that one at 0); with none, the first ring's own start, and on each ring
/// after it the point nearest the seam of the one before (a loft of rings corresponds them by
/// arc length from their seams).
fn seams(us: &mut [Track], x: &mut [Vec<Crossing>], nv: usize) -> Step<()> {
    if nv >= 1 {
        for (t, row) in us.iter_mut().zip(x.iter_mut()) {
            if t.point {
                continue;
            }
            let off = row.first().map_or(0.0, |c| c.s);
            t.offset = off;
            for c in row.iter_mut() {
                c.s = (c.s - off).rem_euclid(1.0);
            }
            if let Some(c) = row.first_mut() {
                c.s = 0.0;
            }
        }
        return Ok(());
    }
    let mut prev: Option<Vec3> = None;
    for t in us.iter_mut().filter(|t| !t.point) {
        if let Some(p) = prev {
            t.offset = nearest_on_ring(t, p)?;
        }
        prev = Some(t.point(0.0)?);
    }
    Ok(())
}

/// Where on the ring `t` (as given: not yet turned or flipped) the point nearest `p` is, as
/// normalised arc length: the nearest sample of its table, then golden-section search over the
/// cells either side of it (the distance is unimodal there once the cells are small against
/// the ring's curvature, as the table's are).
fn nearest_on_ring(t: &mut Track, p: Vec3) -> Step<f64> {
    let pts = t.polyline();
    let k = (0..pts.len())
        .min_by(|a, b| {
            let d = |i: usize| pts.get(i).map_or(f64::INFINITY, |q| q.distance(p));
            d(*a).total_cmp(&d(*b))
        })
        .unwrap_or(0);
    let cell =
        t.s.windows(2)
            .filter_map(|w| match w {
                [a, b] => Some(b - a),
                _ => None,
            })
            .fold(0.0, f64::max);
    let mid = t.sample_s(k);
    let (mut lo, mut hi) = (mid - cell, mid + cell);
    let g = 0.5 * (5f64.sqrt() - 1.0);
    for _ in 0..80 {
        let (a, b) = (hi - g * (hi - lo), lo + g * (hi - lo));
        // the ring wraps, so a parameter past either end is read round it
        if t.point(a)?.distance(p) < t.point(b)?.distance(p) {
            hi = b;
        } else {
            lo = a;
        }
    }
    Ok((0.5 * (lo + hi)).rem_euclid(1.0))
}

/// Turn the ring `t` round the other way about its seam, with its crossings `row` (its seam's,
/// first, stays at 0).
fn flip_ring(t: &mut Track, row: &mut [Crossing]) {
    t.flipped = !t.flipped;
    for c in row.iter_mut().skip(1) {
        c.s = 1.0 - c.s;
    }
}

/// With fewer than three curves across, which way round each ring runs is not read from its
/// crossings (two crossings, or one, are in order either way): each runs the way of the one
/// before it, the way whose points at the same arc length from their seams are nearer (the
/// rule an open loft's curves follow at their ends, taken all round).
fn ring_directions(us: &mut [Track], x: &mut [Vec<Crossing>]) -> Step<()> {
    const SAMPLES: u32 = 32;
    let mut prev: Option<usize> = None;
    for i in 0..us.len() {
        if track(us, i)?.point {
            continue;
        }
        if let Some(j) = prev {
            let (mut same, mut other) = (0.0, 0.0);
            for k in 0..SAMPLES {
                let s = f64::from(k) / f64::from(SAMPLES);
                let q = track(us, j)?.point(s)?;
                let t = track(us, i)?;
                same += t.point(s)?.distance(q);
                other += t.point(1.0 - s)?.distance(q);
            }
            if other < same {
                let row = x.get_mut(i).ok_or_else(|| internal("a ring's crossings"))?;
                flip_ring(track(us, i)?, row);
            }
        }
        prev = Some(i);
    }
    Ok(())
}

fn reorder<T>(items: Vec<T>, order: &[usize]) -> Vec<T> {
    let mut slots: Vec<Option<T>> = items.into_iter().map(Some).collect();
    order
        .iter()
        .filter_map(|&k| slots.get_mut(k).and_then(Option::take))
        .collect()
}

fn transpose(m: &[Vec<Vec3>]) -> Vec<Vec<Vec3>> {
    let cols = m.first().map_or(0, Vec::len);
    (0..cols)
        .map(|c| {
            m.iter()
                .map(|row| row.get(c).copied().unwrap_or(Vec3::ZERO))
                .collect()
        })
        .collect()
}

/// The network parameters of each curve's joints. A curve's derivatives may jump at a joint (a
/// natural cubic's third derivative does at each of its fit points), and a cubic spline follows
/// such a jump only where it has a knot: without one there it converges slowly, and a curve that
/// bends tightly at a joint can't be fitted within the tolerance at all.
///
/// On a ring, a joint within `cross` (along the ring) of its seam or of a crossing is taken at
/// it, as two points that close are one crossing. A ring's seam and its crossings are located
/// points: a seam found as the point nearest another ring's lies on a flat minimum of the
/// distance, read only to about `√(2ε)` of that distance over the ring's length (5e-9 of a
/// R10 ring for rings 20 apart), so a joint at the seam or at a crossing (a sketch circle's
/// quarter points, where lines cross it at 0°, 90°, ...) came out a few 1e-9 beside it, a
/// second break that close: a fitting space no interpolation solves (#34061). Moving a break
/// changes no checked value, since the fit is held to its tolerance wherever its breaks are.
///
/// A joint within `cross` of one of an earlier ring's is taken at that one for the same reason:
/// two sketch circles lofted with no lines across have their quarter points as far apart as the
/// second's seam was read, two breaks closer than a surface can tell knots apart
/// ([`EFF_ZERO_PARAM`]). The surface made of the fit had them moved, so it was not the surface
/// the fit was checked on, and the larger the rings the finer the fit cut the span between them:
/// from a radius of about 950 (rings 20 apart) the surface could not be proved, or was no valid
/// spline (tangency-labs/solidcraft#35147 review).
fn joint_breaks(tracks: &[Track], places: &[Placement], cross: f64) -> Vec<Vec<f64>> {
    // the network parameters of the joints of the rings before
    let mut placed: Vec<f64> = Vec::new();
    tracks
        .iter()
        .zip(places)
        .map(|(t, p)| {
            let located: Vec<(f64, f64)> = if t.closed && t.length > 0.0 {
                [0.0, 1.0]
                    .into_iter()
                    .chain(p.at.iter().copied())
                    .chain(placed.iter().copied())
                    .map(|x| (x, p.map.eval(x)[0]))
                    .collect()
            } else {
                Vec::new()
            };
            // along the ring, and never closer than a surface's knots are told apart
            let reach = cross.max(EFF_ZERO_PARAM * t.length);
            let breaks: Vec<f64> = t
                .joint_params()
                .into_iter()
                .map(|s| {
                    located
                        .iter()
                        .filter(|(_, at)| (s - at).abs() * t.length <= reach)
                        .min_by(|a, b| (s - a.1).abs().total_cmp(&(s - b.1).abs()))
                        .map_or_else(|| p.param_of(s), |(x, _)| *x)
                })
                .collect();
            if t.closed {
                placed.extend(&breaks);
            }
            breaks
        })
        .collect()
}

fn sorted_breaks(mut b: Vec<f64>) -> Vec<f64> {
    b.retain(|x| x.is_finite() && (0.0..=1.0).contains(x));
    b.sort_by(f64::total_cmp);
    b.dedup_by(|a, b| (*a - *b).abs() < BREAK_GAP);
    b
}

/// The network parameters of the crossings along one direction: `rows[i][j]` is where curve `j`
/// of the other direction crosses curve `i` (arc length). With two crossings or more each curve
/// runs from its first to its last crossing; the parameters are the relative positions,
/// averaged over the curves. With one, it is its mean position along the whole curves, or the
/// end itself where it crosses each curve at that end (to rounding); one crossing curve at the
/// start of some curves and the end of others (`across`, the curves of the other direction,
/// names it) can't line them up, and is refused.
fn network_params(rows: &[Vec<f64>], count: usize, across: &[CurveId]) -> Step<Vec<f64>> {
    let n = rows.len().max(1) as f64;
    match count {
        0 => Ok(Vec::new()),
        1 => {
            let firsts: Vec<f64> = rows.iter().filter_map(|r| r.first().copied()).collect();
            let at_end = |x: f64| x <= 1e-9 || x >= 1.0 - 1e-9;
            let all_at_ends = firsts.iter().all(|x| at_end(*x));
            if firsts.iter().any(|x| at_end(*x)) && !all_at_ends {
                return refuse(NetworkSurfaceRefusal::CrossEndAndPartway);
            }
            // At the start of one and the end of another: their mean, 0.5, is no crossing, and
            // placing each curve through it would put the crossing curve at their middles.
            if all_at_ends && firsts.iter().any(|x| *x < 0.5) && firsts.iter().any(|x| *x > 0.5) {
                let curve = across
                    .first()
                    .copied()
                    .ok_or_else(|| internal("a crossing without its curve"))?;
                return refuse(NetworkSurfaceRefusal::CrossOppositeEnds { curve });
            }
            // Crossings at an end to rounding are at that end: their mean a hair inside it
            // would be a knot that close to the surface's edge (solidcraft#17053).
            if all_at_ends {
                let end = if firsts.iter().all(|x| *x < 0.5) {
                    0.0
                } else {
                    1.0
                };
                return Ok(vec![end]);
            }
            Ok(vec![firsts.iter().sum::<f64>() / n])
        }
        _ => {
            let mut out = vec![0.0; count];
            for r in rows {
                let (Some(&a), Some(&b)) = (r.first(), r.last()) else {
                    return Err(internal("a curve without crossings"));
                };
                if !gt(b - a, 1e-12) {
                    return refuse(NetworkSurfaceRefusal::CrossOutOfOrder);
                }
                for (o, x) in out.iter_mut().zip(r) {
                    *o += (x - a) / (b - a) / n;
                }
            }
            if let Some(first) = out.first_mut() {
                *first = 0.0;
            }
            if let Some(last) = out.last_mut() {
                *last = 1.0;
            }
            if out.windows(2).any(|w| !matches!(w, [a, b] if b - a > 1e-9)) {
                return refuse(NetworkSurfaceRefusal::SamePlace);
            }
            Ok(out)
        }
    }
}

/// Lofting parameters of curves in one direction only: cumulative mean distances between
/// neighbouring curves, from 0 to 1.
fn chord_params(us: &mut [Track]) -> Step<Vec<f64>> {
    let mut out = vec![0.0];
    let mut acc = 0.0;
    for i in 1..us.len() {
        let mut d = 0.0;
        for k in 0..=32 {
            let s = f64::from(k) / 32.0;
            let p = track(us, i - 1)?.point(s)?;
            let q = track(us, i)?.point(s)?;
            d += p.distance(q) / 33.0;
        }
        if !gt(d, 1e-9) {
            let (a, b) = (track(us, i - 1)?.id, track(us, i)?.id);
            return refuse(NetworkSurfaceRefusal::OnEachOther { a, b });
        }
        acc += d;
        out.push(acc);
    }
    Ok(out.into_iter().map(|x| x / acc).collect())
}

/// The nodes `(network parameter, arc length)` a curve is placed through: its crossings, and
/// with fewer than two the curve's ends at 0 and 1 (a crossing at an end standing for that end).
fn place_nodes(cross: &[(f64, f64, Vec3)], count: usize) -> Vec<(f64, f64)> {
    if count >= 2 {
        return cross.iter().map(|c| (c.0, c.1)).collect();
    }
    let mut nodes = vec![(0.0, 0.0)];
    if let Some(&(x, s, _)) = cross.first() {
        if x > 1e-9 && x < 1.0 - 1e-9 && s > 1e-9 && s < 1.0 - 1e-9 {
            nodes.push((x, s));
        }
    }
    nodes.push((1.0, 1.0));
    nodes
}

/// The tensor surface of a net of control points (`net[a][b]`: a along u).
fn surface(su: &Space, sv: &Space, net: &[Vec<Vec3>]) -> Step<BSplineSurface> {
    let (nu, nv) = (su.count(), sv.count());
    if net.len() != nu || net.iter().any(|c| c.len() != nv) {
        return Err(internal("a control net of the wrong size"));
    }
    let rows: Vec<Vec<CPoint>> = net
        .iter()
        .map(|col| col.iter().copied().map(CPoint::from_point).collect())
        .collect();
    let s = Surface::new(
        rows,
        su.degree(),
        sv.degree(),
        su.knots().to_vec(),
        sv.knots().to_vec(),
    )?;
    Ok(BSplineSurface::from_gw_nurb(&s))
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
