//! Tensor-product Bernstein polynomials on the unit square: the exact algebra the
//! offset certificates bound (products, derivatives, subdivision, coefficient bounds).
//!
//! Upstream: none (not upstream; solidcore-native, tangency-labs/solidcore#2350 §1.1).
//!
//! | Rust              | Upstream |
//! |-------------------|----------|
//! | [`Bernstein2`]    | none     |
//! | [`Binomials`]     | none     |
//! | [`Bounded`]       | none     |
//!
//! A polynomial of degrees `(du, dv)` is `sum c[i][j] B_i^du(s) B_j^dv(t)` on
//! `[0, 1]^2`. Its values lie in the convex hull of its coefficients, so
//! [`Bernstein2::min_coefficient`] and [`Bernstein2::max_coefficient`] bound it
//! (Farouki & Rajan 1987); subdividing tightens the bound.
//!
//! A [`Bounded`] polynomial carries, beside the coefficients floating point gave it, a bound
//! of their distance from the exact polynomial's: a running error bound (Higham 2002, §3.3),
//! each operation's rounding counted as `gamma` of the magnitudes it combines
//! ([`product_rounding`]) and the errors of its operands carried through.
//!
//! Deviations: none (new code). Degrees are bounded by [`MAX_DEGREE`].

use crate::error::{Result, SolidError};
use crate::nurbs::math::gamma;

const OP: &str = "offset::construction::bernstein";

/// The largest degree in either direction a product may reach: above the certificates'
/// degrees, the highest of which is the regularity test's tangent bound on a G2 round's
/// rational septic net, `q1 (x2 + c^2)` of degree 100 (`sheets::RegularityForms`).
pub const MAX_DEGREE: usize = 128;

fn invalid(reason: &'static str) -> SolidError {
    SolidError::InvalidInput {
        operation: OP,
        reason,
    }
}

/// Binomial coefficients `C(n, k)` for `n <= MAX_DEGREE * 2`, as `f64`.
#[derive(Debug, Clone)]
pub struct Binomials {
    rows: Vec<Vec<f64>>,
}

impl Default for Binomials {
    fn default() -> Self {
        Self::new()
    }
}

impl Binomials {
    /// Pascal's triangle up to `2 * MAX_DEGREE`.
    #[must_use]
    pub fn new() -> Self {
        let mut rows: Vec<Vec<f64>> = Vec::new();
        let mut row = vec![1.0];
        for _ in 0..=2 * MAX_DEGREE {
            let next: Vec<f64> = core::iter::once(1.0)
                .chain(row.windows(2).map(|w| match *w {
                    [a, b] => a + b,
                    _ => 0.0,
                }))
                .chain(core::iter::once(1.0))
                .collect();
            rows.push(row);
            row = next;
        }
        Self { rows }
    }

    /// `C(n, k)`; zero for `k > n`.
    #[must_use]
    pub fn get(&self, n: usize, k: usize) -> f64 {
        self.rows
            .get(n)
            .and_then(|r| r.get(k))
            .copied()
            .unwrap_or(0.0)
    }
}

/// The rows [`Bernstein2::values_on`] keeps on hand for a low degree.
const LOW_ROWS: usize = 8;

/// A tensor-product Bernstein polynomial on `[0, 1]^2`.
#[derive(Debug, Clone, PartialEq)]
pub struct Bernstein2 {
    du: usize,
    dv: usize,
    /// `c[i * (dv + 1) + j]`.
    c: Vec<f64>,
}

impl Bernstein2 {
    /// The polynomial of degrees `(du, dv)` with coefficients `c` (row `i` holds
    /// `c[i][0..=dv]`).
    ///
    /// # Errors
    ///
    /// `InvalidInput` when `c` does not hold `(du + 1) (dv + 1)` values or a degree
    /// exceeds [`MAX_DEGREE`].
    pub fn new(du: usize, dv: usize, c: Vec<f64>) -> Result<Self> {
        if du > MAX_DEGREE || dv > MAX_DEGREE {
            return Err(invalid("Bernstein degree too large"));
        }
        if c.len() != (du + 1) * (dv + 1) {
            return Err(invalid("Bernstein coefficient count"));
        }
        Ok(Self { du, dv, c })
    }

    /// The constant `x`.
    #[must_use]
    pub fn constant(x: f64) -> Self {
        Self {
            du: 0,
            dv: 0,
            c: vec![x],
        }
    }

    /// The degrees `(du, dv)`.
    #[must_use]
    pub const fn degrees(&self) -> (usize, usize) {
        (self.du, self.dv)
    }

    /// The coefficients, row by row.
    #[must_use]
    pub fn coefficients(&self) -> &[f64] {
        &self.c
    }

