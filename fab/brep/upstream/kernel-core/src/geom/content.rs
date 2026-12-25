//! Not upstream: the content digest of a geometry value, a 128-bit name for what the value
//! is (every field that decides how it evaluates, bit for bit), not which value it is.
//!
//! The kernel's operations build new geometry values as they go: a copy of each curve and
//! surface they keep, and a body read back from its flat arrays has none of the values it
//! was written from. A result worked out from a value's geometry alone is the same for any
//! value with the same content, so it can be kept by the content's digest and read back for
//! the next value that has it: the check of a body made from another meets the geometry it
//! checked before.
//!
//! Each kind writes its fields itself, destructuring its whole struct, so a field added to
//! the kind does not compile until it is written or said to change no evaluation. A kind
//! with no digest yet (curves and surfaces that hold other surfaces, volumes or caches of
//! their own, a blend's definition) answers `None`: what is worked out from it is never kept.
//! Floats are written as their bits, so `0.0` and `-0.0` differ (a value can only miss).
//! A digest names content within one process: the hasher's output is not kept anywhere.
//!
//! Upstream: none (solidcore's own).

use std::hash::{Hash, Hasher};

/// A 128-bit digest under construction: the bytes written, read as a polynomial over the
/// field of the Mersenne prime `P = 2^61 - 1` and evaluated at two fixed keys, each half of the
/// digest one evaluation.
///
/// The bytes are taken four at a time, as coefficients below `2^32`, the last ones padded with
/// zeros, and the count of bytes is the last coefficient, so two different byte strings give
/// different coefficient lists. Two lists of at most `n` coefficients that differ give a nonzero
/// difference polynomial of degree at most `n`, which has at most `n` roots in the field. For a
/// key drawn at random the two evaluate alike with probability at most `n / P`, and for two
/// independent keys at most `(n / P)^2`: under `2^-98` for contents of up to `2^12`
/// coefficients (a vertex is about 40, a large face a few thousand) and under `2^-82` up to
/// `2^20`. The keys are fixed constants, as the hasher this replaces (`SipHash` with fixed
/// keys) had: the bound holds for any contents not built from the keys themselves, which
/// geometry is not.
#[derive(Clone, Copy)]
pub struct Digest {
    acc: [u64; 2],
    /// Bytes not yet taken as a coefficient, little-endian, and their count (under 4).
    pending: u64,
    held: u32,
    /// Bytes written.
    len: u64,
}

/// A finished digest.
pub type ContentId = u128;

/// The field's prime, `2^61 - 1`.
const P: u64 = (1 << 61) - 1;

/// `a * b` mod `P` for `a, b <= P`, possibly `P` itself for a product of `0` mod `P`.
#[inline]
const fn mul_mod(a: u64, b: u64) -> u64 {
    let z = (a as u128) * (b as u128);
    // z < 2^122: z = hi * 2^61 + lo, and 2^61 = 1 mod P
    let lo = (z as u64) & P;
    let hi = (z >> 61) as u64;
    let s = lo + hi;
    if s >= P {
        s - P
    } else {
        s
    }
}

/// `z` mod `P` in `0..P` for `z < 2^123`: `hi = z >> 61 < 2^62`, `lo = z & P <= P`, so
/// `t = lo + hi < 3 * 2^61 < 2^63` never overflows `u64`, and one fold puts it below `P + 3`.
#[inline]
const fn fold123(z: u128) -> u64 {
    let lo = (z as u64) & P;
    let hi = (z >> 61) as u64;
    let t = lo + hi;
    let u = (t & P) + (t >> 61);
    if u >= P {
        u - P
    } else {
        u
    }
}

/// `x` mod `P`: `2^61 = 1` mod `P`, so the high bits fold onto the low ones.
#[inline]
const fn reduce(x: u64) -> u64 {
    let s = (x & P) + (x >> 61);
    if s >= P {
        s - P
    } else {
        s
    }
}

/// The two keys: fixed, so a digest is the same in every run, every thread and every kernel
/// (a digest is still never kept outside the process). Each is in `1..P`: the first two
/// 64-bit words of the fractional part of pi, reduced mod `P`.
const K0: u64 = 0x043f_6a88_85a3_08d4;
const K1: u64 = 0x1319_8a2e_0370_7344;
#[cfg(test)]
const KEYS: [u64; 2] = [K0, K1];

