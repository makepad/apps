//! Planned radix-2 DFT of a real, power-of-two record. The first two stages
//! use only real input. The last stage computes the displayed half spectrum.
use std::sync::OnceLock;

struct Plan {
    reversed: Vec<usize>,
    // A stage of width 2*h reads its h twiddles contiguously from h..2*h.
    cos: Vec<f64>,
    sin: Vec<f64>,
}

/// The shortest transform with a plan, which USB audio uses.
pub(crate) const SHORTEST: usize = 8192;

impl Plan {
    fn for_size(n: usize) -> &'static Self {
        const SIZES: usize = (super::MAX_POINTS / SHORTEST).ilog2() as usize + 1;
        static PLANS: [OnceLock<Plan>; SIZES] = [const { OnceLock::new() }; SIZES];
        debug_assert!(n.is_power_of_two() && (SHORTEST..=super::MAX_POINTS).contains(&n));
        let slot = (n / SHORTEST).ilog2() as usize;
        PLANS[slot].get_or_init(|| Self::new(n))
    }

    fn new(n: usize) -> Self {
        let quarter = n / 4;
        let shift = usize::BITS - quarter.trailing_zeros();
        let reversed = (0..quarter).map(|i| i.reverse_bits() >> shift).collect();
        let mut cos = vec![0.; n];
        let mut sin = vec![0.; n];
        let mut half = 1;
        while half < n {
            let angle = -std::f64::consts::PI / half as f64;
            let (s, c) = (angle.sin(), angle.cos());
            let (mut re, mut im) = (1., 0.);
            // Match the recursive transform's twiddle recurrence, including
            // its rounding in deep nulls. Build it once for all channels.
            for k in half..2 * half {
                (cos[k], sin[k]) = (re, im);
                (re, im) = (re * c - im * s, re * s + im * c);
            }
            half *= 2;
        }
        Self { reversed, cos, sin }
    }
}

#[derive(Default)]
pub(crate) struct RealFft {
    real: Vec<f32>,
    imag: Vec<f32>,
}

impl RealFft {
    /// Unnormalized |X[k]|² for k = 1 through N/2 − 1 in frequency order.
    /// The caller measures calibrated DC and Nyquist before windowing.
    pub(crate) fn interior_powers(&mut self, input: &[f32]) -> impl Iterator<Item = f64> + '_ {
        let n = input.len();
        let plan = Plan::for_size(n);
        self.real.resize(n, 0.);
        self.imag.resize(n, 0.);

        // Bit reversal interleaves four quarters of the real input. Fuse the
        // width-2 and width-4 butterflies into that first load. Keep the
        // reference's cos(-π/2) factor even when a neighboring bin cancels.
        let (first, second) = input.split_at(n / 2);
        let (q0, q1) = first.split_at(n / 4);
        let (q2, q3) = second.split_at(n / 4);
        for ((re, im), &j) in self.real.chunks_exact_mut(4)
            .zip(self.imag.chunks_exact_mut(4)).zip(&plan.reversed)
        {
            let even_sum = q0[j] + q2[j];
            let even_diff = q0[j] - q2[j];
            let odd_sum = q1[j] + q3[j];
            let odd_diff = q1[j] - q3[j];
            let rotated_re = f64::from(odd_diff) * plan.cos[3];
            re[0] = even_sum + odd_sum;
            re[1] = (f64::from(even_diff) + rotated_re) as f32;
            re[2] = even_sum - odd_sum;
            re[3] = (f64::from(even_diff) - rotated_re) as f32;
            im.copy_from_slice(&[0., -odd_diff, 0., odd_diff]);
        }

        // Split arrays and contiguous twiddles, as in audio_encode's MDCT,
        // let the compiler vectorize the butterflies. Each f64 butterfly
        // rounds to f32 once per stage, as the original DSO transform did.
        let mut width = 8;
        while width < n {
            let half = width / 2;
            let cos = &plan.cos[half..width];
            let sin = &plan.sin[half..width];
            for (re, im) in self.real.chunks_exact_mut(width).zip(self.imag.chunks_exact_mut(width)) {
                let (lo_re, hi_re) = re.split_at_mut(half);
                let (lo_im, hi_im) = im.split_at_mut(half);
                for k in 0..half {
                    let (a, b) = (f64::from(hi_re[k]), f64::from(hi_im[k]));
                    let (r, i) = (a * cos[k] - b * sin[k], a * sin[k] + b * cos[k]);
                    let (x, y) = (f64::from(lo_re[k]), f64::from(lo_im[k]));
                    (lo_re[k], hi_re[k]) = ((x + r) as f32, (x - r) as f32);
                    (lo_im[k], hi_im[k]) = ((y + i) as f32, (y - i) as f32);
                }
            }
            width *= 2;
        }

        let half = n / 2;
        (1..half).map(move |k| {
            let hi = half + k;
            let (a, b) = (f64::from(self.real[hi]), f64::from(self.imag[hi]));
            let (r, i) = (a * plan.cos[hi] - b * plan.sin[hi], a * plan.sin[hi] + b * plan.cos[hi]);
            let re = f64::from((f64::from(self.real[k]) + r) as f32);
            let im = f64::from((f64::from(self.imag[k]) + i) as f32);
            re * re + im * im
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_widgets::makepad_platform::complex::{cf32, fft_f32_recursive_pow2_forward};

    #[test]
    fn every_interior_bin_matches_the_reference_including_padded_records_and_deep_nulls() {
        let mut fft = RealFft::default();
        for (n, used) in [(8192, 8192), (16_384, 4093), (32_768, 32_768), (32_768, 16_384), (16_384, 2)] {
            let mut input = vec![0.; n];
            for (i, v) in input[..used].iter_mut().enumerate() {
                let angle = std::f64::consts::TAU * i as f64 / used as f64;
                *v = ((17. * angle).cos() + 0.000_01 * (211. * angle).sin()) as f32;
            }
            let mut reference: Vec<_> = input.iter().map(|&v| cf32(v, 0.)).collect();
            let mut scratch = vec![cf32(0., 0.); n];
            fft_f32_recursive_pow2_forward(&mut reference, &mut scratch);
            let expected = &reference[1..n / 2];
            let powers: Vec<_> = fft.interior_powers(&input).collect();
            assert_eq!(powers.len(), expected.len());
            for (k, (power, value)) in powers.iter().zip(expected).enumerate() {
                let (re, im) = (f64::from(value.re), f64::from(value.im));
                assert_eq!(*power, re * re + im * im, "FFT {n} bin {}", k + 1);
            }
        }
    }
}
