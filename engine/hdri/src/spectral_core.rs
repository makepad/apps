//! First-principles spectral radiometry, atmospheric scattering, quadrature,
//! and directional sampling utilities for pure-Rust (`std`-only) rendering.
//!
//! Includes:
//! - Analytic piecewise-asymmetric Gaussian fit to the CIE 1931 2-degree standard
//!   observer (Wyman, Sloan & Shirley 2013).
//! - Planck blackbody spectral radiance using exact CODATA SI constants.
//! - Analytic sum-of-Gaussians model for the ozone (O3) Chappuis visible absorption band.
//! - First-principles molecular Rayleigh scattering from Peck & Reeder (1972) dry-air
//!   refractivity, Bates (1984) / Bodhaine et al. (1999) King depolarization factor, and
//!   ideal gas number density.
//! - Spectral-to-linear Rec.709 conversion matrix normalized to unit white response,
//!   with generic caller-supplied observer/illuminant injection.
//! - Composite 2-point Gauss-Legendre quadrature (uniform and quadratic-warped) and
//!   adaptive Simpson quadrature with Richardson extrapolation.
//! - Numerically stable step transmittance weight `(1 - exp(-tau)) / tau`.
//! - Rayleigh, Cornette-Shanks, two-lobe, and three-lobe aerosol phase functions.
//! - Golden-angle Fibonacci lattice samplers on the unit sphere and `+Y` hemisphere.

use std::f64::consts::PI;

pub const SPECTRAL_BANDS: usize = 8;
pub const BAND_WIDTH_NM: f64 = 40.0;
pub const BAND_CENTERS_NM: [f64; SPECTRAL_BANDS] =
    [400.0, 440.0, 480.0, 520.0, 560.0, 600.0, 640.0, 680.0];
pub const SPECTRAL_MIN_NM: f64 = 380.0;
pub const SPECTRAL_MAX_NM: f64 = 700.0;
pub const SOLAR_TEMPERATURE_K: f64 = 5778.0;
/// Standard US atmosphere sea-level reference temperature (15 C) in kelvin.
pub const STD_SEA_LEVEL_TEMP_K: f64 = 288.15;
/// Standard US atmosphere sea-level reference pressure in pascals.
pub const STD_SEA_LEVEL_PRESSURE_PA: f64 = 101_325.0;
pub const DOBSON_UNIT_M2: f64 = 2.687e20;

/// Exact CODATA SI defining constants.
const PLANCK_H: f64 = 6.62607015e-34; // J * s
const SPEED_OF_LIGHT_C: f64 = 2.99792458e8; // m / s
const BOLTZMANN_K: f64 = 1.380649e-23; // J / K

/// Default panel count per spectral band for composite 2-point Gauss-Legendre integration.
const BAND_QUADRATURE_PANELS: usize = 16;

/// Asymmetric Gaussian lobe with inverse widths `t1` (below `mu`) and `t2` (at or above `mu`).
#[inline]
fn asymmetric_gaussian(x: f64, mu: f64, t1: f64, t2: f64) -> f64 {
    let t = if x < mu { t1 } else { t2 } * (x - mu);
    (-0.5 * t * t).exp()
}

/// Continuous piecewise-asymmetric Gaussian fit (Wyman, Sloan & Shirley 2013) to the
/// CIE 1931 2-degree color-matching functions `x_bar`, `y_bar`, `z_bar`.
///
/// Returns `[0.0; 3]` outside `[380, 700]` nm or for non-finite inputs.
/// Clamped strictly non-negative everywhere on `[380, 700]` nm.
pub fn cie_xyz_analytic(wavelength_nm: f64) -> [f64; 3] {
    if !wavelength_nm.is_finite()
        || wavelength_nm < SPECTRAL_MIN_NM
        || wavelength_nm > SPECTRAL_MAX_NM
    {
        return [0.0; 3];
    }

    let x_bar = 1.056 * asymmetric_gaussian(wavelength_nm, 599.8, 0.0264, 0.0323)
        + 0.362 * asymmetric_gaussian(wavelength_nm, 442.0, 0.0624, 0.0374)
        - 0.065 * asymmetric_gaussian(wavelength_nm, 501.1, 0.0490, 0.0382);

    let y_bar = 0.821 * asymmetric_gaussian(wavelength_nm, 568.8, 0.0213, 0.0247)
        + 0.286 * asymmetric_gaussian(wavelength_nm, 530.9, 0.0613, 0.0322);

    let z_bar = 1.217 * asymmetric_gaussian(wavelength_nm, 437.0, 0.0845, 0.0278)
        + 0.681 * asymmetric_gaussian(wavelength_nm, 459.0, 0.0385, 0.0725);

    [x_bar.max(0.0), y_bar.max(0.0), z_bar.max(0.0)]
}

/// Planck blackbody spectral radiance `B_lambda(lambda, T)` in `W / (m^2 * sr * m)`.
///
/// Uses exact CODATA SI constants and `exp_m1` for precision in the Rayleigh-Jeans limit.
/// Returns `0.0` for non-positive or non-finite inputs, or when the exponent overflows.
pub fn planck_spectral_radiance(wavelength_nm: f64, temp_k: f64) -> f64 {
    if !wavelength_nm.is_finite()
        || !temp_k.is_finite()
        || wavelength_nm <= 0.0
        || temp_k <= 0.0
    {
        return 0.0;
    }

    let lambda_m = wavelength_nm * 1.0e-9;
    let hc = PLANCK_H * SPEED_OF_LIGHT_C;
    let exponent = hc / (lambda_m * BOLTZMANN_K * temp_k);
    if !exponent.is_finite() || exponent > 700.0 {
        return 0.0;
    }

    let l2 = lambda_m * lambda_m;
    let lambda5 = l2 * l2 * lambda_m;
    let denom = lambda5 * exponent.exp_m1();
    if !denom.is_finite() || denom <= 0.0 {
        return 0.0;
    }

    let numerator = 2.0 * hc * SPEED_OF_LIGHT_C;
    let radiance = numerator / denom;
    if radiance.is_finite() {
        radiance
    } else {
        0.0
    }
}

/// Analytic solar spectral radiance shape from Planck's law at `SOLAR_TEMPERATURE_K`.
#[inline]
pub fn solar_irradiance_analytic(wavelength_nm: f64) -> f64 {
    planck_spectral_radiance(wavelength_nm, SOLAR_TEMPERATURE_K)
}