/// Powers `K^2`, `K^3`, `K^4` mod `P` for fused 2-word and 4-word Horner evaluation.
const K0_2: u64 = mul_mod(K0, K0);
const K1_2: u64 = mul_mod(K1, K1);
const K0_3: u64 = mul_mod(K0_2, K0);
const K1_3: u64 = mul_mod(K1_2, K1);
const K0_4: u64 = mul_mod(K0_2, K0_2);
const K1_4: u64 = mul_mod(K1_2, K1_2);

impl Default for Digest {
    fn default() -> Self {
        Self::new()
    }
}

impl Digest {
    /// An empty digest.
    #[inline]
    pub fn new() -> Self {
        Self {
            acc: [0; 2],
            pending: 0,
            held: 0,
            len: 0,
        }
    }

    /// Takes one coefficient (below `2^32`, or the byte count).
    #[inline]
    fn coefficient(&mut self, m: u64) {
        let [a0, a1] = self.acc;
        let b0 = mul_mod(a0, K0) + m;
        let b1 = mul_mod(a1, K1) + m;
        self.acc = [
            if b0 >= P { b0 - P } else { b0 },
            if b1 >= P { b1 - P } else { b1 },
        ];
    }

    /// Takes two coefficients `m0, m1 < 2^32` in one fused Horner step:
    /// `((acc * K + m0) * K + m1) mod P = (acc * K^2 + m0 * K + m1) mod P`.
    #[inline]
    fn two_coefficients(&mut self, m0: u64, m1: u64) {
        let [a0, a1] = self.acc;
        let m0 = u128::from(m0);
        let m1 = u128::from(m1);
        let z0 = u128::from(a0) * u128::from(K0_2) + m0 * u128::from(K0) + m1;
        let z1 = u128::from(a1) * u128::from(K1_2) + m0 * u128::from(K1) + m1;
        self.acc = [fold123(z0), fold123(z1)];
    }

    /// Takes four coefficients `m0..=m3 < 2^32` in one fused Horner step:
    /// `(acc * K^4 + m0 * K^3 + m1 * K^2 + m2 * K + m3) mod P`.
    #[inline]
    fn four_coefficients(&mut self, m0: u64, m1: u64, m2: u64, m3: u64) {
        let [a0, a1] = self.acc;
        let m0 = u128::from(m0);
        let m1 = u128::from(m1);
        let m2 = u128::from(m2);
        let m3 = u128::from(m3);
        let z0 = u128::from(a0) * u128::from(K0_4)
            + m0 * u128::from(K0_3)
            + m1 * u128::from(K0_2)
            + m2 * u128::from(K0)
            + m3;
        let z1 = u128::from(a1) * u128::from(K1_4)
            + m0 * u128::from(K1_3)
            + m1 * u128::from(K1_2)
            + m2 * u128::from(K1)
            + m3;
        self.acc = [fold123(z0), fold123(z1)];
    }

    /// Writes bytes.
    fn bytes(&mut self, mut bytes: &[u8]) {
        self.len = self.len.wrapping_add(bytes.len() as u64);
        if self.held > 0 {
            while let Some((&first, rest)) = bytes.split_first() {
                bytes = rest;
                self.pending |= u64::from(first) << (8 * self.held);
                self.held += 1;
                if self.held == 4 {
                    let m = self.pending;
                    self.coefficient(m);
                    self.pending = 0;
                    self.held = 0;
                    break;
                }
            }
        }
        if bytes.is_empty() {
            return;
        }
        let mut chunks16 = bytes.chunks_exact(16);
        for c in &mut chunks16 {
            let &[b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15] = c else {
                continue;
            };
            let m0 = u64::from(u32::from_le_bytes([b0, b1, b2, b3]));
            let m1 = u64::from(u32::from_le_bytes([b4, b5, b6, b7]));
            let m2 = u64::from(u32::from_le_bytes([b8, b9, b10, b11]));
            let m3 = u64::from(u32::from_le_bytes([b12, b13, b14, b15]));
            self.four_coefficients(m0, m1, m2, m3);
        }
        let mut chunks8 = chunks16.remainder().chunks_exact(8);
        for c in &mut chunks8 {
            let &[b0, b1, b2, b3, b4, b5, b6, b7] = c else {
                continue;
            };
            let m0 = u64::from(u32::from_le_bytes([b0, b1, b2, b3]));
            let m1 = u64::from(u32::from_le_bytes([b4, b5, b6, b7]));
            self.two_coefficients(m0, m1);
        }
        let mut chunks4 = chunks8.remainder().chunks_exact(4);
        for c in &mut chunks4 {
            let &[b0, b1, b2, b3] = c else {
                continue;
            };
            self.coefficient(u64::from(u32::from_le_bytes([b0, b1, b2, b3])));
        }
        for &x in chunks4.remainder() {
            self.pending |= u64::from(x) << (8 * self.held);
            self.held += 1;
        }
    }