    fn rows(&self) -> impl Iterator<Item = &[f64]> + '_ {
        self.c.chunks(self.dv + 1)
    }

    /// The smallest coefficient: a lower bound of the polynomial on the square.
    #[must_use]
    pub fn min_coefficient(&self) -> f64 {
        self.c.iter().copied().fold(f64::INFINITY, f64::min)
    }

    /// The largest coefficient: an upper bound of the polynomial on the square.
    #[must_use]
    pub fn max_coefficient(&self) -> f64 {
        self.c.iter().copied().fold(f64::NEG_INFINITY, f64::max)
    }

    /// Whether every coefficient is finite. An overflow leaves an infinite or NaN coefficient,
    /// which the coefficients' extremes pass over (`f64::min` and `f64::max` drop a NaN), so a
    /// form that is not finite bounds nothing.
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.c.iter().all(|x| x.is_finite())
    }

    /// The largest coefficient magnitude: a bound of `|f|` on the square.
    #[must_use]
    pub fn max_abs_coefficient(&self) -> f64 {
        self.c.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    /// `x * self`.
    #[must_use]
    pub fn scale(&self, x: f64) -> Self {
        Self {
            du: self.du,
            dv: self.dv,
            c: self.c.iter().map(|c| c * x).collect(),
        }
    }

    /// The product `self * other`, of degrees the sums of theirs.
    ///
    /// # Errors
    ///
    /// `InvalidInput` when a degree of the product exceeds [`MAX_DEGREE`].
    pub fn mul(&self, other: &Self, b: &Binomials) -> Result<Self> {
        let (du, dv) = (self.du + other.du, self.dv + other.dv);
        if du > MAX_DEGREE || dv > MAX_DEGREE {
            return Err(invalid("Bernstein product degree too large"));
        }
        let mut out = vec![0.0; (du + 1) * (dv + 1)];
        // the second factor's scaled coefficients, each the same product as in the loop below
        // (`y C(du_b, ib) C(dv_b, jb)`, multiplied in that order), made once instead of once
        // per coefficient of the first factor
        let mut scaled = Vec::with_capacity(other.c.len());
        for (ib, rb) in other.rows().enumerate() {
            for (jb, &y) in rb.iter().enumerate() {
                scaled.push(y * b.get(other.du, ib) * b.get(other.dv, jb));
            }
        }
        let width = other.dv + 1;
        for (ia, ra) in self.rows().enumerate() {
            for (ja, &x) in ra.iter().enumerate() {
                let x = x * b.get(self.du, ia) * b.get(self.dv, ja);
                for (ib, rb) in scaled.chunks(width).enumerate() {
                    let row = (ia + ib) * (dv + 1) + ja;
                    if let Some(slots) = out.get_mut(row..row + rb.len()) {
                        for (slot, &y) in slots.iter_mut().zip(rb) {
                            *slot += x * y;
                        }
                    }
                }
            }
        }
        for (i, row) in out.chunks_mut(dv + 1).enumerate() {
            for (j, slot) in row.iter_mut().enumerate() {
                *slot /= b.get(du, i) * b.get(dv, j);
            }
        }
        Self::new(du, dv, out)
    }

    /// The same polynomial written in degrees `(du, dv)` (at least its own).
    ///
    /// # Errors
    ///
    /// `InvalidInput` for a degree below the polynomial's own or above [`MAX_DEGREE`].
    pub fn elevate(&self, du: usize, dv: usize, b: &Binomials) -> Result<Self> {
        if du < self.du || dv < self.dv {
            return Err(invalid("Bernstein elevation below the degree"));
        }
        if du == self.du && dv == self.dv {
            return Ok(self.clone());
        }
        let ones = Self::new(
            du - self.du,
            dv - self.dv,
            vec![1.0; (du - self.du + 1) * (dv - self.dv + 1)],
        )?;
        self.mul(&ones, b)
    }

    /// `self + x * other`, in the larger of the two degrees.
    ///
    /// # Errors
    ///
    /// Those of [`Self::elevate`].
    pub fn add_scaled(&self, other: &Self, x: f64, b: &Binomials) -> Result<Self> {
        let (du, dv) = (self.du.max(other.du), self.dv.max(other.dv));
        let a = self.elevate(du, dv, b)?;
        let o = other.elevate(du, dv, b)?;
        let c = a.c.iter().zip(&o.c).map(|(p, q)| p + x * q).collect();
        Self::new(du, dv, c)
    }

    /// `self + other`.
    ///
    /// # Errors
    ///
    /// Those of [`Self::elevate`].
    pub fn add(&self, other: &Self, b: &Binomials) -> Result<Self> {
        self.add_scaled(other, 1.0, b)
    }

    /// `self - other`.
    ///
    /// # Errors
    ///
    /// Those of [`Self::elevate`].
    pub fn sub(&self, other: &Self, b: &Binomials) -> Result<Self> {
        self.add_scaled(other, -1.0, b)
    }

    /// The partial derivative in the first parameter (degree `du - 1`; the zero
    /// polynomial of degree `(0, dv)` for a constant in it).
    #[must_use]
    pub fn deriv_u(&self) -> Self {
        if self.du == 0 {
            return Self {
                du: 0,
                dv: self.dv,
                c: vec![0.0; self.dv + 1],
            };
        }
        let k = self.du as f64;
        let rows: Vec<&[f64]> = self.rows().collect();
        let c = rows
            .windows(2)
            .flat_map(|w| match *w {
                [a, b] => a
                    .iter()
                    .zip(b.iter())
                    .map(|(x, y)| k * (y - x))
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect();
        Self {
            du: self.du - 1,
            dv: self.dv,
            c,
        }
    }

    /// The partial derivative in the second parameter.
    #[must_use]
    pub fn deriv_v(&self) -> Self {
        if self.dv == 0 {
            return Self {
                du: self.du,
                dv: 0,
                c: vec![0.0; self.du + 1],
            };
        }
        let k = self.dv as f64;
        let c = self
            .rows()
            .flat_map(|r| {
                r.windows(2)
                    .map(|w| match *w {
                        [x, y] => k * (y - x),
                        _ => 0.0,
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        Self {
            du: self.du,
            dv: self.dv - 1,
            c,
        }
    }

    fn transpose(&self) -> Self {
        let mut c = Vec::with_capacity(self.c.len());
        for j in 0..=self.dv {
            c.extend(self.c.iter().skip(j).step_by(self.dv + 1));
        }
        Self {
            du: self.dv,
            dv: self.du,
            c,
        }
    }

    /// `self(v, u)`: swaps the two parameters.
    #[must_use]
    pub fn transpose_uv(&self) -> Self {
        self.transpose()
    }

    /// `self(u, 1 - v)`: reverses the second parameter.
    #[must_use]
    pub fn flip_v(&self) -> Self {
        let mut c = Vec::new();
        for row in self.rows() {
            c.extend(row.iter().rev().copied());
        }
        Self {
            du: self.du,
            dv: self.dv,
            c,
        }
    }

    /// The linear polynomial `1 - v` on `[0, 1]^2`.
    #[must_use]
    pub fn one_minus_v() -> Self {
        Self {
            du: 0,
            dv: 1,
            c: vec![1.0, 0.0],
        }
    }

    /// Exact quotient `self(u, v) / (1 - v)` when `self.dv >= 1` and every `v = 1`
    /// coefficient is `0.0`: each surviving coefficient is `c[i][j] * dv / (dv - j)`.
    #[must_use]
    pub fn div_v1(&self) -> Option<Self> {
        if self.dv == 0 {
            return None;
        }
        let mut c = Vec::new();
        #[allow(clippy::cast_precision_loss)]
        let dv_f = self.dv as f64;
        for row in self.rows() {
            let (&last, head) = row.split_last()?;
            if last != 0.0 {
                return None;
            }
            for (j, &val) in head.iter().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let denom = (self.dv - j) as f64;
                c.push((val * dv_f) / denom);
            }
        }
        Some(Self {
            du: self.du,
            dv: self.dv - 1,
            c,
        })
    }

    /// The two halves of the polynomial split at `t` of the second parameter, each
    /// reparametrised to `[0, 1]` (de Casteljau).
    #[must_use]
    pub fn split_v(&self, t: f64) -> (Self, Self) {
        let mut left = Vec::with_capacity(self.c.len());
        let mut right = Vec::with_capacity(self.c.len());
        for row in self.rows() {
            let (l, r) = split_1d(row, t);
            left.extend(l);
            right.extend(r);
        }
        (
            Self {
                du: self.du,
                dv: self.dv,
                c: left,
            },
            Self {
                du: self.du,
                dv: self.dv,
                c: right,
            },
        )
    }

    /// The two halves split at `t` of the first parameter.
    #[must_use]
    pub fn split_u(&self, t: f64) -> (Self, Self) {
        let (l, r) = self.transpose().split_v(t);
        (l.transpose(), r.transpose())
    }

    /// The polynomial on `[u0, u1] x [v0, v1]` (inside the square), reparametrised to
    /// the unit square.
    #[must_use]
    pub fn restrict(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> Self {
        let mut p = self.clone();
        if u0 > 0.0 {
            p = p.split_u(u0).1;
        }
        if u1 < 1.0 {
            p = p.split_u((u1 - u0) / (1.0 - u0)).0;
        }
        if v0 > 0.0 {
            p = p.split_v(v0).1;
        }
        if v1 < 1.0 {
            p = p.split_v((v1 - v0) / (1.0 - v0)).0;
        }
        p
    }

    /// The values at every `(us[i], vs[j])`, as `out[i][j]`, from the Bernstein basis tables
    /// `bu` (`bu[k][i]`: basis function `k` of degree `du` at `us[i]`, [`basis_table`]) and
    /// `bv` (the same for `dv` at `vs[j]`): one tensor product, where [`Self::eval`] runs de
    /// Casteljau at each point. The same polynomial, its rounding differing by a few ULPs.
    /// `None` where the tables are not of this polynomial's degrees.
    #[must_use]
    pub fn values_on<const N: usize>(
        &self,
        bu: &[[f64; N]],
        bv: &[[f64; N]],
    ) -> Option<[[f64; N]; N]> {
        if bu.len() != self.du + 1 || bv.len() != self.dv + 1 {
            return None;
        }
        // a low degree's rows in a small array: clearing one for the highest degree the forms
        // take cost more than the product itself
        if self.du < LOW_ROWS {
            self.values_by_rows::<N, LOW_ROWS>(bu, bv)
        } else {
            self.values_by_rows::<N, { MAX_DEGREE + 1 }>(bu, bv)
        }
    }

    /// [`Self::values_on`] with room for `ROWS` rows of coefficients, at least `du + 1`.
    fn values_by_rows<const N: usize, const ROWS: usize>(
        &self,
        bu: &[[f64; N]],
        bv: &[[f64; N]],
    ) -> Option<[[f64; N]; N]> {
        // along v first: row k of the coefficients at every vs[j]
        let mut along_v = [[0.0; N]; ROWS];
        for (row, out) in self.rows().zip(along_v.iter_mut()) {
            for (&cj, b) in row.iter().zip(bv) {
                for (o, &bj) in out.iter_mut().zip(b) {
                    *o += cj * bj;
                }
            }
        }
        let mut out = [[0.0; N]; N];
        for (k, b) in bu.iter().enumerate() {
            let col = along_v.get(k)?;
            for (o_row, &bk) in out.iter_mut().zip(b) {
                for (o, &x) in o_row.iter_mut().zip(col) {
                    *o += bk * x;
                }
            }
        }
        Some(out)
    }

    /// The value at `(u, v)` (de Casteljau).
    #[must_use]
    pub fn eval(&self, u: f64, v: f64) -> f64 {
        // up to degree STACK - 1 both ways on the stack (the same steps, no allocation)
        const STACK: usize = 16;
        if self.du < STACK && self.dv < STACK && self.c.len() == (self.du + 1) * (self.dv + 1) {
            let mut column = [0.0; STACK];
            let mut cur = [0.0; STACK];
            for (slot, r) in column.iter_mut().zip(self.rows()) {
                *slot = eval_1d_in(r, v, &mut cur);
            }
            return eval_1d_in(column.get(..=self.du).unwrap_or(&[]), u, &mut cur);
        }
        let mut scratch = Vec::new();
        let column: Vec<f64> = self.rows().map(|r| eval_1d(r, v, &mut scratch)).collect();
        eval_1d(&column, u, &mut scratch)
    }
}

/// de Casteljau's halves of the Bernstein coefficients `c` at `t`.
fn split_1d(c: &[f64], t: f64) -> (Vec<f64>, Vec<f64>) {
    let mut left = Vec::with_capacity(c.len());
    let mut right = Vec::with_capacity(c.len());
    let mut cur = c.to_vec();
    while let (Some(&first), Some(&last)) = (cur.first(), cur.last()) {
        left.push(first);
        right.push(last);
        if cur.len() == 1 {
            break;
        }
        cur = cur
            .windows(2)
            .map(|w| match *w {
                [a, b] => (1.0 - t) * a + t * b,
                _ => 0.0,
            })
            .collect();
    }
    right.reverse();
    (left, right)
}

/// [`eval_1d`] in the buffer `buf` (at least as long as `c`, else in a new one).
fn eval_1d_in(c: &[f64], t: f64, buf: &mut [f64]) -> f64 {
    match buf.get_mut(..c.len()) {
        Some(cur) => {
            for (slot, &x) in cur.iter_mut().zip(c) {
                *slot = x;
            }
            casteljau(cur, t)
        }
        None => eval_1d(c, t, &mut Vec::new()),
    }
}

/// The value at `t` of the Bernstein coefficients `c` (de Casteljau), reduced in place in
/// `cur` (its contents are replaced; passed in so one buffer serves many calls).
fn eval_1d(c: &[f64], t: f64, cur: &mut Vec<f64>) -> f64 {
    cur.clear();
    cur.extend_from_slice(c);
    casteljau(cur, t)
}

/// de Casteljau's value at `t` of the coefficients in `cur`, overwriting them. Each level
/// replaces `cur[i]` by `(1 - t) cur[i] + t cur[i + 1]`, walking down from the end so each
/// right neighbour is still the previous level's.
fn casteljau(cur: &mut [f64], t: f64) -> f64 {
    let mut len = cur.len();
    while len > 1 {
        len -= 1;
        let Some((last, head)) = cur.get_mut(..=len).and_then(<[f64]>::split_last_mut) else {
            break;
        };
        let mut right = *last;
        for x in head.iter_mut().rev() {
            let a = *x;
            *x = (1.0 - t) * a + t * right;
            right = a;
        }
    }
    cur.first().copied().unwrap_or(0.0)
}

/// A vector of three [`Bernstein2`]: a polynomial map of the square into space.
pub type Bernstein3 = [Bernstein2; 3];

/// `a . b`.
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn dot(a: &Bernstein3, b: &Bernstein3, bi: &Binomials) -> Result<Bernstein2> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    ax.mul(bx, bi)?
        .add(&ay.mul(by, bi)?, bi)?
        .add(&az.mul(bz, bi)?, bi)
}

/// `a x b`.
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn cross(a: &Bernstein3, b: &Bernstein3, bi: &Binomials) -> Result<Bernstein3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([
        ay.mul(bz, bi)?.sub(&az.mul(by, bi)?, bi)?,
        az.mul(bx, bi)?.sub(&ax.mul(bz, bi)?, bi)?,
        ax.mul(by, bi)?.sub(&ay.mul(bx, bi)?, bi)?,
    ])
}

/// `a + b`, componentwise.
///
/// # Errors
///
/// Those of [`Bernstein2::add`].
pub fn add3(a: &Bernstein3, b: &Bernstein3, bi: &Binomials) -> Result<Bernstein3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([ax.add(bx, bi)?, ay.add(by, bi)?, az.add(bz, bi)?])
}

/// `x * a`, componentwise.
#[must_use]
pub fn scale3(a: &Bernstein3, x: f64) -> Bernstein3 {
    let [ax, ay, az] = a;
    [ax.scale(x), ay.scale(x), az.scale(x)]
}

/// `a - b`, componentwise.
///
/// # Errors
///
/// Those of [`Bernstein2::sub`].
pub fn sub3(a: &Bernstein3, b: &Bernstein3, bi: &Binomials) -> Result<Bernstein3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([ax.sub(bx, bi)?, ay.sub(by, bi)?, az.sub(bz, bi)?])
}

/// `a * s`, componentwise by the scalar polynomial `s`.
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn mul3(a: &Bernstein3, s: &Bernstein2, bi: &Binomials) -> Result<Bernstein3> {
    let [ax, ay, az] = a;
    Ok([ax.mul(s, bi)?, ay.mul(s, bi)?, az.mul(s, bi)?])
}

/// The componentwise first-parameter derivative.
#[must_use]
pub fn deriv_u3(a: &Bernstein3) -> Bernstein3 {
    let [x, y, z] = a;
    [x.deriv_u(), y.deriv_u(), z.deriv_u()]
}

/// The componentwise second-parameter derivative.
#[must_use]
pub fn deriv_v3(a: &Bernstein3) -> Bernstein3 {
    let [x, y, z] = a;
    [x.deriv_v(), y.deriv_v(), z.deriv_v()]
}

/// The componentwise restriction ([`Bernstein2::restrict`]).
#[must_use]
pub fn restrict3(a: &Bernstein3, u0: f64, u1: f64, v0: f64, v1: f64) -> Bernstein3 {
    let [x, y, z] = a;
    [
        x.restrict(u0, u1, v0, v1),
        y.restrict(u0, u1, v0, v1),
        z.restrict(u0, u1, v0, v1),
    ]
}

/// The componentwise value.
#[must_use]
pub fn eval3(a: &Bernstein3, u: f64, v: f64) -> crate::math::Vec3 {
    let [x, y, z] = a;
    crate::math::Vec3::new(x.eval(u, v), y.eval(u, v), z.eval(u, v))
}

/// The rounded operations behind one coefficient of a Bernstein product of degrees
/// `(du, dv)` ([`Bernstein2::mul`]), relative to the product of the factors' largest
/// coefficient magnitudes. Each of the at most `(du + 1)(dv + 1)` terms multiplies each
/// factor's coefficient by two binomials and the two together, five products; the binomials
/// come from Pascal's triangle, sums of positive numbers rounded past `2^53`, so one of row
/// `n` is within `gamma(n)`, and the four of a term are of rows adding to `du + dv`. The sum
/// takes a rounding per term, and the quotient two binomials of rows `du` and `dv` and two
/// divisions. By Vandermonde's identity the weights of each sum add to 1, so the terms'
/// magnitudes add to at most the factors' largest magnitudes multiplied. A degree elevation
/// is a product with ones and counts the same.
#[must_use]
pub fn product_rounding(du: usize, dv: usize) -> usize {
    let terms = du.saturating_add(1).saturating_mul(dv.saturating_add(1));
    du.saturating_add(dv)
        .saturating_mul(2)
        .saturating_add(terms)
        .saturating_add(7)
}

/// `x` raised past the rounding of the few operations that computed it from nonnegative
/// terms (at most 8, each within the unit roundoff of its value), so a bound computed in
/// floating point is a bound, and past underflow. Below the normal range a rounding is
/// absolute, at most half the least subnormal, in the operation counted as well as in the
/// bound's own arithmetic; one `f64::MIN_POSITIVE` (2^-1022) covers far more of them than
/// any form takes (2^51 times the least subnormal).
pub(crate) fn rounded_up(x: f64) -> f64 {
    x * (1.0 + gamma(16)) + f64::MIN_POSITIVE
}

/// A polynomial as floating point computed it, and `err`, a bound of every coefficient's
/// distance from the coefficient the same operations on the exact operands give (a running
/// error bound, Higham 2002, §3.3; underflow aside, as in the standard model).
#[derive(Debug, Clone)]
pub struct Bounded {
    /// The polynomial as computed.
    pub f: Bernstein2,
    /// The bound of its coefficients' distance from the exact ones.
    pub err: f64,
}

impl Bounded {
    /// `f`, exact.
    #[must_use]
    pub const fn exact(f: Bernstein2) -> Self {
        Self { f, err: 0.0 }
    }

    /// Whether every coefficient and the bound are finite ([`Bernstein2::is_finite`]).
    #[must_use]
    pub fn is_finite(&self) -> bool {
        self.err.is_finite() && self.f.is_finite()
    }

    /// The product: the operands' errors carried (`|a| e_b + e_a |b| + e_a e_b`) and the
    /// product's own rounding ([`product_rounding`]).
    ///
    /// # Errors
    ///
    /// Those of [`Bernstein2::mul`].
    pub fn mul(&self, other: &Self, b: &Binomials) -> Result<Self> {
        let f = self.f.mul(&other.f, b)?;
        let (ma, mb) = (self.f.max_abs_coefficient(), other.f.max_abs_coefficient());
        let (du, dv) = f.degrees();
        let carried = ma * other.err + self.err * mb + self.err * other.err;
        // `ma * mb` first: `gamma * ma` alone can underflow before the larger factor
        let err = rounded_up(carried + gamma(product_rounding(du, dv)) * (ma * mb));
        Ok(Self { f, err })
    }

    /// `self + x * other` ([`Bernstein2::add_scaled`]): both raised to the larger degrees
    /// (a product with ones each), then two roundings per coefficient.
    ///
    /// # Errors
    ///
    /// Those of [`Bernstein2::add_scaled`].
    pub fn add_scaled(&self, other: &Self, x: f64, b: &Binomials) -> Result<Self> {
        let f = self.f.add_scaled(&other.f, x, b)?;
        let (du, dv) = f.degrees();
        let size = self.f.max_abs_coefficient() + x.abs() * other.f.max_abs_coefficient();
        let ops = product_rounding(du, dv).saturating_add(2);
        let err = rounded_up(self.err + x.abs() * other.err + gamma(ops) * size);
        Ok(Self { f, err })
    }

    /// `self - other`.
    ///
    /// # Errors
    ///
    /// Those of [`Bernstein2::add_scaled`].
    pub fn sub(&self, other: &Self, b: &Binomials) -> Result<Self> {
        self.add_scaled(other, -1.0, b)
    }

    /// `self + other`.
    ///
    /// # Errors
    ///
    /// Those of [`Bernstein2::add_scaled`].
    pub fn add(&self, other: &Self, b: &Binomials) -> Result<Self> {
        self.add_scaled(other, 1.0, b)
    }

    /// `x * self`: one rounding.
    #[must_use]
    pub fn scale(&self, x: f64) -> Self {
        let f = self.f.scale(x);
        let err = rounded_up(x.abs() * self.err + gamma(1) * f.max_abs_coefficient());
        Self { f, err }
    }

    /// The first-parameter derivative: each coefficient `n (c_(i+1) - c_i)`, two roundings
    /// of its own value, and twice `n` times the carried error.
    #[must_use]
    pub fn deriv_u(&self) -> Self {
        let f = self.f.deriv_u();
        #[allow(clippy::cast_precision_loss)]
        let n = self.f.degrees().0 as f64;
        let err = rounded_up(2.0 * n * self.err + gamma(2) * f.max_abs_coefficient());
        Self { f, err }
    }

    /// The second-parameter derivative, as [`Self::deriv_u`].
    #[must_use]
    pub fn deriv_v(&self) -> Self {
        let f = self.f.deriv_v();
        #[allow(clippy::cast_precision_loss)]
        let n = self.f.degrees().1 as f64;
        let err = rounded_up(2.0 * n * self.err + gamma(2) * f.max_abs_coefficient());
        Self { f, err }
    }

    /// One quarter of the square: `[0, 1/2]` in the first parameter, or `[1/2, 1]` where
    /// `upper_u`, and the same in the second with `upper_v` ([`Bernstein2::restrict`]): one
    /// de Casteljau split at 1/2 in each parameter, `du + dv` levels that each halve exactly
    /// and add with one rounding, convex combinations that carry the error unchanged.
    #[must_use]
    pub fn quarter(&self, upper_u: bool, upper_v: bool) -> Self {
        let (u0, u1) = if upper_u { (0.5, 1.0) } else { (0.0, 0.5) };
        let (v0, v1) = if upper_v { (0.5, 1.0) } else { (0.0, 0.5) };
        let f = self.f.restrict(u0, u1, v0, v1);
        let (du, dv) = f.degrees();
        let err = rounded_up(self.err + gamma(du + dv) * self.f.max_abs_coefficient());
        Self { f, err }
    }

    /// The halves `[0, 1/2]` and `[1/2, 1]` of the first parameter (`along_u`) or of the
    /// second ([`Bernstein2::split_u`], [`Bernstein2::split_v`]): one de Casteljau split, as
    /// [`Self::quarter`] in one parameter, its levels each halving exactly and adding with one
    /// rounding, convex combinations that carry the error unchanged.
    #[must_use]
    pub fn halves(&self, along_u: bool) -> (Self, Self) {
        let (du, dv) = self.f.degrees();
        let (low, high, levels) = if along_u {
            let (l, h) = self.f.split_u(0.5);
            (l, h, du)
        } else {
            let (l, h) = self.f.split_v(0.5);
            (l, h, dv)
        };
        let err = rounded_up(self.err + gamma(levels) * self.f.max_abs_coefficient());
        (Self { f: low, err }, Self { f: high, err })
    }

    /// One half of the square along `u`: `[0, 1/2]` or `[1/2, 1]` (`du` de Casteljau levels).
    #[must_use]
    pub fn half_u(&self, upper: bool) -> Self {
        let (u0, u1) = if upper { (0.5, 1.0) } else { (0.0, 0.5) };
        let f = self.f.restrict(u0, u1, 0.0, 1.0);
        let (du, _) = f.degrees();
        let err = rounded_up(self.err + gamma(du) * self.f.max_abs_coefficient());
        Self { f, err }
    }

    /// One half of the square along `v`: `[0, 1/2]` or `[1/2, 1]` (`dv` de Casteljau levels).
    #[must_use]
    pub fn half_v(&self, upper: bool) -> Self {
        let (v0, v1) = if upper { (0.5, 1.0) } else { (0.0, 0.5) };
        let f = self.f.restrict(0.0, 1.0, v0, v1);
        let (_, dv) = f.degrees();
        let err = rounded_up(self.err + gamma(dv) * self.f.max_abs_coefficient());
        Self { f, err }
    }

    /// The polynomial on `[u0, u1] x [v0, v1]` (inside the square), reparametrised to the
    /// unit square ([`Bernstein2::restrict`]): at most two de Casteljau splits in each
    /// parameter, `2 (du + dv)` levels in all, each a convex combination `(1 - t) a + t b`
    /// rounded three times (`1 - t`, the products, the sum; `gamma(3)` of the coefficients'
    /// size) that carries the error with weights summing to within `gamma(1)` of one. The
    /// split points are rounded, so the polynomial is that on a box within a few ulps of the
    /// one asked for; a caller that must cover a box widens it by that much.
    #[must_use]
    pub fn restrict(&self, u0: f64, u1: f64, v0: f64, v1: f64) -> Self {
        let f = self.f.restrict(u0, u1, v0, v1);
        let (du, dv) = f.degrees();
        let levels = 2 * (du + dv);
        let err = rounded_up(
            self.err * (1.0 + gamma(levels))
                + gamma(3 * levels) * self.f.max_abs_coefficient().max(f.max_abs_coefficient()),
        );
        Self { f, err }
    }

    /// `self(v, u)` with the same error bound.
    #[must_use]
    pub fn transpose_uv(&self) -> Self {
        Self {
            f: self.f.transpose_uv(),
            err: self.err,
        }
    }

    /// `self(u, 1 - v)` with the same error bound.
    #[must_use]
    pub fn flip_v(&self) -> Self {
        Self {
            f: self.f.flip_v(),
            err: self.err,
        }
    }

    /// Exact quotient `self / (1 - v)` when the exact polynomial vanishes identically on `v = 1`
    /// (every `v = 1` coefficient of `self.f` is `0.0`). Each surviving coefficient is multiplied
    /// by `dv / (dv - j) <= dv`, so the carried error grows by at most `dv`, plus two roundings
    /// of the quotient.
    #[must_use]
    pub fn div_v1(&self) -> Option<Self> {
        let f = self.f.div_v1()?;
        #[allow(clippy::cast_precision_loss)]
        let dv = self.f.degrees().1 as f64;
        let err = rounded_up(dv * self.err + gamma(2) * f.max_abs_coefficient());
        Some(Self { f, err })
    }
}

/// A vector of three [`Bounded`].
pub type Bounded3 = [Bounded; 3];

/// `a . b` with its error bound, as [`dot`].
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn dot_bounded(a: &Bounded3, b: &Bounded3, bi: &Binomials) -> Result<Bounded> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    ax.mul(bx, bi)?
        .add(&ay.mul(by, bi)?, bi)?
        .add(&az.mul(bz, bi)?, bi)
}

/// `a x b` with its error bound, as [`cross`].
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn cross_bounded(a: &Bounded3, b: &Bounded3, bi: &Binomials) -> Result<Bounded3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([
        ay.mul(bz, bi)?.sub(&az.mul(by, bi)?, bi)?,
        az.mul(bx, bi)?.sub(&ax.mul(bz, bi)?, bi)?,
        ax.mul(by, bi)?.sub(&ay.mul(bx, bi)?, bi)?,
    ])
}

