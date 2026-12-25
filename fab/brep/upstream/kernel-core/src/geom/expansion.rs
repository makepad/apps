//! Error-free arithmetic on doubles: a value is an expansion, a sum of doubles whose
//! components do not overlap (Shewchuk's grow-expansion), so sums and products of doubles
//! are held without rounding and a value's sign is read off exactly (an expansion is zero
//! exactly when every component is).
//!
//! A sum (`two_sum`) is error-free at any magnitude short of overflow, which leaves an
//! infinite or NaN component, never a zero. A product (`product`) is error-free only in
//! range: a product that could underflow, or of a subnormal or non-finite factor, is
//! `None`, and so is every value built from it. A caller reads `None` as not shown zero.
//! The sign-only [`diff_products_sign`] instead compares integer significands and
//! exponents, so it covers every finite double, including subnormals and products
//! outside the double range, without changing the expansion products' range contract.
//!
//! Upstream: none (Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast
//! Robust Geometric Predicates", 1997; moved here from the local operation's private
//! module).
//!
//! Deviations: out-of-range products are `None` rather than an inexact value. Zero
//! components are eliminated in-place during grow-expansion (Shewchuk 1997, Theorem 12)
//! while preserving exact non-overlapping sums. `two_sum` takes Dekker's `Fast2Sum` when
//! Knuth's `s - a` overflows under a finite sum. No recursion. Shared by the local
//! operation's exact plane and axis tests and the native affine trim's exact corner products.

use crate::math::Vec3;

/// `2^-968`: the least rounded product of two normal doubles whose rounding error
/// `fma(a, b, -a b)` is exact. The error is a multiple of `ulp(a) ulp(b) =
/// 2^(ea + eb - 104)` (`ea`, `eb` the exponents) of at most 53 bits, so exact when
/// that unit is not below the least subnormal `2^-1074`, `ea + eb >= -970`; a rounded
/// product of at least `2^-968` has `|a b| > 2^-969` and, as `|a b| < 2^(ea + eb + 2)`,
/// `ea + eb >= -970`.
const LEAST_EXACT_PRODUCT: f64 = f64::MIN_POSITIVE * 18_014_398_509_481_984.0;

/// `a + b` as `(s, e)`: `s = fl(a + b)` and its rounding error (Knuth's `TwoSum`).
///
/// Whenever `s` is finite, so is `e`, and `s + e = a + b` exactly. Knuth's `s - a` can
/// round past `f64::MAX` while `s` itself is finite (`a = -3 * 2^970`, `b = f64::MAX`:
/// `s - a` is the tie `f64::MAX + 2^970`, which rounds to infinity), so that case takes
/// Dekker's `Fast2Sum` with the larger magnitude first, whose `s - big` is exact.
#[inline]
pub fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bb = s - a;
    let e = (a - (s - bb)) + (b - bb);
    if e.is_finite() || !s.is_finite() {
        return (s, e);
    }
    let (big, small) = if a.abs() >= b.abs() { (a, b) } else { (b, a) };
    (s, small - (s - big))
}

/// `a b` as `(err, prod)` on the stack without allocating: `(0.0, 0.0)` when either factor
/// is zero (and both are finite), or the exact residual and rounded product when both
/// are normal and `|p| >= LEAST_EXACT_PRODUCT`. The residual is exact on either the
/// guarded wasm32 split route or the fused-multiply-add route. `None` out of range.
#[inline]
pub(crate) fn product_pair(a: f64, b: f64) -> Option<(f64, f64)> {
    if a == 0.0 || b == 0.0 {
        return (a.is_finite() && b.is_finite()).then_some((0.0, 0.0));
    }
    let p = a * b;
    let in_range =
        a.is_normal() && b.is_normal() && p.is_finite() && p.abs() >= LEAST_EXACT_PRODUCT;
    in_range.then(|| (product_residual(a, b, p), p))
}

/// On wasm32, use Dekker's error-free product of Veltkamp halves when
/// its intermediate products are safe. The public exactness guard above
/// still governs admission; other admitted products use fused multiply-add.
/// Scalar WebAssembly has no FMA instruction. Rust's `mul_add` remains fused
/// there in software, including the fallback outside the splitter range.
/// See Ogita, Rump and Oishi (2005), Algorithms 3.2–3.3.
/// The guard follows [scx-num's `two_prod`][scx-two-prod], Copyright (c) 2026
/// The solidcorex contributors (Apache-2.0).
///
/// [scx-two-prod]: https://github.com/tangency-labs/scx/blob/8fe861b6317db167223b090053735926599506b3/crates/scx-num/src/eft.rs#L37-L143
#[inline]
fn product_residual(a: f64, b: f64, p: f64) -> f64 {
    #[cfg(target_arch = "wasm32")]
    if split_product_is_safe(a, b) {
        let (a_hi, a_lo) = split_factor(a);
        let (b_hi, b_lo) = split_factor(b);
        let e = a_lo * b_lo - (((p - a_hi * b_hi) - a_lo * b_hi) - a_hi * b_lo);
        return e + 0.0; // Match the fused residual's positive exact zero.
    }
    a.mul_add(b, -p)
}