/// Smooth sum-of-Gaussians model for the ozone (O3) Chappuis visible absorption
/// cross section in `m^2 / molecule`.
///
/// Three symmetric Gaussians capture the primary absorption peak near `597.7 nm`
/// (`~5.15e-25 m^2`), the central envelope and `575 nm` shoulder (`~4.53e-25 m^2`)
/// with a tightened short-wavelength tail across `480-520 nm`, and the red-side
/// wing through `680-700 nm`:
/// - `2.25e-25 * exp(-0.5 * ((lambda - 607.5) / 21.0)^2)`
/// - `3.80e-25 * exp(-0.5 * ((lambda - 568.0) / 38.0)^2)`
/// - `1.10e-25 * exp(-0.5 * ((lambda - 660.0) / 40.0)^2)`
///
/// Returns `0.0` outside `[380, 700]` nm or for non-finite inputs.
pub fn ozone_chappuis_cross_section_m2(wavelength_nm: f64) -> f64 {
    if !wavelength_nm.is_finite()
        || wavelength_nm < SPECTRAL_MIN_NM
        || wavelength_nm > SPECTRAL_MAX_NM
    {
        return 0.0;
    }

    let u1 = (wavelength_nm - 607.5) / 21.0;
    let u2 = (wavelength_nm - 568.0) / 38.0;
    let u3 = (wavelength_nm - 660.0) / 40.0;

    let sigma = 2.25e-25 * (-0.5 * u1 * u1).exp()
        + 3.80e-25 * (-0.5 * u2 * u2).exp()
        + 1.10e-25 * (-0.5 * u3 * u3).exp();

    sigma.max(0.0)
}

/// Dry-air refractivity `(n_s - 1)` at standard conditions (15 C, 101325 Pa, 300 ppm CO2)
/// following Peck & Reeder (1972).
///
/// Wavenumber `nu_tilde = 1 / lambda_um` in `um^-1`:
/// `(n_s - 1) * 1e8 = 8060.51 + 2480990 / (132.274 - nu_tilde^2) + 17455.7 / (39.32957 - nu_tilde^2)`.
///
/// Returns `0.0` for non-positive, non-finite, or resonant wavelengths (denominator <= 0).
pub fn air_refractivity_std(wavelength_nm: f64) -> f64 {
    if !wavelength_nm.is_finite() || wavelength_nm <= 0.0 {
        return 0.0;
    }

    let lambda_um = wavelength_nm * 1.0e-3;
    let nu = 1.0 / lambda_um;
    let nu2 = nu * nu;
    let d1 = 132.274 - nu2;
    let d2 = 39.32957 - nu2;
    if !d1.is_finite() || !d2.is_finite() || d1 <= 0.0 || d2 <= 0.0 {
        return 0.0;
    }

    let refr = (8060.51 + 2_480_990.0 / d1 + 17_455.7 / d2) * 1.0e-8;
    if refr.is_finite() && refr > 0.0 {
        refr
    } else {
        0.0
    }
}

/// King depolarization factor `F_K(lambda)` for standard dry air
/// following Bates (1984) and Bodhaine et al. (1999).
///
/// Weighted mole fractions: 78.084% N2, 20.946% O2, 0.934% Ar, 0.036% CO2.
/// Returns `1.0` for non-positive or non-finite wavelengths.
pub fn air_king_factor(wavelength_nm: f64) -> f64 {
    if !wavelength_nm.is_finite() || wavelength_nm <= 0.0 {
        return 1.0;
    }

    let lambda_um = wavelength_nm * 1.0e-3;
    let nu = 1.0 / lambda_um;
    let nu2 = nu * nu;
    let nu4 = nu2 * nu2;

    let fk_n2 = 1.034 + 3.17e-4 * nu2;
    let fk_o2 = 1.096 + 1.385e-3 * nu2 + 1.448e-4 * nu4;
    let fk_ar = 1.000;
    let fk_co2 = 1.15;

    let fk = 0.78084 * fk_n2 + 0.20946 * fk_o2 + 0.00934 * fk_ar + 0.00036 * fk_co2;
    if fk.is_finite() && fk > 0.0 {
        fk
    } else {
        1.0
    }
}

/// First-principles molecular Rayleigh extinction coefficient (`m^-1`) at
/// `wavelength_nm`, temperature `temp_k` (K), and pressure `pressure_pa` (Pa):
///
/// ```text
/// N(T, P) = P / (k_B * T)
/// N_s     = STD_SEA_LEVEL_PRESSURE_PA / (k_B * STD_SEA_LEVEL_TEMP_K)
/// n - 1   = (n_s - 1) * (N / N_s)
/// beta_R  = (8 * pi^3 * (n^2 - 1)^2) / (3 * N * lambda_m^4) * F_K(lambda)
/// ```
///
/// Evaluates `n^2 - 1` as `(n - 1) * (2 + (n - 1))` to eliminate catastrophic cancellation.
/// Returns `0.0` for non-positive, non-finite, or resonant inputs.
pub fn rayleigh_extinction_m_inv(wavelength_nm: f64, temp_k: f64, pressure_pa: f64) -> f64 {
    if !wavelength_nm.is_finite()
        || !temp_k.is_finite()
        || !pressure_pa.is_finite()
        || wavelength_nm <= 0.0
        || temp_k <= 0.0
        || pressure_pa <= 0.0
    {
        return 0.0;
    }

    let refr_s = air_refractivity_std(wavelength_nm);
    if refr_s <= 0.0 {
        return 0.0;
    }

    let n_s = STD_SEA_LEVEL_PRESSURE_PA / (BOLTZMANN_K * STD_SEA_LEVEL_TEMP_K);
    let n_mol = pressure_pa / (BOLTZMANN_K * temp_k);
    if !n_mol.is_finite() || n_mol <= 0.0 {
        return 0.0;
    }

    let refr = refr_s * (n_mol / n_s);
    let n2_minus_1 = refr * (2.0 + refr);
    let lambda_m = wavelength_nm * 1.0e-9;
    let l2 = lambda_m * lambda_m;
    let l4 = l2 * l2;
    let denom = 3.0 * n_mol * l4;
    if !denom.is_finite() || denom <= 0.0 {
        return 0.0;
    }

    let fk = air_king_factor(wavelength_nm);
    let beta = (8.0 * PI * PI * PI * n2_minus_1 * n2_minus_1) / denom * fk;
    if beta.is_finite() && beta >= 0.0 {
        beta
    } else {
        0.0
    }
}

/// Computes the normalized `3 x 8` spectral-to-linear Rec.709 conversion matrix for
/// arbitrary caller-supplied CMF and solar irradiance functions.
///
/// Integrates `cmf(nm) * solar(nm)` over each 40 nm band `[center - 20, center + 20]`
/// via composite 2-point Gauss-Legendre quadrature (evaluating `cmf` and `solar` once
/// per node), transforms with the standard D65 XYZ-to-linear Rec.709 matrix, and
/// normalizes each row independently to sum to `1.0` without clamping off-gamut
/// negative lobes.
pub fn band_to_rec709_with_sources<C, S>(cmf: C, solar: S) -> [[f64; SPECTRAL_BANDS]; 3]
where
    C: Fn(f64) -> [f64; 3],
    S: Fn(f64) -> f64,
{
    let mut matrix = [[0.0_f64; SPECTRAL_BANDS]; 3];
    let half_w = 0.5 * BAND_WIDTH_NM;
    let inv_panels = 1.0 / BAND_QUADRATURE_PANELS as f64;

    for (band, &center) in BAND_CENTERS_NM.iter().enumerate() {
        let t0 = center - half_w;
        let t1 = center + half_w;
        let span = t1 - t0;

        let mut ix = 0.0_f64;
        let mut iy = 0.0_f64;
        let mut iz = 0.0_f64;

        for i in 0..BAND_QUADRATURE_PANELS {
            let a = t0 + span * (i as f64 * inv_panels);
            let b = if i + 1 == BAND_QUADRATURE_PANELS {
                t1
            } else {
                t0 + span * ((i + 1) as f64 * inv_panels)
            };
            for (nm, w) in gauss2_segment(a, b) {
                // Evaluate observer CMFs and solar radiance once per quadrature node.
                let xyz = cmf(nm);
                let weight = w * solar(nm);
                ix += weight * xyz[0];
                iy += weight * xyz[1];
                iz += weight * xyz[2];
            }
        }

        // Standard D65 CIE XYZ -> linear Rec.709 / sRGB primary transformation.
        matrix[0][band] = 3.2406 * ix - 1.5372 * iy - 0.4986 * iz;
        matrix[1][band] = -0.9689 * ix + 1.8758 * iy + 0.0415 * iz;
        matrix[2][band] = 0.0557 * ix - 0.2040 * iy + 1.0570 * iz;
    }

    for row in &mut matrix {
        let sum: f64 = row.iter().sum();
        if sum.is_finite() && sum.abs() > 0.0 {
            let inv = 1.0 / sum;
            for entry in row.iter_mut() {
                *entry *= inv;
            }
        }
    }

    matrix
}