/// `a - b` with its error bound, as [`sub3`].
///
/// # Errors
///
/// Those of [`Bernstein2::sub`].
pub fn sub3_bounded(a: &Bounded3, b: &Bounded3, bi: &Binomials) -> Result<Bounded3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([ax.sub(bx, bi)?, ay.sub(by, bi)?, az.sub(bz, bi)?])
}

/// `a * s` with its error bound, as [`mul3`].
///
/// # Errors
///
/// Those of [`Bernstein2::mul`].
pub fn mul3_bounded(a: &Bounded3, s: &Bounded, bi: &Binomials) -> Result<Bounded3> {
    let [ax, ay, az] = a;
    Ok([ax.mul(s, bi)?, ay.mul(s, bi)?, az.mul(s, bi)?])
}

/// The componentwise first-parameter derivative with its error bound.
#[must_use]
pub fn deriv_u3_bounded(a: &Bounded3) -> Bounded3 {
    let [x, y, z] = a;
    [x.deriv_u(), y.deriv_u(), z.deriv_u()]
}

/// The componentwise second-parameter derivative with its error bound.
#[must_use]
pub fn deriv_v3_bounded(a: &Bounded3) -> Bounded3 {
    let [x, y, z] = a;
    [x.deriv_v(), y.deriv_v(), z.deriv_v()]
}