/// Exponent fields 1..=2018 mean normal factors below 2^996, so the
/// splitter cannot overflow. A field sum of 1078..=3065 places the
/// exact product in [2^-968, 2^1021). The product lattice spacing is
/// at least 2^-1072 (52 fraction bits per factor), so nonzero split
/// terms and residuals cannot round to zero. With the upper limit the
/// split factors and their products leave exponent headroom.
#[cfg(target_arch = "wasm32")]
#[inline]
fn split_product_is_safe(a: f64, b: f64) -> bool {
    let exp = |x: f64| (x.to_bits() >> 52) & 0x7ff;
    let ea = exp(a);
    let eb = exp(b);
    (1..=2018).contains(&ea) && (1..=2018).contains(&eb) && (1078..=3065).contains(&(ea + eb))
}

#[cfg(target_arch = "wasm32")]
#[inline]
fn split_factor(x: f64) -> (f64, f64) {
    let wide = 134_217_729.0 * x; // 2^27 + 1
    let high = wide - (wide - x);
    (high, x - high)
}

/// Error-free floating product as `(rounded, error)`, or `None` outside
/// the normal-input, underflow-safe range of the shared product transform.
#[must_use]
pub fn two_product(a: f64, b: f64) -> Option<(f64, f64)> {
    product_pair(a, b).map(|(error, rounded)| (rounded, error))
}

/// Compensated dot product of pairs of entries, following Ogita, Rump and
/// Oishi (2005), §4.3. This is an estimate, not a certified sign predicate.
#[must_use]
pub fn dot2(x: &[f64], y: &[f64]) -> f64 {
    let (mut p, mut s) = (0.0_f64, 0.0_f64);
    for (&a, &b) in x.iter().zip(y) {
        let h = a * b;
        let (q, e) = two_sum(p, h);
        p = q;
        s += e + a.mul_add(b, -h);
    }
    p + s
}

/// Adds scalar `b` into expansion `acc` in place (Shewchuk's Grow-Expansion with zero
/// elimination): exact sum preserved, non-overlapping components, zero intermediate heap
/// allocations.
#[inline]
pub(crate) fn grow_into(acc: &mut Vec<f64>, b: f64) {
    if b == 0.0 {
        return;
    }
    let mut q = b;
    let mut write = 0usize;
    let len = acc.len();
    for read in 0..len {
        let Some(&c) = acc.get(read) else {
            break;
        };
        if c == 0.0 {
            continue;
        }
        let (s, err) = two_sum(q, c);
        if err != 0.0 {
            if let Some(slot) = acc.get_mut(write) {
                *slot = err;
            }
            write += 1;
        }
        q = s;
    }
    acc.truncate(write);
    if q != 0.0 {
        acc.push(q);
    }
}

/// Adds every non-zero component of `f` into `acc` in place.
#[inline]
pub(crate) fn add_into(acc: &mut Vec<f64>, f: &[f64]) {
    for &c in f {
        grow_into(acc, c);
    }
}

/// Subtracts every non-zero component of `f` from `acc` in place.
#[inline]
pub(crate) fn sub_into(acc: &mut Vec<f64>, f: &[f64]) {
    for &c in f {
        grow_into(acc, -c);
    }
}

/// Adds `b` into `acc` in place with zero elimination, returning `None` if `b` is not finite
/// or if any intermediate sum overflows to a non-finite value.
#[inline]
pub(crate) fn grow_into_checked(acc: &mut Vec<f64>, b: f64) -> Option<()> {
    if !b.is_finite() {
        return None;
    }
    if b == 0.0 {
        return Some(());
    }
    let mut q = b;
    let mut write = 0usize;
    let n = acc.len();
    for read in 0..n {
        let Some(&c) = acc.get(read) else {
            break;
        };
        if c == 0.0 {
            continue;
        }
        let (s, err) = two_sum(q, c);
        if !s.is_finite() || !err.is_finite() {
            return None;
        }
        if err != 0.0 {
            if let Some(slot) = acc.get_mut(write) {
                *slot = err;
            }
            write += 1;
        }
        q = s;
    }
    acc.truncate(write);
    if q != 0.0 {
        acc.try_reserve(1).ok()?;
        acc.push(q);
    }
    Some(())
}