/// Computes the normalized `3 x 8` spectral-to-linear Rec.709 conversion matrix using
/// a caller-supplied 5 nm CIE CMF table spanning `380..=780` nm (81 samples, linearly
/// interpolated between 5 nm knots) and [`solar_irradiance_analytic`].
pub fn band_to_rec709_with_cmf_5nm(cmf_5nm: &[[f32; 3]; 81]) -> [[f64; SPECTRAL_BANDS]; 3] {
    band_to_rec709_with_sources(
        |nm| {
            if !nm.is_finite() || nm < 380.0 || nm > 780.0 {
                return [0.0; 3];
            }
            let u = ((nm - 380.0) / 5.0).clamp(0.0, 80.0);
            let i0 = (u.floor() as usize).min(79);
            let frac = u - i0 as f64;
            let a = cmf_5nm[i0];
            let b = cmf_5nm[i0 + 1];
            [
                a[0] as f64 + frac * (b[0] as f64 - a[0] as f64),
                a[1] as f64 + frac * (b[1] as f64 - a[1] as f64),
                a[2] as f64 + frac * (b[2] as f64 - a[2] as f64),
            ]
        },
        solar_irradiance_analytic,
    )
}

/// Builds the `3 x 8` spectral-to-linear Rec.709 conversion matrix using
/// [`cie_xyz_analytic`] and [`solar_irradiance_analytic`].
pub fn band_to_rec709() -> [[f64; SPECTRAL_BANDS]; 3] {
    band_to_rec709_with_sources(cie_xyz_analytic, solar_irradiance_analytic)
}

/// Band-averaged ozone Chappuis absorption cross sections in `m^2 / molecule`,
/// integrated over each 40 nm spectral band using composite 2-point Gauss-Legendre.
pub fn band_ozone_cross_sections() -> [f64; SPECTRAL_BANDS] {
    let mut out = [0.0_f64; SPECTRAL_BANDS];
    let half_w = 0.5 * BAND_WIDTH_NM;
    let inv_w = 1.0 / BAND_WIDTH_NM;

    for (band, &center) in BAND_CENTERS_NM.iter().enumerate() {
        let integral = integrate_gauss2(
            center - half_w,
            center + half_w,
            BAND_QUADRATURE_PANELS,
            ozone_chappuis_cross_section_m2,
        );
        out[band] = integral * inv_w;
    }

    out
}

/// Band-averaged molecular Rayleigh extinction coefficients (`m^-1`) over the 8 spectral
/// bands using composite 2-point Gauss-Legendre integration.
pub fn band_rayleigh_extinction_physical(temp_k: f64, pressure_pa: f64) -> [f64; SPECTRAL_BANDS] {
    let mut out = [0.0_f64; SPECTRAL_BANDS];
    let half_w = 0.5 * BAND_WIDTH_NM;
    let inv_w = 1.0 / BAND_WIDTH_NM;

    for (band, &center) in BAND_CENTERS_NM.iter().enumerate() {
        let integral = integrate_gauss2(
            center - half_w,
            center + half_w,
            BAND_QUADRATURE_PANELS,
            |nm| rayleigh_extinction_m_inv(nm, temp_k, pressure_pa),
        );
        out[band] = integral * inv_w;
    }

    out
}

/// Convenience wrapper returning band-averaged molecular Rayleigh extinction coefficients
/// (`m^-1`) at standard sea-level conditions (288.15 K, 101325 Pa).
pub fn band_rayleigh_extinction_sea_level() -> [f64; SPECTRAL_BANDS] {
    band_rayleigh_extinction_physical(STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA)
}

/// Projects an 8-band spectrum to linear Rec.709 RGB via the provided conversion matrix.
#[inline]
pub fn spectrum_to_rec709(
    matrix: &[[f64; SPECTRAL_BANDS]; 3],
    spectrum: &[f64; SPECTRAL_BANDS],
) -> [f64; 3] {
    let mut rgb = [0.0_f64; 3];
    for c in 0..3 {
        let mut acc = 0.0_f64;
        for b in 0..SPECTRAL_BANDS {
            acc += matrix[c][b] * spectrum[b];
        }
        rgb[c] = acc;
    }
    rgb
}

/// Returns the quadratically warped sub-interval `[t0, t1]` for panel `i` of `n`
/// over `[0, length]`, concentrating quadrature nodes near `t = 0`.
#[inline]
pub fn quadratic_segment_bounds(i: usize, n: usize, length: f64) -> (f64, f64) {
    if n == 0 {
        return (0.0, 0.0);
    }
    let inv_n = 1.0 / n as f64;
    let u0 = i as f64 * inv_n;
    let u1 = (i + 1) as f64 * inv_n;
    (length * u0 * u0, length * u1 * u1)
}

/// Returns the 2-point Gauss-Legendre abscissae and weights `[(x0, w0), (x1, w1)]`
/// mapped onto `[t0, t1]`.
#[inline]
pub fn gauss2_segment(t0: f64, t1: f64) -> [(f64, f64); 2] {
    let m = 0.5 * (t0 + t1);
    let h = 0.5 * (t1 - t0);
    let xi = 1.0 / 3.0_f64.sqrt();
    [(m - h * xi, h), (m + h * xi, h)]
}

/// Composite 2-point Gauss-Legendre quadrature over `[t0, t1]` with `panels` equal panels.
pub fn integrate_gauss2<F: FnMut(f64) -> f64>(
    t0: f64,
    t1: f64,
    panels: usize,
    mut f: F,
) -> f64 {
    if panels == 0 || !t0.is_finite() || !t1.is_finite() || t0 == t1 {
        return 0.0;
    }

    let inv_n = 1.0 / panels as f64;
    let span = t1 - t0;
    let mut sum = 0.0_f64;

    for i in 0..panels {
        let a = t0 + span * (i as f64 * inv_n);
        let b = if i + 1 == panels {
            t1
        } else {
            t0 + span * ((i + 1) as f64 * inv_n)
        };
        let [(x0, w0), (x1, w1)] = gauss2_segment(a, b);
        sum += w0 * f(x0) + w1 * f(x1);
    }

    sum
}