/// `a + b` componentwise with its error bound.
///
/// # Errors
///
/// Those of [`Bernstein2::add`].
pub fn add3_bounded(a: &Bounded3, b: &Bounded3, bi: &Binomials) -> Result<Bounded3> {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    Ok([ax.add(bx, bi)?, ay.add(by, bi)?, az.add(bz, bi)?])
}

/// `x * a` componentwise with its error bound.
#[must_use]
pub fn scale3_bounded(a: &Bounded3, x: f64) -> Bounded3 {
    let [ax, ay, az] = a;
    [ax.scale(x), ay.scale(x), az.scale(x)]
}

/// `a(u, 1 - v)` componentwise.
#[must_use]
pub fn flip_v3(a: &Bernstein3) -> Bernstein3 {
    let [x, y, z] = a;
    [x.flip_v(), y.flip_v(), z.flip_v()]
}

/// `a(v, u)` componentwise.
#[must_use]
pub fn transpose_uv3(a: &Bernstein3) -> Bernstein3 {
    let [x, y, z] = a;
    [x.transpose_uv(), y.transpose_uv(), z.transpose_uv()]
}

/// `a / (1 - v)` componentwise when every component vanishes on `v = 1`.
#[must_use]
pub fn div_v1_3(a: &Bernstein3) -> Option<Bernstein3> {
    let [x, y, z] = a;
    Some([x.div_v1()?, y.div_v1()?, z.div_v1()?])
}