    /// Writes a 32-bit word (little-endian bytes, whatever alignment `held` is in).
    #[inline]
    pub(crate) fn u32(&mut self, x: u32) {
        self.len = self.len.wrapping_add(4);
        let w = u64::from(x);
        if self.held == 0 {
            self.coefficient(w);
        } else {
            let shift = 8 * self.held;
            let rem = 32 - shift;
            let m = self.pending | ((w << shift) & 0xffff_ffff);
            self.pending = w >> rem;
            self.coefficient(m);
        }
    }

    /// Writes a 64-bit word (little-endian bytes, whatever alignment `held` is in).
    #[inline]
    pub(crate) fn u64(&mut self, x: u64) {
        self.len = self.len.wrapping_add(8);
        if self.held == 0 {
            self.two_coefficients(x & 0xffff_ffff, x >> 32);
        } else {
            let shift = 8 * self.held;
            let rem = 32 - shift;
            let m0 = self.pending | ((x << shift) & 0xffff_ffff);
            let m1 = (x >> rem) & 0xffff_ffff;
            self.pending = x >> (rem + 32);
            self.two_coefficients(m0, m1);
        }
    }

    /// Writes a 128-bit word (little-endian bytes, whatever alignment `held` is in).
    #[inline]
    pub(crate) fn u128(&mut self, x: u128) {
        self.len = self.len.wrapping_add(16);
        let lo = x as u64;
        let hi = (x >> 64) as u64;
        if self.held == 0 {
            self.four_coefficients(lo & 0xffff_ffff, lo >> 32, hi & 0xffff_ffff, hi >> 32);
        } else {
            let shift = 8 * self.held;
            let rem = 32 - shift;
            let m0 = self.pending | ((lo << shift) & 0xffff_ffff);
            let m1 = (lo >> rem) & 0xffff_ffff;
            let p1 = lo >> (rem + 32);
            let m2 = p1 | ((hi << shift) & 0xffff_ffff);
            let m3 = (hi >> rem) & 0xffff_ffff;
            self.pending = hi >> (rem + 32);
            self.four_coefficients(m0, m1, m2, m3);
        }
    }

    /// Writes a count or an index.
    #[inline]
    pub(crate) fn usize(&mut self, x: usize) {
        self.u64(x as u64);
    }

    /// Writes a flag.
    #[inline]
    pub(crate) fn bool(&mut self, x: bool) {
        self.u64(u64::from(x));
    }

    /// Writes a float, bit for bit.
    #[inline]
    pub(crate) fn f64(&mut self, x: f64) {
        self.u64(x.to_bits());
    }

    /// Writes floats, their count first.
    pub(crate) fn f64s(&mut self, xs: &[f64]) {
        self.usize(xs.len());
        let mut pairs = xs.chunks_exact(2);
        for pair in &mut pairs {
            let &[a, b] = pair else {
                continue;
            };
            let lo = u128::from(a.to_bits());
            let hi = u128::from(b.to_bits());
            self.u128(lo | (hi << 64));
        }
        for &x in pairs.remainder() {
            self.f64(x);
        }
    }

    /// Writes a tag naming what follows, so two kinds with the same fields differ.
    #[inline]
    pub(crate) fn tag(&mut self, t: u64) {
        self.u64(t);
    }

    /// Writes any value whose `Hash` writes all of it (a field-less enum, an integer).
    #[inline]
    pub(crate) fn hashed(&mut self, v: &impl Hash) {
        v.hash(self);
    }