/// Adds `e * b` into `acc` in place without allocating intermediate expansions.
#[inline]
pub(crate) fn add_scaled_into(acc: &mut Vec<f64>, e: &[f64], b: f64) -> Option<()> {
    if !b.is_finite() {
        return None;
    }
    if b == 0.0 {
        return e.iter().all(|c| c.is_finite()).then_some(());
    }
    for &c in e {
        let (err, prod) = product_pair(c, b)?;
        grow_into_checked(acc, err)?;
        grow_into_checked(acc, prod)?;
    }
    Some(())
}

/// Adds `e * f` into `acc` in place without allocating intermediate expansions.
#[inline]
pub(crate) fn add_mul_into(acc: &mut Vec<f64>, e: &[f64], f: &[f64]) -> Option<()> {
    for &b in f {
        add_scaled_into(acc, e, b)?;
    }
    Some(())
}

/// `e + f` as an expansion.
pub fn add(e: &[f64], f: &[f64]) -> Vec<f64> {
    let mut acc = Vec::new();
    let _ = acc.try_reserve(e.len().saturating_add(f.len()));
    for &c in e {
        if c != 0.0 {
            acc.push(c);
        }
    }
    add_into(&mut acc, f);
    acc
}

/// `e - f` as an expansion.
pub fn sub(e: &[f64], f: &[f64]) -> Vec<f64> {
    let mut acc = Vec::new();
    let _ = acc.try_reserve(e.len().saturating_add(f.len()));
    for &c in e {
        if c != 0.0 {
            acc.push(c);
        }
    }
    sub_into(&mut acc, f);
    acc
}

/// `a b` as an expansion: the product and its rounding error, `fma(a, b, -p)`; zero
/// exactly when `a` or `b` is. `None` out of range: `a` or `b` subnormal or not
/// finite, or the rounded product not finite or below [`LEAST_EXACT_PRODUCT`] (where
/// the error, or the product itself, could underflow).
pub fn product(a: f64, b: f64) -> Option<Vec<f64>> {
    if a == 0.0 || b == 0.0 {
        return (a.is_finite() && b.is_finite()).then(|| vec![0.0]);
    }
    let (err, p) = product_pair(a, b)?;
    Some(vec![err, p])
}

/// `e b` as an expansion: each component's product, summed.
pub fn scale(e: &[f64], b: f64) -> Option<Vec<f64>> {
    if !b.is_finite() {
        return None;
    }
    if b == 0.0 {
        return e.iter().all(|c| c.is_finite()).then(Vec::new);
    }
    let mut acc = Vec::new();
    acc.try_reserve(e.len().saturating_mul(2)).ok()?;
    add_scaled_into(&mut acc, e, b)?;
    Some(acc)
}

/// The exact sign of `a1 * b1 - a2 * b2`: `-1`, `0` or `1`, or `None` only for
/// non-finite factors. No floating-point products or differences are formed.
/// Each finite factor is an integer of at most 53 bits times a power of two;
/// their integer product fits in 106 bits. For nonzero products, the leading-bit
/// exponent followed by the left-aligned significand orders magnitudes exactly.
pub(crate) fn diff_products_sign(a1: f64, b1: f64, a2: f64, b2: f64) -> Option<i32> {
    cad_geom::exact::diff_products_sign(a1, b1, a2, b2)
}

fn significand_exponent(value: f64) -> (u64, i32) {
    cad_geom::exact::significand_exponent(value)
}