/// `a / (1 - v)` componentwise with its error bound when every component vanishes on `v = 1`.
#[must_use]
pub fn div_v1_3_bounded(a: &Bounded3) -> Option<Bounded3> {
    let [x, y, z] = a;
    Some([x.div_v1()?, y.div_v1()?, z.div_v1()?])
}

/// The polynomials of `a`, without their bounds.
#[must_use]
pub fn unbounded3(a: Bounded3) -> Bernstein3 {
    let [x, y, z] = a;
    [x.f, y.f, z.f]
}

/// The Bernstein basis of degree `n` at the parameters `ts`: `out[k][i]` is
/// `C(n, k) ts[i]^k (1 - ts[i])^(n - k)`, for [`Bernstein2::values_on`]. `None` past
/// [`MAX_DEGREE`].
#[must_use]
pub fn basis_table<const N: usize>(n: usize, ts: &[f64; N]) -> Option<Vec<[f64; N]>> {
    if n > MAX_DEGREE {
        return None;
    }
    let mut out = Vec::new();
    let mut binom = 1.0_f64;
    for k in 0..=n {
        let mut row = [0.0; N];
        for (slot, &t) in row.iter_mut().zip(ts) {
            let (mut a, mut b) = (1.0_f64, 1.0_f64);
            for _ in 0..k {
                a *= t;
            }
            for _ in k..n {
                b *= 1.0 - t;
            }
            *slot = binom * a * b;
        }
        out.push(row);
        // C(n, k + 1) = C(n, k) (n - k) / (k + 1)
        #[allow(clippy::cast_precision_loss)] // n <= MAX_DEGREE
        {
            binom = binom * (n - k) as f64 / (k + 1) as f64;
        }
    }
    Some(out)
}

#[cfg(test)]
#[path = "bernstein_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