    /// The digest.
    #[inline]
    pub(crate) fn finish(&self) -> ContentId {
        let mut d = *self;
        if d.held > 0 {
            let m = d.pending;
            d.coefficient(m);
        }
        // the byte count, below P for any real content
        d.coefficient(reduce(d.len));
        let [a, b] = d.acc.map(|x| if x >= P { x - P } else { x });
        (u128::from(a) << 64) | u128::from(b)
    }
}

/// The digest takes what a value's `Hash` writes as bytes ([`Digest::hashed`]).
impl Hasher for Digest {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        self.bytes(bytes);
    }

    #[inline]
    fn write_u8(&mut self, x: u8) {
        self.len = self.len.wrapping_add(1);
        self.pending |= u64::from(x) << (8 * self.held);
        self.held += 1;
        if self.held == 4 {
            let m = self.pending;
            self.coefficient(m);
            self.pending = 0;
            self.held = 0;
        }
    }

    #[inline]
    fn write_u32(&mut self, x: u32) {
        #[cfg(target_endian = "little")]
        self.u32(x);
        #[cfg(target_endian = "big")]
        self.bytes(&x.to_ne_bytes());
    }

    #[inline]
    fn write_u64(&mut self, x: u64) {
        #[cfg(target_endian = "little")]
        self.u64(x);
        #[cfg(target_endian = "big")]
        self.bytes(&x.to_ne_bytes());
    }

    #[inline]
    fn write_u128(&mut self, x: u128) {
        #[cfg(target_endian = "little")]
        self.u128(x);
        #[cfg(target_endian = "big")]
        self.bytes(&x.to_ne_bytes());
    }

    #[inline]
    fn write_usize(&mut self, x: usize) {
        #[cfg(all(target_endian = "little", target_pointer_width = "64"))]
        self.u64(x as u64);
        #[cfg(all(target_endian = "little", target_pointer_width = "32"))]
        self.u32(x as u32);
        #[cfg(not(all(
            target_endian = "little",
            any(target_pointer_width = "64", target_pointer_width = "32")
        )))]
        self.bytes(&x.to_ne_bytes());
    }

    /// Not a digest: the low half of one, for the `Hasher` contract.
    fn finish(&self) -> u64 {
        Digest::finish(self) as u64
    }
}

impl std::fmt::Write for Digest {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes(s.as_bytes());
        Ok(())
    }
}

/// A value with a content digest: writes its content into `d`, or answers `None` for a
/// value that has none (see the module docs).
pub trait Content {
    /// Writes the value's content into `d`; `None` for a value that has no digest.
    fn content(&self, d: &mut Digest) -> Option<()>;
}

impl Content for crate::geom::vector3d::Vec3 {
    fn content(&self, d: &mut Digest) -> Option<()> {
        let Self { x, y, z } = *self;
        d.f64(x);
        d.f64(y);
        d.f64(z);
        Some(())
    }
}

impl Content for crate::geom::vector2d::Vec2 {
    fn content(&self, d: &mut Digest) -> Option<()> {
        let Self { x, y } = *self;
        d.f64(x);
        d.f64(y);
        Some(())
    }
}

impl Content for crate::nurbs::math::CPoint {
    fn content(&self, d: &mut Digest) -> Option<()> {
        let Self { x, y, z, w } = *self;
        d.f64(x);
        d.f64(y);
        d.f64(z);
        d.f64(w);
        Some(())
    }
}

impl<T: Content + ?Sized> Content for &T {
    fn content(&self, d: &mut Digest) -> Option<()> {
        (**self).content(d)
    }
}

impl<T: Content> Content for Option<T> {
    fn content(&self, d: &mut Digest) -> Option<()> {
        d.bool(self.is_some());
        self.as_ref().map_or(Some(()), |v| v.content(d))
    }
}

impl<T: Content> Content for [T] {
    fn content(&self, d: &mut Digest) -> Option<()> {
        d.usize(self.len());
        for v in self {
            v.content(d)?;
        }
        Some(())
    }
}

/// The digest of `v`, `None` when it has none.
pub(crate) fn content_id(v: &impl Content) -> Option<ContentId> {
    let mut d = Digest::new();
    v.content(&mut d)?;
    Some(d.finish())
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