/// Composite 2-point Gauss-Legendre quadrature over `[0, length]` using quadratically
/// distributed panel boundaries from [`quadratic_segment_bounds`].
pub fn integrate_gauss2_quadratic<F: FnMut(f64) -> f64>(
    length: f64,
    panels: usize,
    mut f: F,
) -> f64 {
    if panels == 0 || !length.is_finite() || length == 0.0 {
        return 0.0;
    }

    let mut sum = 0.0_f64;
    for i in 0..panels {
        let (a, b) = quadratic_segment_bounds(i, panels, length);
        let [(x0, w0), (x1, w1)] = gauss2_segment(a, b);
        sum += w0 * f(x0) + w1 * f(x1);
    }

    sum
}

/// Adaptive Simpson quadrature over `[t0, t1]` with Richardson extrapolation.
///
/// Clamps `abs_tol` to a positive finite floor and preserves the sign when `t1 < t0`.
pub fn integrate_adaptive_simpson<F: FnMut(f64) -> f64>(
    t0: f64,
    t1: f64,
    abs_tol: f64,
    max_depth: u32,
    mut f: F,
) -> f64 {
    if !t0.is_finite() || !t1.is_finite() || t0 == t1 {
        return 0.0;
    }

    let tol = if abs_tol.is_finite() {
        abs_tol.max(1.0e-15)
    } else {
        1.0e-15
    };

    let (a, b, sign) = if t1 >= t0 {
        (t0, t1, 1.0)
    } else {
        (t1, t0, -1.0)
    };

    let m = 0.5 * (a + b);
    let fa = f(a);
    let fm = f(m);
    let fb = f(b);
    let whole = ((b - a) / 6.0) * (fa + 4.0 * fm + fb);
    if !fa.is_finite() || !fm.is_finite() || !fb.is_finite() || !whole.is_finite() {
        return sign * whole;
    }

    #[allow(clippy::too_many_arguments)]
    fn recurse<F: FnMut(f64) -> f64>(
        f: &mut F,
        a: f64,
        b: f64,
        fa: f64,
        fm: f64,
        fb: f64,
        whole: f64,
        tol: f64,
        depth: u32,
    ) -> f64 {
        let m = 0.5 * (a + b);
        let lm = 0.5 * (a + m);
        let rm = 0.5 * (m + b);
        let flm = f(lm);
        let frm = f(rm);

        let left = ((m - a) / 6.0) * (fa + 4.0 * flm + fm);
        let right = ((b - m) / 6.0) * (fm + 4.0 * frm + fb);
        let delta = left + right - whole;

        // Guard against non-finite samples or error estimates so recursion cannot explore 2^max_depth.
        if !flm.is_finite()
            || !frm.is_finite()
            || !left.is_finite()
            || !right.is_finite()
            || !delta.is_finite()
        {
            return left + right;
        }

        if depth == 0 || delta.abs() <= 15.0 * tol {
            left + right + delta / 15.0
        } else {
            let half_tol = 0.5 * tol;
            let next_depth = depth - 1;
            recurse(f, a, m, fa, flm, fm, left, half_tol, next_depth)
                + recurse(f, m, b, fm, frm, fb, right, half_tol, next_depth)
        }
    }

    sign * recurse(&mut f, a, b, fa, fm, fb, whole, tol, max_depth)
}

/// Evaluates the homogeneous step transmittance weight `(1 - exp(-tau)) / tau`,
/// equal to `integral_0^1 exp(-u * tau) du`.
///
/// Uses a fourth-order Taylor polynomial for `tau < 1e-4` to avoid cancellation and
/// handles `NaN`, non-positive, and infinite inputs cleanly.
#[inline]
pub fn step_transmittance_weight(tau: f64) -> f64 {
    if tau.is_nan() {
        return 0.0;
    }
    if tau <= 0.0 {
        return 1.0;
    }
    if tau.is_infinite() {
        return 0.0;
    }
    if tau < 1.0e-4 {
        1.0 - tau * (0.5 - tau * (1.0 / 6.0 - tau * (1.0 / 24.0 - tau * (1.0 / 120.0))))
    } else {
        -(-tau).exp_m1() / tau
    }
}

/// Normalized Rayleigh scattering phase function: `(3 / (16 * pi)) * (1 + mu^2)`.
#[inline]
pub fn rayleigh_phase(cos_theta: f64) -> f64 {
    let mu = cos_theta.clamp(-1.0, 1.0);
    (3.0 / (16.0 * PI)) * (1.0 + mu * mu)
}

/// Normalized Cornette-Shanks phase function with asymmetry parameter `g`.
///
/// Clamps `cos_theta` to `[-1, 1]` and `g` to `[-0.999999, 0.999999]`, rewriting
/// `1 + g^2 - 2 g mu` as a sum of non-negative terms to eliminate cancellation near `|g| = 1`.
#[inline]
pub fn cornette_shanks_phase(cos_theta: f64, g: f64) -> f64 {
    let mu = cos_theta.clamp(-1.0, 1.0);
    let g = g.clamp(-0.999999, 0.999999);
    let g2 = g * g;
    let base = if g >= 0.0 {
        let one_minus_g = 1.0 - g;
        one_minus_g * one_minus_g + 2.0 * g * (1.0 - mu)
    } else {
        let one_plus_g = 1.0 + g;
        one_plus_g * one_plus_g - 2.0 * g * (1.0 + mu)
    };
    let denom = base.max(1.0e-12);
    (3.0 / (8.0 * PI)) * ((1.0 - g2) * (1.0 + mu * mu)) / ((2.0 + g2) * denom * denom.sqrt())
}