/// Exact orientation of three finite binary64 points, including a zero area.
/// Products of exact coordinate differences reuse the two-product comparison.
pub(crate) fn orient2d_sign(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<std::cmp::Ordering> {
    if a.into_iter().chain(b).chain(c).any(|x| !x.is_finite()) {
        return None;
    }
    let [(bx, e0), (by, e1), (cx, e2), (cy, e3)] = [
        two_sum(b[0], -a[0]),
        two_sum(b[1], -a[1]),
        two_sum(c[0], -a[0]),
        two_sum(c[1], -a[1]),
    ];
    if [e0, e1, e2, e3] == [0.0; 4] {
        return diff_products_sign(bx, cy, by, cx).map(|sign| sign.cmp(&0));
    }
    // A finite f64 is an integer times 2^-1074. In units of 2^-2148 a
    // product fits 4196 bits; adding six magnitudes needs at most 4199.
    // 66 little-endian u64 words cover both sums with no dynamic allocation.
    let mut positive = [0u64; 66];
    let mut negative = [0u64; 66];
    for (p, q) in [(a, b), (b, c), (c, a)] {
        for (x, y, subtract) in [(p[0], q[1], false), (p[1], q[0], true)] {
            let (mx, ex) = significand_exponent(x);
            let (my, ey) = significand_exponent(y);
            let product = u128::from(mx) * u128::from(my);
            let words = if x.is_sign_negative() ^ y.is_sign_negative() ^ subtract {
                &mut negative
            } else {
                &mut positive
            };
            let offset = (ex + ey + 2148) as usize;
            for (i, part) in [product as u64, (product >> 64) as u64]
                .into_iter()
                .enumerate()
            {
                let mut carry = u128::from(part) << (offset % 64);
                for word in words.iter_mut().skip(offset / 64 + i) {
                    if carry == 0 {
                        break;
                    }
                    carry += u128::from(*word);
                    *word = carry as u64;
                    carry >>= 64;
                }
            }
        }
    }
    Some(positive.iter().rev().cmp(negative.iter().rev()))
}

/// `a1 * b1 - a2 * b2` as an expansion without intermediate allocations.
#[inline]
fn diff_products(a1: f64, b1: f64, a2: f64, b2: f64) -> Option<Vec<f64>> {
    let (e1, p1) = product_pair(a1, b1)?;
    let (e2, p2) = product_pair(a2, b2)?;
    let mut acc = Vec::new();
    acc.try_reserve(4).ok()?;
    grow_into_checked(&mut acc, e1)?;
    grow_into_checked(&mut acc, p1)?;
    grow_into_checked(&mut acc, -e2)?;
    grow_into_checked(&mut acc, -p2)?;
    Some(acc)
}

/// `u × v`, each component an expansion.
pub fn cross(u: Vec3, v: Vec3) -> Option<[Vec<f64>; 3]> {
    Some([
        diff_products(u.y, v.z, u.z, v.y)?,
        diff_products(u.z, v.x, u.x, v.z)?,
        diff_products(u.x, v.y, u.y, v.x)?,
    ])
}

/// `u · v` as an expansion.
pub fn dot(u: Vec3, v: Vec3) -> Option<Vec<f64>> {
    let (ex, px) = product_pair(u.x, v.x)?;
    let (ey, py) = product_pair(u.y, v.y)?;
    let (ez, pz) = product_pair(u.z, v.z)?;
    let mut acc = Vec::new();
    acc.try_reserve(6).ok()?;
    grow_into_checked(&mut acc, ex)?;
    grow_into_checked(&mut acc, px)?;
    grow_into_checked(&mut acc, ey)?;
    grow_into_checked(&mut acc, py)?;
    grow_into_checked(&mut acc, ez)?;
    grow_into_checked(&mut acc, pz)?;
    Some(acc)
}

/// `det(a, b, c) = (a × b) · c` as an expansion.
pub fn det3(a: Vec3, b: Vec3, c: Vec3) -> Option<Vec<f64>> {
    let [x, y, z] = cross(a, b)?;
    let mut acc = Vec::new();
    acc.try_reserve(12).ok()?;
    add_scaled_into(&mut acc, &x, c.x)?;
    add_scaled_into(&mut acc, &y, c.y)?;
    add_scaled_into(&mut acc, &z, c.z)?;
    Some(acc)
}

/// Whether the expansion is zero exactly.
pub fn is_zero(e: &[f64]) -> bool {
    e.iter().all(|&c| c == 0.0)
}

/// The expansion's exact sign: `-1`, `0` or `1`. The components do not overlap and
/// are stored least significant first, so the most significant non-zero one's sign
/// is the value's.
pub fn sign(e: &[f64]) -> i32 {
    match e.iter().rev().find(|&&c| c != 0.0) {
        Some(c) if *c > 0.0 => 1,
        Some(_) => -1,
        None => 0,
    }
}

/// The expansion's value as a double, rounded by summing its components from the most
/// significant down. Not correctly rounded and not canonical: a partial sum can
/// round, and a later component's contribution can then be lost (non-overlapping
/// components can straddle a tie). With `r` non-zero components and no intermediate
/// overflow the error is at most `gamma_(r-1) * sum |e|`, where
/// `gamma_j = j u / (1 - j u)` and `u = 2^-53`; adding a zero is exact, and an exact
/// sum of doubles is a multiple of the least subnormal, so the fold itself has no
/// subnormal underflow. Callers use it for a quotient or a displacement, a
/// rounding-level estimate, and read exactness from [`is_zero`] and [`sign`], never
/// from this value.
pub fn to_f64(e: &[f64]) -> f64 {
    e.iter().rev().fold(0.0, |sum, &c| sum + c)
}

#[cfg(test)]
#[path = "expansion_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