/// Convex combination of two Cornette-Shanks lobes representing broad and forward-peak scattering.
///
/// Non-finite `peak_share` values are treated as `0.0` (falling back to the broad lobe).
#[inline]
pub fn two_lobe_cornette_shanks(
    cos_theta: f64,
    g_broad: f64,
    g_peak: f64,
    peak_share: f64,
) -> f64 {
    let w_peak = if peak_share.is_finite() {
        peak_share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (1.0 - w_peak) * cornette_shanks_phase(cos_theta, g_broad)
        + w_peak * cornette_shanks_phase(cos_theta, g_peak)
}

/// Three-lobe normalized aerosol phase function combining broad, forward-peak, and backscatter lobes.
///
/// Matches [`two_lobe_cornette_shanks`] identically when `back_share <= 0.0`.
/// Non-finite shares are treated as `0.0`, and non-negative finite shares are renormalized
/// proportionally (without overflow) if `peak_share + back_share > 1.0`.
#[inline]
pub fn aerosol_phase(
    cos_theta: f64,
    g_broad: f64,
    g_peak: f64,
    peak_share: f64,
    g_back: f64,
    back_share: f64,
) -> f64 {
    if back_share <= 0.0 {
        return two_lobe_cornette_shanks(cos_theta, g_broad, g_peak, peak_share);
    }

    let mut w_peak = if peak_share.is_finite() {
        peak_share.max(0.0)
    } else {
        0.0
    };
    let mut w_back = if back_share.is_finite() {
        back_share.max(0.0)
    } else {
        0.0
    };

    let sum = w_peak + w_back;
    let w_broad = if !sum.is_finite() {
        let scale = w_peak.max(w_back);
        w_peak /= scale;
        w_back /= scale;
        let scaled_sum = w_peak + w_back;
        w_peak /= scaled_sum;
        w_back /= scaled_sum;
        0.0
    } else if sum > 1.0 {
        let inv = 1.0 / sum;
        w_peak *= inv;
        w_back *= inv;
        0.0
    } else {
        1.0 - sum
    };

    w_broad * cornette_shanks_phase(cos_theta, g_broad)
        + w_peak * cornette_shanks_phase(cos_theta, g_peak)
        + w_back * cornette_shanks_phase(cos_theta, g_back)
}

/// Generates `n` nearly uniform unit directions on the full sphere using a golden-angle
/// Fibonacci lattice with `+Y` as the polar axis.
pub fn fibonacci_sphere(n: usize) -> Vec<[f64; 3]> {
    if n == 0 {
        return Vec::new();
    }
    let golden_angle = PI * (3.0 - 5.0_f64.sqrt());
    let inv_n = 1.0 / n as f64;
    let mut dirs = Vec::with_capacity(n);

    for i in 0..n {
        let y = 1.0 - 2.0 * (i as f64 + 0.5) * inv_n;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden_angle * i as f64;
        dirs.push([r * theta.cos(), y, r * theta.sin()]);
    }

    dirs
}

/// Generates `n` nearly uniform unit directions on the upper hemisphere (`y > 0`)
/// using a golden-angle Fibonacci lattice with `+Y` as the zenith axis.
pub fn fibonacci_hemisphere(n: usize) -> Vec<[f64; 3]> {
    if n == 0 {
        return Vec::new();
    }
    let golden_angle = PI * (3.0 - 5.0_f64.sqrt());
    let inv_n = 1.0 / n as f64;
    let mut dirs = Vec::with_capacity(n);

    for i in 0..n {
        let y = (i as f64 + 0.5) * inv_n;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden_angle * i as f64;
        dirs.push([r * theta.cos(), y, r * theta.sin()]);
    }

    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    // Group 1: CIE 1931 analytic observer landmarks and domain guards.
    #[test]
    fn cie_xyz_landmarks_and_bounds() {
        assert_eq!(cie_xyz_analytic(379.9), [0.0; 3]);
        assert_eq!(cie_xyz_analytic(700.1), [0.0; 3]);
        assert_eq!(cie_xyz_analytic(f64::NAN), [0.0; 3]);
        assert_eq!(cie_xyz_analytic(f64::INFINITY), [0.0; 3]);
        assert_eq!(cie_xyz_analytic(f64::NEG_INFINITY), [0.0; 3]);

        let mut max_y = (0.0_f64, 0.0_f64);
        let mut max_z = (0.0_f64, 0.0_f64);
        for k in 3800..=7000 {
            let nm = k as f64 * 0.1;
            let xyz = cie_xyz_analytic(nm);
            for &c in &xyz {
                assert!(c.is_finite() && c >= 0.0, "negative/non-finite CIE at {nm} nm");
            }
            if xyz[1] > max_y.0 {
                max_y = (xyz[1], nm);
            }
            if xyz[2] > max_z.0 {
                max_z = (xyz[2], nm);
            }
            if nm > 560.0 {
                assert!(xyz[2] < 0.01, "z_bar too large at {nm} nm: {}", xyz[2]);
            }
        }

        // y_bar peaks near 555 nm (~1.0 +/- 0.02)
        assert!((max_y.1 - 555.0).abs() <= 3.0, "y_bar peak wavelength {}", max_y.1);
        assert!((max_y.0 - 1.0).abs() <= 0.02, "y_bar peak value {}", max_y.0);

        // z_bar peaks near 445 nm (~1.77 +/- 0.05); the Wyman 2013 fit peaks at 448.2 nm.
        assert!(
            (max_z.1 - 445.0).abs() <= 5.0,
            "z_bar peak wavelength {}",
            max_z.1
        );
        assert!((max_z.0 - 1.77).abs() <= 0.05, "z_bar peak value {}", max_z.0);
        assert!((cie_xyz_analytic(445.0)[2] - 1.77).abs() <= 0.05);

        // x_bar bimodal structure
        let x442 = cie_xyz_analytic(442.0)[0];
        let x504 = cie_xyz_analytic(504.0)[0];
        let x599 = cie_xyz_analytic(599.0)[0];
        assert!((0.34..=0.38).contains(&x442), "x_bar(442) = {x442}");
        assert!(x504 < 0.02, "x_bar(504) = {x504}");
        assert!((1.05..=1.08).contains(&x599), "x_bar(599) = {x599}");
    }

    // Group 2: Planck radiation law and solar radiance.
    #[test]
    fn planck_and_solar_radiance() {
        assert_eq!(planck_spectral_radiance(0.0, 5778.0), 0.0);
        assert_eq!(planck_spectral_radiance(-500.0, 5778.0), 0.0);
        assert_eq!(planck_spectral_radiance(500.0, 0.0), 0.0);
        assert_eq!(planck_spectral_radiance(500.0, -300.0), 0.0);
        assert_eq!(planck_spectral_radiance(f64::NAN, 5778.0), 0.0);
        assert_eq!(planck_spectral_radiance(500.0, f64::INFINITY), 0.0);
        assert_eq!(planck_spectral_radiance(1.0e-9, 100.0), 0.0);

        // Wien's displacement law: lambda_peak * T = b ~= 2.897771955e-3 m*K
        let mut best = (0.0_f64, 0.0_f64);
        for k in 4500..=5500 {
            let nm = k as f64 * 0.1;
            let r = solar_irradiance_analytic(nm);
            if r > best.0 {
                best = (r, nm);
            }
        }
        let wien = best.1 * 1.0e-9 * SOLAR_TEMPERATURE_K;
        assert!(
            (wien - 2.897771955e-3).abs() < 2.0e-6,
            "Wien constant mismatch: {wien}"
        );

        // Stefan-Boltzmann law check: pi * integral B_lambda dlambda == sigma * T^4
        let sigma_sb = 5.670374419e-8;
        let temp = 3000.0;
        let integral = integrate_gauss2(200.0, 20000.0, 256, |nm| {
            planck_spectral_radiance(nm, temp) * 1.0e-9
        });
        let exitance = PI * integral;
        let expected = sigma_sb * temp.powi(4);
        let rel_err = (exitance - expected).abs() / expected;
        assert!(rel_err < 1.0e-2, "Stefan-Boltzmann rel_err = {rel_err}");

        assert_eq!(
            solar_irradiance_analytic(550.0),
            planck_spectral_radiance(550.0, SOLAR_TEMPERATURE_K)
        );
    }

    // Group 3: Ozone Chappuis absorption targets and 300 DU column optical depth.
    #[test]
    fn ozone_chappuis_targets_and_optical_depth() {
        assert_eq!(ozone_chappuis_cross_section_m2(379.9), 0.0);
        assert_eq!(ozone_chappuis_cross_section_m2(700.1), 0.0);
        assert_eq!(ozone_chappuis_cross_section_m2(f64::NAN), 0.0);
        assert_eq!(ozone_chappuis_cross_section_m2(f64::INFINITY), 0.0);

        let mut peak = (0.0_f64, 0.0_f64);
        for k in 3800..=7000 {
            let nm = k as f64 * 0.1;
            let s = ozone_chappuis_cross_section_m2(nm);
            assert!(s.is_finite() && s >= 0.0);
            if s > peak.0 {
                peak = (s, nm);
            }
        }

        assert!(
            (595.0..=606.0).contains(&peak.1),
            "ozone peak wavelength = {}",
            peak.1
        );
        assert!(
            (4.8e-25..=5.4e-25).contains(&peak.0),
            "ozone peak value = {:e}",
            peak.0
        );

        let s575 = ozone_chappuis_cross_section_m2(575.0);
        let s400 = ozone_chappuis_cross_section_m2(400.0);
        let s680 = ozone_chappuis_cross_section_m2(680.0);
        let s700 = ozone_chappuis_cross_section_m2(700.0);
        assert!((4.2e-25..=4.9e-25).contains(&s575), "s575 = {s575:e}");
        assert!(s400 < 1.5e-26, "s400 = {s400:e}");
        assert!((6.0e-26..=1.5e-25).contains(&s680), "s680 = {s680:e}");
        assert!((6.0e-26..=1.5e-25).contains(&s700), "s700 = {s700:e}");

        // Monotonic fall from 600 to 680 nm pointwise.
        let mut prev = ozone_chappuis_cross_section_m2(600.0);
        for nm in 601..=680 {
            let cur = ozone_chappuis_cross_section_m2(nm as f64);
            assert!(cur <= prev, "non-monotonic fall at {nm} nm");
            prev = cur;
        }

        // Band averages including tightened 480-520 nm short-wavelength tail.
        let bands = band_ozone_cross_sections();
        assert!(bands[0] < 2.0e-26, "band 400 = {:e}", bands[0]);
        assert!(
            (2.8e-26..=4.8e-26).contains(&bands[2]),
            "band 480 = {:e}",
            bands[2]
        );
        assert!(
            (1.4e-25..=1.9e-25).contains(&bands[3]),
            "band 520 = {:e}",
            bands[3]
        );
        assert!(
            (3.6e-25..=4.7e-25).contains(&bands[4]),
            "band 560 = {:e}",
            bands[4]
        );
        assert!(
            (4.3e-25..=5.2e-25).contains(&bands[5]),
            "band 600 = {:e}",
            bands[5]
        );

        for i in 0..5 {
            assert!(
                bands[i] < bands[i + 1],
                "expected rise from band {i} to {}",
                i + 1
            );
        }
        for i in 5..7 {
            assert!(
                bands[i] > bands[i + 1],
                "expected fall from band {i} to {}",
                i + 1
            );
        }

        // 300 DU column optical depth check.
        let col_300du = 300.0 * DOBSON_UNIT_M2;
        let tau_560 = bands[4] * col_300du;
        let tau_600 = bands[5] * col_300du;
        assert!((0.029..=0.038).contains(&tau_560), "tau_560 = {tau_560}");
        assert!((0.034..=0.044).contains(&tau_600), "tau_600 = {tau_600}");
    }

    // Group 4: Spectral-to-Rec.709 matrix normalization, lobes, and channel dominance.
    #[test]
    fn band_to_rec709_normalization_and_dominance() {
        let w = band_to_rec709();
        for (c, row) in w.iter().enumerate() {
            let sum: f64 = row.iter().sum();
            assert!((sum - 1.0).abs() < 1.0e-12, "row {c} sum = {sum}");
        }

        // Flat white spectrum maps to linear (1, 1, 1).
        let white = [1.0_f64; SPECTRAL_BANDS];
        let rgb = spectrum_to_rec709(&w, &white);
        for c in 0..3 {
            assert!((rgb[c] - 1.0).abs() < 1.0e-12);
        }

        // Negative off-gamut lobes must be preserved (not clamped away).
        let has_negative = w.iter().flatten().any(|&v| v < 0.0);
        assert!(has_negative, "expected negative off-gamut lobes in matrix");

        // Primary channel dominance.
        assert!(w[0][5] + w[0][6] > 0.7, "R dominance = {}", w[0][5] + w[0][6]);
        assert!(w[1][3] + w[1][4] > 0.6, "G dominance = {}", w[1][3] + w[1][4]);
        assert!(w[2][1] + w[2][2] > 0.7, "B dominance = {}", w[2][1] + w[2][2]);

        // Caller-supplied 5 nm CMF table injection spanning 380..=780 nm.
        let mut cmf_table = [[0.0_f32; 3]; 81];
        for (i, slot) in cmf_table.iter_mut().enumerate() {
            let nm = 380.0 + 5.0 * i as f64;
            let xyz = cie_xyz_analytic(nm);
            *slot = [xyz[0] as f32, xyz[1] as f32, xyz[2] as f32];
        }
        let w_tbl = band_to_rec709_with_cmf_5nm(&cmf_table);
        for (c, row) in w_tbl.iter().enumerate() {
            let sum: f64 = row.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1.0e-12,
                "table row {c} sum = {sum}"
            );
            for b in 0..SPECTRAL_BANDS {
                assert!(
                    (row[b] - w[c][b]).abs() < 0.015,
                    "table mismatch at ({c}, {b}): {} vs {}",
                    row[b],
                    w[c][b]
                );
            }
        }
        assert!(
            w_tbl.iter().flatten().any(|&v| v < 0.0),
            "expected negative off-gamut lobes preserved in table matrix"
        );
    }

    // Group 5: First-principles molecular Rayleigh scattering (Peck-Reeder + Bates/Bodhaine).
    #[test]
    fn molecular_rayleigh_first_principles() {
        // Invalid inputs return safe defaults.
        assert_eq!(air_refractivity_std(0.0), 0.0);
        assert_eq!(air_refractivity_std(-500.0), 0.0);
        assert_eq!(air_refractivity_std(f64::NAN), 0.0);
        assert_eq!(air_refractivity_std(f64::INFINITY), 0.0);
        // Resonant wavelength where 39.32957 - nu^2 <= 0 (lambda <= ~159.5 nm).
        assert_eq!(air_refractivity_std(150.0), 0.0);
        assert_eq!(air_refractivity_std(100.0), 0.0);

        assert_eq!(air_king_factor(0.0), 1.0);
        assert_eq!(air_king_factor(-400.0), 1.0);
        assert_eq!(air_king_factor(f64::NAN), 1.0);
        assert_eq!(air_king_factor(f64::INFINITY), 1.0);

        assert_eq!(rayleigh_extinction_m_inv(0.0, 288.15, 101_325.0), 0.0);
        assert_eq!(rayleigh_extinction_m_inv(550.0, 0.0, 101_325.0), 0.0);
        assert_eq!(rayleigh_extinction_m_inv(550.0, 288.15, -1.0), 0.0);
        assert_eq!(rayleigh_extinction_m_inv(150.0, 288.15, 101_325.0), 0.0);
        assert_eq!(rayleigh_extinction_m_inv(f64::NAN, 288.15, 101_325.0), 0.0);

        // Reference textbook checks at 288.15 K, 101325 Pa.
        let refr_550 = air_refractivity_std(550.0);
        assert!(
            (2.75e-4..=2.82e-4).contains(&refr_550),
            "n-1 at 550 nm = {refr_550:e}"
        );
        let fk_550 = air_king_factor(550.0);
        assert!(
            (1.045..=1.053).contains(&fk_550),
            "F_K at 550 nm = {fk_550}"
        );
        assert!(air_king_factor(400.0) > fk_550);

        let b400 = rayleigh_extinction_m_inv(400.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
        let b550 = rayleigh_extinction_m_inv(550.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
        let b680 = rayleigh_extinction_m_inv(680.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
        let b1000 =
            rayleigh_extinction_m_inv(1000.0, STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
        assert!((4.2e-5..=4.4e-5).contains(&b400), "b400 = {b400:e}");
        assert!((1.12e-5..=1.18e-5).contains(&b550), "b550 = {b550:e}");
        assert!((4.7e-6..=5.0e-6).contains(&b680), "b680 = {b680:e}");
        assert!((1.00e-6..=1.06e-6).contains(&b1000), "b1000 = {b1000:e}");

        // Effective log-log spectral slope across 400..680 nm is steeper than pure 4.0
        // because air dispersion and King depolarization increase toward shorter wavelengths.
        let slope = (b400 / b680).ln() / (680.0_f64 / 400.0).ln();
        assert!(
            (4.05..=4.12).contains(&slope),
            "effective Rayleigh slope 400..680 nm = {slope}"
        );

        // Scales linearly with pressure and inversely with temperature (up to O(n-1) ~ 3e-4).
        let b_half_p =
            rayleigh_extinction_m_inv(550.0, STD_SEA_LEVEL_TEMP_K, 0.5 * STD_SEA_LEVEL_PRESSURE_PA);
        assert!(
            (b_half_p / b550 - 0.5).abs() < 2.0e-4,
            "pressure scaling ratio = {}",
            b_half_p / b550
        );
        let b_double_t =
            rayleigh_extinction_m_inv(550.0, 2.0 * STD_SEA_LEVEL_TEMP_K, STD_SEA_LEVEL_PRESSURE_PA);
        assert!(
            (b_double_t / b550 - 0.5).abs() < 2.0e-4,
            "temperature scaling ratio = {}",
            b_double_t / b550
        );

        // Band-averaged sea-level extinction is positive, finite, and strictly decreasing.
        let bands = band_rayleigh_extinction_sea_level();
        for i in 0..SPECTRAL_BANDS {
            assert!(bands[i] > 0.0 && bands[i].is_finite());
            if i > 0 {
                assert!(bands[i - 1] > bands[i]);
            }
        }
        assert!(
            (bands[0] - b400).abs() / b400 < 0.03,
            "band 400 = {:e} vs point = {:e}",
            bands[0],
            b400
        );
        let bands_2p =
            band_rayleigh_extinction_physical(STD_SEA_LEVEL_TEMP_K, 2.0 * STD_SEA_LEVEL_PRESSURE_PA);
        for i in 0..SPECTRAL_BANDS {
            assert!((bands_2p[i] / bands[i] - 2.0).abs() < 1.0e-3);
        }
    }

    // Group 6: Gauss-Legendre 2-point and quadratic segment quadrature.
    #[test]
    fn gauss_legendre_and_quadratic_bounds() {
        assert_eq!(quadratic_segment_bounds(0, 0, 10.0), (0.0, 0.0));
        let n = 8;
        let len = 12.0;
        let mut prev_hi = 0.0;
        for i in 0..n {
            let (lo, hi) = quadratic_segment_bounds(i, n, len);
            assert!((lo - prev_hi).abs() < 1.0e-14);
            assert!(hi > lo);
            prev_hi = hi;
        }
        assert!((prev_hi - len).abs() < 1.0e-13);

        // Single 2-point Gauss-Legendre panel is exact through degree 3.
        let [(x0, w0), (x1, w1)] = gauss2_segment(1.0, 3.0);
        let poly = |x: f64| 2.0 * x * x * x - 3.0 * x * x + 5.0 * x - 7.0;
        let exact = 0.5 * 3.0_f64.powi(4) - 3.0_f64.powi(3) + 2.5 * 9.0 - 21.0
            - (0.5 * 1.0 - 1.0 + 2.5 - 7.0);
        let approx = w0 * poly(x0) + w1 * poly(x1);
        assert!((approx - exact).abs() < 1.0e-12);

        // Composite uniform and reversed interval sign.
        assert_eq!(integrate_gauss2(0.0, 1.0, 0, |x| x), 0.0);
        let fwd = integrate_gauss2(0.0, PI, 32, f64::sin);
        let rev = integrate_gauss2(PI, 0.0, 32, f64::sin);
        assert!((fwd - 2.0).abs() < 1.0e-7);
        assert!((rev + 2.0).abs() < 1.0e-7);

        // Composite quadratic handles rapid decay near t = 0 cleanly.
        let q = integrate_gauss2_quadratic(10.0, 32, |t| (-2.0 * t).exp());
        let q_exact = 0.5 * (1.0 - (-20.0_f64).exp());
        assert!((q - q_exact).abs() < 1.0e-5, "q={q}, exact={q_exact}");
    }

    // Group 7: Adaptive Simpson quadrature accuracy, sign, and edge guards.
    #[test]
    fn adaptive_simpson_accuracy_and_sign() {
        let i_sin = integrate_adaptive_simpson(0.0, PI, 1.0e-12, 16, f64::sin);
        assert!((i_sin - 2.0).abs() < 1.0e-11);

        let i_rev = integrate_adaptive_simpson(PI, 0.0, 1.0e-12, 16, f64::sin);
        assert!((i_rev + 2.0).abs() < 1.0e-11);

        let i_exp = integrate_adaptive_simpson(0.0, 5.0, 1.0e-11, 16, |x| (-x * x).exp() * 2.0 * x);
        let exact = 1.0 - (-25.0_f64).exp();
        assert!((i_exp - exact).abs() < 1.0e-10);

        assert_eq!(integrate_adaptive_simpson(2.0, 2.0, 1.0e-8, 8, |x| x), 0.0);
        assert_eq!(integrate_adaptive_simpson(f64::NAN, 1.0, 1.0e-8, 8, |x| x), 0.0);
        let clamped_tol = integrate_adaptive_simpson(0.0, 1.0, -5.0, 12, |x| x * x);
        assert!((clamped_tol - 1.0 / 3.0).abs() < 1.0e-10);

        // Non-finite integrands must terminate promptly rather than exploring 2^max_depth.
        let mut nan_evals = 0usize;
        let nan_res = integrate_adaptive_simpson(0.0, 1.0, 1.0e-12, 24, |_| {
            nan_evals += 1;
            f64::NAN
        });
        assert!(nan_res.is_nan());
        assert!(nan_evals <= 5, "NaN integrand did not terminate promptly: {nan_evals} evals");

        let mut inf_evals = 0usize;
        let inf_res = integrate_adaptive_simpson(0.0, 1.0, 1.0e-12, 24, |x| {
            inf_evals += 1;
            if x > 0.2 && x < 0.3 {
                f64::INFINITY
            } else {
                1.0
            }
        });
        assert!(!inf_res.is_finite());
        assert!(inf_evals <= 32, "inf integrand did not terminate promptly: {inf_evals} evals");
    }

    // Group 8: Step transmittance weight accuracy and seam continuity.
    #[test]
    fn step_transmittance_weight_stability() {
        assert_eq!(step_transmittance_weight(f64::NAN), 0.0);
        assert_eq!(step_transmittance_weight(0.0), 1.0);
        assert_eq!(step_transmittance_weight(-0.5), 1.0);
        assert_eq!(step_transmittance_weight(f64::INFINITY), 0.0);

        // Continuity across tau = 1e-4 threshold.
        let left = step_transmittance_weight(1.0e-4 - 1.0e-12);
        let right = step_transmittance_weight(1.0e-4 + 1.0e-12);
        assert!((left - right).abs() < 1.0e-11);

        // Compare against direct adaptive quadrature of integral_0^1 exp(-u * tau) du.
        for &tau in &[1.0e-10, 1.0e-6, 1.0e-4, 0.01, 0.5, 2.0, 10.0, 100.0] {
            let w = step_transmittance_weight(tau);
            let ref_int = integrate_adaptive_simpson(0.0, 1.0, 1.0e-11, 16, |u| (-u * tau).exp());
            assert!(
                (w - ref_int).abs() < 1.0e-9,
                "tau={tau}: w={w}, ref={ref_int}"
            );
        }
    }

    // Group 9: Scattering phase functions normalization, limits, and aerosol shares.
    #[test]
    fn phase_functions_normalization_and_limits() {
        // Rayleigh integrates to 1 over S^2.
        let r_norm = 2.0 * PI * integrate_gauss2(-1.0, 1.0, 32, rayleigh_phase);
        assert!((r_norm - 1.0).abs() < 1.0e-12);

        // Cornette-Shanks at g = 0 matches Rayleigh identically.
        for &mu in &[-1.0, -0.7, -0.2, 0.0, 0.3, 0.8, 1.0] {
            let cs0 = cornette_shanks_phase(mu, 0.0);
            let ray = rayleigh_phase(mu);
            assert!((cs0 - ray).abs() < 1.0e-15);
        }

        // Cornette-Shanks integrates to 1 across forward/back asymmetry.
        for &g in &[-0.85, -0.4, 0.0, 0.4, 0.76, 0.9] {
            let norm = 2.0
                * PI
                * integrate_adaptive_simpson(-1.0, 1.0, 1.0e-9, 16, |mu| {
                    cornette_shanks_phase(mu, g)
                });
            assert!((norm - 1.0).abs() < 1.0e-6, "g={g}, norm={norm}");
        }

        // Extreme clamping and cancellation-free evaluation.
        let p_fwd = cornette_shanks_phase(1.5, 1.2);
        let p_back = cornette_shanks_phase(-1.5, -1.2);
        assert!(p_fwd.is_finite() && p_fwd > 0.0);
        assert!(p_back.is_finite() && p_back > 0.0);
        assert_eq!(p_fwd, cornette_shanks_phase(1.0, 0.999999));

        // Two-lobe and three-lobe normalization and exact fallback when back_share <= 0.
        for &mu in &[-1.0, -0.3, 0.1, 0.6, 1.0] {
            let two = two_lobe_cornette_shanks(mu, 0.55, 0.88, 0.3);
            let aer0 = aerosol_phase(mu, 0.55, 0.88, 0.3, -0.4, 0.0);
            let aer_neg = aerosol_phase(mu, 0.55, 0.88, 0.3, -0.4, -0.2);
            assert_eq!(two, aer0);
            assert_eq!(two, aer_neg);
        }

        // High forward-peak asymmetry normalization (g = 0.95, 0.96), splitting near mu = 1.0.
        for &g in &[0.95, 0.96] {
            let norm_tail = integrate_adaptive_simpson(-1.0, 0.9, 1.0e-10, 20, |mu| {
                cornette_shanks_phase(mu, g)
            });
            let norm_peak = integrate_adaptive_simpson(0.9, 1.0, 1.0e-10, 24, |mu| {
                cornette_shanks_phase(mu, g)
            });
            let norm = 2.0 * PI * (norm_tail + norm_peak);
            assert!((norm - 1.0).abs() < 1.0e-7, "g={g}, norm={norm}");
        }

        // Renormalization when peak_share + back_share > 1.0.
        let renorm = 2.0
            * PI
            * integrate_adaptive_simpson(-1.0, 1.0, 1.0e-9, 16, |mu| {
                aerosol_phase(mu, 0.5, 0.85, 0.8, -0.45, 0.6)
            });
        assert!((renorm - 1.0).abs() < 1.0e-6, "renorm = {renorm}");

        // Non-finite and overflowing shares stay finite and normalized.
        for &(ps, bs) in &[
            (f64::INFINITY, 0.2),
            (0.2, f64::INFINITY),
            (f64::INFINITY, f64::INFINITY),
            (f64::NAN, 0.3),
            (0.3, f64::NAN),
            (f64::MAX, f64::MAX),
            (f64::INFINITY, 0.0),
        ] {
            let p = aerosol_phase(0.4, 0.5, 0.85, ps, -0.45, bs);
            assert!(
                p.is_finite() && p > 0.0,
                "non-finite aerosol_phase for ({ps}, {bs}): {p}"
            );
            let norm = 2.0
                * PI
                * integrate_adaptive_simpson(-1.0, 1.0, 1.0e-9, 20, |mu| {
                    aerosol_phase(mu, 0.5, 0.85, ps, -0.45, bs)
                });
            assert!((norm - 1.0).abs() < 1.0e-7, "norm={norm} for ({ps}, {bs})");
        }
    }

    // Group 10: Fibonacci sphere and hemisphere lattices.
    #[test]
    fn fibonacci_lattices_unit_norm_and_uniformity() {
        assert!(fibonacci_sphere(0).is_empty());
        assert!(fibonacci_hemisphere(0).is_empty());

        let n = 512;
        let sphere = fibonacci_sphere(n);
        assert_eq!(sphere.len(), n);
        let mut mean_s = [0.0_f64; 3];
        let mut ray_sum = 0.0_f64;
        for d in &sphere {
            let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((norm - 1.0).abs() < 1.0e-14);
            for c in 0..3 {
                mean_s[c] += d[c];
            }
            ray_sum += rayleigh_phase(d[1]);
        }
        for c in 0..3 {
            mean_s[c] /= n as f64;
            assert!(mean_s[c].abs() < 0.02, "sphere mean[{c}] = {}", mean_s[c]);
        }
        // Average of Rayleigh phase over S^2 equals 1 / (4 * pi).
        let ray_avg = ray_sum / n as f64;
        let expected_avg = 1.0 / (4.0 * PI);
        assert!((ray_avg - expected_avg).abs() < 1.0e-3);

        let hemi = fibonacci_hemisphere(n);
        assert_eq!(hemi.len(), n);
        let mut mean_y = 0.0_f64;
        for d in &hemi {
            let norm = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            assert!((norm - 1.0).abs() < 1.0e-14);
            assert!(d[1] > 0.0, "hemisphere point below horizon: y={}", d[1]);
            mean_y += d[1];
        }
        mean_y /= n as f64;
        assert!((mean_y - 0.5).abs() < 0.01, "hemisphere mean y = {mean_y}");
    }
}
