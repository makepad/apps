//! Clean-room spherical-shell atmospheric radiative transfer engine (`std`-only, `f64`).
//!
//! Provides:
//! - Cancellation-free spherical-shell ray geometry using factored radius differences
//!   and the Citardauq quadratic root identity.
//! - Composite 2-point Gauss-Legendre optical column integration with exact analytic
//!   mixed-layer chord handling.
//! - Precomputed transmittance lookup table (`TransmittanceLut`) with squared height/angle
//!   warping, analytic linear limb-darkened solar penumbra integration, and mesosphere
//!   re-entry above the dense shell.
//! - Energy-conserving isotropic multiple-scattering field (`MultiOrderField`) via Neumann
//!   series summation, adaptive twilight Fibonacci sphere quadrature, and Fritsch-Butland
//!   monotone cubic Hermite interpolation in log space.
//! - Homogeneous step-transmittance ray marching and phase-free sky-view table construction.

use std::f64::consts::{FRAC_PI_2, PI};

use crate::spectral_core::{
    fibonacci_sphere, gauss2_segment, quadratic_segment_bounds, step_transmittance_weight,
    SPECTRAL_BANDS,
};

/// Eight-band spectral vector aligned with [`crate::spectral_core::BAND_CENTERS_NM`].
pub type BandSpectrum = [f64; SPECTRAL_BANDS];

/// Local number/relative densities for `[molecular_air, low_aerosol, ozone, strat_aerosol]`.
pub type SpeciesDensities = [f64; 4];

/// Concentric spherical-shell boundaries measured from the planet center (meters).
#[derive(Clone, Copy, Debug)]
pub struct ShellGeometry {
    pub surface_radius_m: f64,
    pub dense_top_radius_m: f64,
    pub outer_top_radius_m: f64,
}

/// Vertical/spatial atmospheric density profile evaluated along ray segments.
pub trait DensityModel {
    /// Returns `[molecular_air, low_aerosol, ozone, strat_aerosol]` density at radius `r`,
    /// local radial cosine `mu`, for a segment of length `ds`.
    fn sample_segment(
        &self,
        r: f64,
        mu: f64,
        ds: f64,
        include_mixed_layer: bool,
    ) -> SpeciesDensities;

    /// Optional sharp well-mixed boundary layer `(top_radius_m, low_aerosol_fraction)`.
    ///
    /// When provided, the returned `(top_radius_m, low_aerosol_fraction)` must match the
    /// uniform low-aerosol fraction added by `sample_segment(..., include_mixed_layer = true)`
    /// and omitted when `include_mixed_layer == false`. [`integrate_optical_column`] passes
    /// `include_mixed_layer = false` and adds the exact sphere chord analytically via
    /// [`ShellGeometry::ray_chord_inside`], while [`march_ray_bounds`] passes `true`.
    fn mixed_layer(&self) -> Option<(f64, f64)> {
        None
    }
}

/// Band-resolved extinction, scattering, ozone absorption, and surface albedo parameters.
#[derive(Clone, Debug)]
pub struct OpticalMedium {
    pub rayleigh_ext: BandSpectrum,
    pub aerosol_ext: BandSpectrum,
    pub aerosol_sca: BandSpectrum,
    pub strat_ext: BandSpectrum,
    pub strat_sca: BandSpectrum,
    pub ozone_ext: BandSpectrum,
    pub ground_albedo: BandSpectrum,
    pub multi_scatter_gain: f64,
}

impl OpticalMedium {
    /// Total extinction coefficient (`m^-1`) summed over all four atmospheric species.
    #[inline]
    pub fn total_extinction(&self, d: SpeciesDensities) -> BandSpectrum {
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = self.rayleigh_ext[k] * d[0]
                + self.aerosol_ext[k] * d[1]
                + self.ozone_ext[k] * d[2]
                + self.strat_ext[k] * d[3];
        }
        out
    }

    /// Total scattering coefficient (`m^-1`) summed over molecular and aerosol species.
    #[inline]
    pub fn total_scattering(&self, d: SpeciesDensities) -> BandSpectrum {
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = self.rayleigh_ext[k] * d[0]
                + self.aerosol_sca[k] * d[1]
                + self.strat_sca[k] * d[3];
        }
        out
    }

    /// Molecular Rayleigh scattering coefficient (`m^-1`).
    #[inline]
    pub fn molecular_scattering(&self, d: SpeciesDensities) -> BandSpectrum {
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = self.rayleigh_ext[k] * d[0];
        }
        out
    }

    /// Lower-tropospheric aerosol scattering coefficient (`m^-1`).
    #[inline]
    pub fn low_aerosol_scattering(&self, d: SpeciesDensities) -> BandSpectrum {
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = self.aerosol_sca[k] * d[1];
        }
        out
    }

    /// Stratospheric aerosol scattering coefficient (`m^-1`).
    #[inline]
    pub fn strat_scattering(&self, d: SpeciesDensities) -> BandSpectrum {
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = self.strat_sca[k] * d[3];
        }
        out
    }
}

/// Solves `(r + t * mu)^2 + r^2 * (1 - mu^2) <= bound_radius^2` in cancellation-free form,
/// returning `Some((t_lo, t_hi, sqrt_delta))` when the line intersects the sphere.
#[inline]
fn line_sphere_roots(r: f64, mu: f64, bound_radius: f64) -> Option<(f64, f64, f64)> {
    let b = r * mu;
    let c = (r - bound_radius) * (r + bound_radius);
    let delta = b * b - c;
    if delta <= 0.0 {
        return None;
    }
    let sqrt_d = delta.sqrt();
    let (t_lo, t_hi) = if b >= 0.0 {
        let denom = b + sqrt_d;
        let hi = if denom > 0.0 { -c / denom } else { 0.0 };
        (-b - sqrt_d, hi)
    } else {
        let denom = -b + sqrt_d;
        let lo = if denom > 0.0 { c / denom } else { 0.0 };
        (lo, -b + sqrt_d)
    };
    Some((t_lo, t_hi, sqrt_d))
}

impl ShellGeometry {
    /// Cosine of the local horizon grazing angle (negative at altitudes above `surface_radius_m`).
    ///
    /// Uses factored `(1 - s)(1 + s)` to avoid cancellation near the surface.
    #[inline]
    pub fn grazing_cosine(&self, r: f64) -> f64 {
        if r <= self.surface_radius_m || r <= 0.0 {
            return 0.0;
        }
        let s = (self.surface_radius_m / r).clamp(0.0, 1.0);
        -((1.0 - s) * (1.0 + s)).max(0.0).sqrt()
    }

    /// Returns `true` when the ray from `(r, mu)` intersects the planetary surface sphere.
    #[inline]
    pub fn ray_hits_surface(&self, r: f64, mu: f64) -> bool {
        if mu >= 0.0 {
            return false;
        }
        if r <= self.surface_radius_m {
            return true;
        }
        let b = r * mu;
        let delta = (self.surface_radius_m - r) * (self.surface_radius_m + r) + b * b;
        delta >= 0.0
    }

    /// Cancellation-free distance along ray `(r, mu)` to sphere `target_radius`.
    ///
    /// Uses factored `r^2 - R^2 = (r - R)(r + R)` and the Citardauq identity so near-tangent
    /// planetary-scale intersections retain sub-millimeter precision.
    #[inline]
    pub fn dist_to_shell(&self, r: f64, mu: f64, target_radius: f64, near_root: bool) -> f64 {
        let b = r * mu;
        let c = (r - target_radius) * (r + target_radius);
        let delta = b * b - c;
        if delta <= 0.0 {
            // Exact or rounding-perturbed tangent ray: closest approach is t = -b.
            return (-b).max(0.0);
        }
        let sqrt_d = delta.sqrt();
        if near_root {
            if b < 0.0 {
                let denom = -b + sqrt_d;
                if denom > 0.0 {
                    (c / denom).max(0.0)
                } else {
                    0.0
                }
            } else {
                (-b - sqrt_d).max(0.0)
            }
        } else if b >= 0.0 {
            let denom = b + sqrt_d;
            if denom > 0.0 {
                (-c / denom).max(0.0)
            } else {
                0.0
            }
        } else {
            (-b + sqrt_d).max(0.0)
        }
    }

    /// Distance to exit the dense atmospheric shell (far root).
    #[inline]
    pub fn dist_to_dense_top(&self, r: f64, mu: f64) -> f64 {
        self.dist_to_shell(r, mu, self.dense_top_radius_m, false)
    }

    /// Distance to exit the outer atmospheric shell (far root).
    #[inline]
    pub fn dist_to_outer_top(&self, r: f64, mu: f64) -> f64 {
        self.dist_to_shell(r, mu, self.outer_top_radius_m, false)
    }

    /// Distance to strike the planetary surface sphere (near root).
    #[inline]
    pub fn dist_to_surface(&self, r: f64, mu: f64) -> f64 {
        self.dist_to_shell(r, mu, self.surface_radius_m, true)
    }

    /// Exact radius reached after travelling `dist` along ray `(r, mu)`.
    ///
    /// Written as a sum of two non-negative squares to eliminate catastrophic cancellation.
    #[inline]
    pub fn radius_after(&self, r: f64, mu: f64, dist: f64) -> f64 {
        let radial = r + mu * dist;
        let sin2 = ((1.0 - mu) * (1.0 + mu)).max(0.0);
        (radial * radial + sin2 * dist * dist).max(0.0).sqrt()
    }

    /// Exact fraction in `[0, 1]` of the centred segment `t in [-ds/2, ds/2]` around `(r, mu)`
    /// that lies inside the sphere of radius `bound_radius`.
    pub fn segment_chord_inside(&self, r: f64, mu: f64, ds: f64, bound_radius: f64) -> f64 {
        if !ds.is_finite() || ds < 0.0 || !bound_radius.is_finite() || bound_radius <= 0.0 {
            return 0.0;
        }
        if ds == 0.0 {
            return if r.is_finite() && r < bound_radius {
                1.0
            } else {
                0.0
            };
        }
        let Some((t_lo, t_hi, _)) = line_sphere_roots(r, mu, bound_radius) else {
            return 0.0;
        };
        let half = 0.5 * ds;
        let a = t_lo.max(-half);
        let z = t_hi.min(half);
        if z <= a {
            0.0
        } else {
            ((z - a) / ds).clamp(0.0, 1.0)
        }
    }

    /// Exact length of the half-line `t >= 0` from `(r, mu)` lying inside `bound_radius`.
    pub fn ray_chord_inside(&self, r: f64, mu: f64, bound_radius: f64) -> f64 {
        if bound_radius <= 0.0 {
            return 0.0;
        }
        let Some((t_lo, t_hi, sqrt_d)) = line_sphere_roots(r, mu, bound_radius) else {
            return 0.0;
        };
        if t_hi <= 0.0 {
            0.0
        } else if t_lo >= 0.0 {
            2.0 * sqrt_d
        } else {
            t_hi
        }
    }
}

/// Integrates column densities for all four species along `(r, mu)` to the dense shell top
/// using quadratically clustered composite 2-point Gauss-Legendre quadrature.
///
/// When `include_mixed_layer` is `true` and [`DensityModel::mixed_layer`] returns `Some`,
/// the well-mixed slab contribution is added analytically using [`ShellGeometry::ray_chord_inside`]
/// rather than via quadrature, preventing step-edge ringing.
pub fn integrate_optical_column<D: DensityModel>(
    shell: &ShellGeometry,
    density: &D,
    r: f64,
    mu: f64,
    segments: usize,
    include_mixed_layer: bool,
    check_surface: bool,
) -> Option<SpeciesDensities> {
    if check_surface && shell.ray_hits_surface(r, mu) {
        return None;
    }

    let mut out = [0.0_f64; 4];
    let length = shell.dist_to_dense_top(r, mu);
    if length > 0.0 && segments > 0 {
        let b = r * mu;
        for i in 0..segments {
            let (t0, t1) = quadratic_segment_bounds(i, segments, length);
            let ds = t1 - t0;
            for (t, w) in gauss2_segment(t0, t1) {
                let rp = shell.radius_after(r, mu, t);
                let mu_p = if rp > 0.0 {
                    ((b + t) / rp).clamp(-1.0, 1.0)
                } else {
                    mu
                };
                let d = density.sample_segment(rp, mu_p, ds, false);
                for s in 0..4 {
                    out[s] += d[s] * w;
                }
            }
        }
    }

    if include_mixed_layer {
        if let Some((r_top, frac)) = density.mixed_layer() {
            if frac > 0.0 && r_top > 0.0 {
                let chord = shell.ray_chord_inside(r, mu, r_top);
                out[1] += frac * chord;
            }
        }
    }

    Some(out)
}

/// Computes exact Beer-Lambert transmittance along `(r, mu)` to the dense shell top,
/// returning `[0.0; SPECTRAL_BANDS]` if blocked by the planet surface.
pub fn exact_column_transmittance<D: DensityModel>(
    shell: &ShellGeometry,
    density: &D,
    medium: &OpticalMedium,
    r: f64,
    mu: f64,
    segments: usize,
) -> BandSpectrum {
    let Some(col) = integrate_optical_column(shell, density, r, mu, segments, true, true) else {
        return [0.0_f64; SPECTRAL_BANDS];
    };
    let ext = medium.total_extinction(col);
    let mut out = [0.0_f64; SPECTRAL_BANDS];
    for k in 0..SPECTRAL_BANDS {
        out[k] = (-ext[k].max(0.0)).exp();
    }
    out
}

/// Configuration for the analytic linear limb-darkened solar penumbra integrator.
#[derive(Clone, Copy, Debug)]
pub struct LimbPenumbraConfig {
    pub angular_radius_rad: f64,
    pub limb_darkening: f64,
    pub strip_count: usize,
    pub blend_start_radii: f64,
    pub blend_end_radii: f64,
}

/// Configuration for precomputing [`TransmittanceLut`].
#[derive(Clone, Copy, Debug)]
pub struct TransmittanceLutConfig {
    pub height_samples: usize,
    pub angle_samples: usize,
    pub column_segments: usize,
    pub penumbra: LimbPenumbraConfig,
}

/// Precomputed altitude row lookup key for fast repeated [`TransmittanceLut::eval_at`] calls.
#[derive(Clone, Copy, Debug, Default)]
pub struct AltitudeKey {
    pub r: f64,
    pub above_dense: bool,
    pub h0: usize,
    pub h1: usize,
    pub h_frac: f64,
    pub mu_graze: f64,
    pub mu_clear: f64,
    pub mu_hidden: f64,
    pub mu_blend_end: f64,
}

/// Precomputed atmospheric transmittance table over squared height and grazing-angle warps,
/// with analytic mixed-layer chord attenuation, linear limb-darkened penumbra integration,
/// and mesosphere re-entry support above `dense_top_radius_m`.
pub struct TransmittanceLut {
    shell: ShellGeometry,
    height_samples: usize,
    angle_samples: usize,
    penumbra: LimbPenumbraConfig,
    mixed_layer: Option<(f64, BandSpectrum)>,
    table: Vec<[f32; SPECTRAL_BANDS]>,
}

/// Analytic cumulative flux of a unit solar disc with linear limb darkening `u`
/// integrated over normalized vertical chord height `t in [-1, y]`.
#[inline]
fn limb_darkened_cdf(y: f64, u: f64) -> f64 {
    let yc = y.clamp(-1.0, 1.0);
    let s = ((1.0 - yc) * (1.0 + yc)).max(0.0).sqrt();
    let uniform_part = yc * s + yc.asin() + FRAC_PI_2;
    let dark_part = (PI * 0.5) * (yc - yc * yc * yc / 3.0 + 2.0 / 3.0);
    (1.0 - u) * uniform_part + u * dark_part
}

/// Smoothstep mapping `[a, b]` to `[0, 1]`.
#[inline]
fn smoothstep(a: f64, b: f64, x: f64) -> f64 {
    if b <= a {
        return if x >= b { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl TransmittanceLut {
    /// Builds the transmittance lookup table over `[surface_radius_m, dense_top_radius_m]`.
    ///
    /// Mixed-layer extinction is excluded from the rasterized table and applied analytically
    /// at lookup time using [`ShellGeometry::ray_chord_inside`].
    pub fn build<D: DensityModel>(
        shell: &ShellGeometry,
        density: &D,
        medium: &OpticalMedium,
        cfg: &TransmittanceLutConfig,
    ) -> Self {
        let nh = cfg.height_samples.max(2);
        let na = cfg.angle_samples.max(2);
        let mut table = Vec::with_capacity(nh * na);
        let thickness = (shell.dense_top_radius_m - shell.surface_radius_m).max(0.0);

        for ih in 0..nh {
            let uh = ih as f64 / (nh - 1) as f64;
            let r = shell.surface_radius_m + thickness * uh * uh;
            let mu_graze = shell.grazing_cosine(r);
            let span = (1.0 - mu_graze).max(0.0);
            for ia in 0..na {
                let ua = ia as f64 / (na - 1) as f64;
                let mu = (mu_graze + span * ua * ua).clamp(-1.0, 1.0);
                let col = integrate_optical_column(
                    shell,
                    density,
                    r,
                    mu,
                    cfg.column_segments,
                    false,
                    false,
                )
                .unwrap_or([0.0; 4]);
                let ext = medium.total_extinction(col);
                let mut entry = [0.0_f32; SPECTRAL_BANDS];
                for k in 0..SPECTRAL_BANDS {
                    entry[k] = (-ext[k].max(0.0)).exp() as f32;
                }
                table.push(entry);
            }
        }

        let mixed_layer = density.mixed_layer().and_then(|(r_top, frac)| {
            if frac > 0.0 && r_top > 0.0 {
                let mut ext = [0.0_f64; SPECTRAL_BANDS];
                for k in 0..SPECTRAL_BANDS {
                    ext[k] = medium.aerosol_ext[k] * frac;
                }
                Some((r_top, ext))
            } else {
                None
            }
        });

        Self {
            shell: *shell,
            height_samples: nh,
            angle_samples: na,
            penumbra: cfg.penumbra,
            mixed_layer,
            table,
        }
    }

    /// Computes the reusable lookup key for altitude radius `r`.
    pub fn altitude_key(&self, r: f64) -> AltitudeKey {
        let r_surf = self.shell.surface_radius_m;
        let r_dense = self.shell.dense_top_radius_m;
        let above_dense = r > r_dense;
        let r_clamped = r.clamp(r_surf, r_dense);

        let thickness = (r_dense - r_surf).max(1.0);
        let uh = ((r_clamped - r_surf) / thickness).clamp(0.0, 1.0).sqrt();
        let hf = uh * (self.height_samples - 1) as f64;
        let h0 = (hf.floor() as usize).min(self.height_samples - 2);
        let h1 = h0 + 1;
        let h_frac = (hf - h0 as f64).clamp(0.0, 1.0);

        let mu_graze = self.shell.grazing_cosine(r_clamped);
        let alpha = self.penumbra.angular_radius_rad.max(0.0);
        let theta_limb = mu_graze.clamp(-1.0, 1.0).acos();
        let mu_clear = (theta_limb - alpha).max(0.0).cos();
        let mu_hidden = (theta_limb + alpha).min(PI).cos();
        let blend_start = self.penumbra.blend_start_radii.max(1.0);
        let blend_end = self.penumbra.blend_end_radii.max(blend_start);
        let mu_blend_end = (theta_limb - blend_end * alpha).max(0.0).cos();

        AltitudeKey {
            r: if above_dense { r } else { r_clamped },
            above_dense,
            h0,
            h1,
            h_frac,
            mu_graze,
            mu_clear,
            mu_hidden,
            mu_blend_end,
        }
    }

    /// Bilinearly samples the rasterized smooth table and multiplies by exact analytic
    /// mixed-layer chord transmittance when configured.
    #[inline]
    fn sample_direct(&self, key: &AltitudeKey, mu: f64) -> BandSpectrum {
        let span = (1.0 - key.mu_graze).max(1.0e-12);
        let ua = ((mu - key.mu_graze) / span).clamp(0.0, 1.0).sqrt();
        let af = ua * (self.angle_samples - 1) as f64;
        let a0 = (af.floor() as usize).min(self.angle_samples - 2);
        let a1 = a0 + 1;
        let a_frac = (af - a0 as f64).clamp(0.0, 1.0);

        let row0 = key.h0 * self.angle_samples;
        let row1 = key.h1 * self.angle_samples;
        let p00 = self.table[row0 + a0];
        let p01 = self.table[row0 + a1];
        let p10 = self.table[row1 + a0];
        let p11 = self.table[row1 + a1];

        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            let v0 = p00[k] as f64 + a_frac * (p01[k] as f64 - p00[k] as f64);
            let v1 = p10[k] as f64 + a_frac * (p11[k] as f64 - p10[k] as f64);
            out[k] = v0 + key.h_frac * (v1 - v0);
        }

        if let Some((r_top, ref ml_ext)) = self.mixed_layer {
            let chord = self.shell.ray_chord_inside(key.r, mu, r_top);
            if chord > 0.0 {
                for k in 0..SPECTRAL_BANDS {
                    out[k] *= (-ml_ext[k] * chord).exp();
                }
            }
        }

        out
    }

    /// Evaluates transmittance at radius `r` and local zenith cosine `mu`.
    #[inline]
    pub fn eval(&self, r: f64, mu: f64) -> BandSpectrum {
        if r > self.shell.dense_top_radius_m {
            return self.eval_above_dense(r, mu);
        }
        let key = self.altitude_key(r);
        self.eval_at(&key, mu)
    }

    /// Evaluates transmittance for an observer strictly above `dense_top_radius_m`,
    /// re-entering the dense shell when a downward ray intersects it.
    fn eval_above_dense(&self, r: f64, mu: f64) -> BandSpectrum {
        if mu >= 0.0 {
            return [1.0_f64; SPECTRAL_BANDS];
        }
        let r_dense = self.shell.dense_top_radius_m;
        let b = r * mu;
        let delta = (r_dense - r) * (r_dense + r) + b * b;
        if delta <= 0.0 {
            return [1.0_f64; SPECTRAL_BANDS];
        }
        let t_entry = self.shell.dist_to_shell(r, mu, r_dense, true);
        let mu_entry = ((b + t_entry) / r_dense).clamp(-1.0, 1.0);
        let entry_key = self.altitude_key(r_dense);
        self.eval_at(&entry_key, mu_entry)
    }

    /// Evaluates transmittance using a precomputed [`AltitudeKey`].
    ///
    /// Applies exact linear limb-darkened penumbra integration across the planet limb
    /// and smoothly blends into the direct centre lookup.
    pub fn eval_at(&self, key: &AltitudeKey, mu: f64) -> BandSpectrum {
        if key.above_dense {
            return self.eval_above_dense(key.r, mu);
        }
        let alpha = self.penumbra.angular_radius_rad;
        if alpha <= 0.0 || self.penumbra.strip_count == 0 {
            return if mu < key.mu_graze {
                [0.0_f64; SPECTRAL_BANDS]
            } else {
                self.sample_direct(key, mu)
            };
        }
        if mu >= key.mu_blend_end {
            return self.sample_direct(key, mu);
        }
        if mu <= key.mu_hidden {
            return [0.0_f64; SPECTRAL_BANDS];
        }

        let u = self.penumbra.limb_darkening.clamp(0.0, 1.0);
        let total_flux = PI * (1.0 - u / 3.0);
        let theta_limb = key.mu_graze.clamp(-1.0, 1.0).acos();
        let theta_sun = mu.clamp(-1.0, 1.0).acos();
        // Distance of solar disc center above the planet limb measured in solar radii.
        let sep_radii = (theta_limb - theta_sun) / alpha;
        let lowest = (-sep_radii).clamp(-1.0, 1.0);

        let blend_start = self.penumbra.blend_start_radii.max(1.0);
        let blend_end = self.penumbra.blend_end_radii.max(blend_start);

        let strips = self.penumbra.strip_count;
        let span = 1.0 - lowest;
        let inv_n = 1.0 / strips as f64;
        let mut pen = [0.0_f64; SPECTRAL_BANDS];
        let mut prev_cdf = limb_darkened_cdf(lowest, u);

        for i in 0..strips {
            let y1 = if i + 1 == strips {
                1.0
            } else {
                lowest + span * ((i + 1) as f64 * inv_n)
            };
            let next_cdf = limb_darkened_cdf(y1, u);
            let w_strip = (next_cdf - prev_cdf).max(0.0) / total_flux;
            prev_cdf = next_cdf;

            if w_strip <= 0.0 {
                continue;
            }
            let y_mid = lowest + span * ((i as f64 + 0.5) * inv_n);
            let delta_limb = (sep_radii + y_mid) * alpha;
            let mu_strip = (theta_limb - delta_limb).clamp(0.0, PI).cos().max(key.mu_graze);
            let t_strip = self.sample_direct(key, mu_strip);
            for k in 0..SPECTRAL_BANDS {
                pen[k] += w_strip * t_strip[k];
            }
        }

        let blend = smoothstep(blend_start, blend_end, sep_radii);
        if blend <= 0.0 {
            return pen;
        }
        let centre = self.sample_direct(key, mu);
        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            out[k] = pen[k] + blend * (centre[k] - pen[k]);
        }
        out
    }
}

/// Configuration for building [`MultiOrderField`].
#[derive(Clone, Copy, Debug)]
pub struct MultiOrderConfig {
    pub height_samples: usize,
    pub coarse_angle_samples: usize,
    pub dense_angle_samples: usize,
    /// Half-width in radians around the solar zenith angle `acos(sun_mu)` covered by the
    /// table (clamped to `[0, pi]`; e.g. `9 deg` = `0.157 rad` with 11 coarse / 91 dense knots).
    pub angle_reach_rad: f64,
    pub dense_ray_steps: usize,
    pub outer_ray_steps: usize,
    pub base_directions: usize,
    pub twilight_directions: usize,
    /// Depression angle below the horizon (radians) where twilight quadrature blend starts.
    pub twilight_blend_start_rad: f64,
    /// Depression angle below the horizon (radians) where twilight quadrature fully engages.
    pub twilight_blend_end_rad: f64,
    /// Positive floor applied prior to log-space monotone cubic resampling.
    pub log_floor: f64,
}

/// Precomputed height row key for [`MultiOrderField::eval`].
#[derive(Clone, Copy, Debug, Default)]
pub struct ScatterHeightKey {
    pub h0: usize,
    pub h1: usize,
    pub h_frac: f64,
}

/// Precomputed isotropic multiple-scattering field `Psi(r, mu_sun)`.
///
/// Summed via the exact geometric Neumann series `L2 / (1 - f_ms)` with adaptive twilight
/// Fibonacci sphere quadrature over a focused solar-zenith window centered at `acos(sun_mu)`
/// and resampled in log space using Fritsch-Butland monotone cubic Hermite interpolation.
pub struct MultiOrderField {
    shell: ShellGeometry,
    height_samples: usize,
    dense_angle_samples: usize,
    theta_min: f64,
    theta_max: f64,
    table: Vec<[f32; SPECTRAL_BANDS]>,
}

/// Resamples a uniformly spaced curve `y[0..src.len()]` on `[0, 1]` onto `dst.len()` uniform
/// nodes using Fritsch-Butland monotone cubic Hermite interpolation.
fn resample_monotone_cubic(src: &[f64], dst: &mut [f64]) {
    let n = src.len();
    let m_out = dst.len();
    if m_out == 0 {
        return;
    }
    if n == 0 {
        dst.fill(0.0);
        return;
    }
    if n == 1 {
        dst.fill(src[0]);
        return;
    }
    if n == 2 {
        for (j, slot) in dst.iter_mut().enumerate() {
            let u = if m_out > 1 {
                j as f64 / (m_out - 1) as f64
            } else {
                0.0
            };
            *slot = src[0] + u * (src[1] - src[0]);
        }
        return;
    }

    let h = 1.0 / (n - 1) as f64;
    let inv_h = (n - 1) as f64;
    let mut delta = vec![0.0_f64; n - 1];
    for i in 0..(n - 1) {
        delta[i] = (src[i + 1] - src[i]) * inv_h;
    }

    let mut slopes = vec![0.0_f64; n];
    // Interior slopes: harmonic mean when adjacent secants share sign, else 0.
    for i in 1..(n - 1) {
        let d0 = delta[i - 1];
        let d1 = delta[i];
        if d0 * d1 > 0.0 {
            slopes[i] = (2.0 * d0 * d1) / (d0 + d1);
        }
    }

    // One-sided shape-preserving endpoint slopes (Fritsch-Butland).
    let mut m0 = 0.5 * (3.0 * delta[0] - delta[1]);
    if m0 * delta[0] <= 0.0 {
        m0 = 0.0;
    } else if delta[0] * delta[1] < 0.0 && m0.abs() > 3.0 * delta[0].abs() {
        m0 = 3.0 * delta[0];
    }
    slopes[0] = m0;

    let last = n - 2;
    let mut mn = 0.5 * (3.0 * delta[last] - delta[last - 1]);
    if mn * delta[last] <= 0.0 {
        mn = 0.0;
    } else if delta[last] * delta[last - 1] < 0.0 && mn.abs() > 3.0 * delta[last].abs() {
        mn = 3.0 * delta[last];
    }
    slopes[n - 1] = mn;

    for (j, slot) in dst.iter_mut().enumerate() {
        let u = if m_out > 1 {
            j as f64 / (m_out - 1) as f64
        } else {
            0.0
        };
        let pos = (u * (n - 1) as f64).clamp(0.0, (n - 1) as f64);
        let i = (pos.floor() as usize).min(n - 2);
        let t = (pos - i as f64).clamp(0.0, 1.0);
        let t2 = t * t;
        let t3 = t2 * t;
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        *slot = h00 * src[i] + h10 * h * slopes[i] + h01 * src[i + 1] + h11 * h * slopes[i + 1];
    }
}

/// Evaluates directional transfer fraction and second-order source over a set of Fibonacci
/// directions for a single altitude `r` and all coarse solar zenith angles.
#[allow(clippy::too_many_arguments)]
fn accumulate_multi_order_row<D: DensityModel>(
    shell: &ShellGeometry,
    density: &D,
    medium: &OpticalMedium,
    trans_lut: &TransmittanceLut,
    r: f64,
    dirs: &[[f64; 3]],
    sun_vecs: &[[f64; 3]],
    dense_steps: usize,
    outer_steps: usize,
) -> (BandSpectrum, Vec<BandSpectrum>) {
    let n_sun = sun_vecs.len();
    let mut f_ms = [0.0_f64; SPECTRAL_BANDS];
    let mut l2 = vec![[0.0_f64; SPECTRAL_BANDS]; n_sun];
    if dirs.is_empty() {
        return (f_ms, l2);
    }

    let inv_4pi = 1.0 / (4.0 * PI);
    let inv_pi = 1.0 / PI;
    let inv_n = 1.0 / dirs.len() as f64;
    let mut bounds = Vec::with_capacity(dense_steps + outer_steps + 4);
    let mut step_data: Vec<(f64, f64, BandSpectrum, AltitudeKey)> =
        Vec::with_capacity(dense_steps + outer_steps + 2);

    for d in dirs {
        let view_sin = d[1].clamp(-1.0, 1.0);
        let hits_ground = shell.ray_hits_surface(r, view_sin);
        bounds.clear();
        build_escape_bounds(shell, r, view_sin, 0.0, dense_steps, outer_steps, &mut bounds);

        step_data.clear();
        let mut depth = [0.0_f64; SPECTRAL_BANDS];
        if bounds.len() >= 2 {
            for pair in bounds.windows(2) {
                let t0 = pair[0];
                let t1 = pair[1];
                let ds = t1 - t0;
                if ds <= 0.0 {
                    continue;
                }
                let tm = 0.5 * (t0 + t1);
                let rm = shell.radius_after(r, view_sin, tm);
                let mu_m = if rm > 0.0 {
                    ((r * view_sin + tm) / rm).clamp(-1.0, 1.0)
                } else {
                    view_sin
                };
                let species = density.sample_segment(rm, mu_m, ds, true);
                let ext = medium.total_extinction(species);
                let sca = medium.total_scattering(species);

                let mut weight = [0.0_f64; SPECTRAL_BANDS];
                for k in 0..SPECTRAL_BANDS {
                    let tau = ext[k] * ds;
                    let t_prev = (-depth[k]).exp();
                    let w_step = step_transmittance_weight(tau);
                    weight[k] = t_prev * w_step * sca[k] * ds;
                    f_ms[k] += weight[k];
                    depth[k] += tau;
                }

                let t_key = trans_lut.altitude_key(rm);
                step_data.push((tm, rm, weight, t_key));
            }
        }

        let ground_info = if hits_ground {
            let mut t_end = [0.0_f64; SPECTRAL_BANDS];
            for k in 0..SPECTRAL_BANDS {
                t_end[k] = (-depth[k]).exp();
            }
            Some((
                t_end,
                shell.dist_to_surface(r, view_sin),
                trans_lut.altitude_key(shell.surface_radius_m),
            ))
        } else {
            None
        };

        for (si, s_vec) in sun_vecs.iter().enumerate() {
            let view_dot_sun = d[0] * s_vec[0] + d[1] * s_vec[1] + d[2] * s_vec[2];
            let r_sun_y = r * s_vec[1];
            let acc = &mut l2[si];

            for &(tm, rm, ref weight, ref t_key) in &step_data {
                let mu_sun_p = if rm > 0.0 {
                    ((r_sun_y + tm * view_dot_sun) / rm).clamp(-1.0, 1.0)
                } else {
                    s_vec[1]
                };
                let t_sun = trans_lut.eval_at(t_key, mu_sun_p);
                for k in 0..SPECTRAL_BANDS {
                    acc[k] += inv_4pi * weight[k] * t_sun[k];
                }
            }

            if let Some((ref t_end, dist_ground, ref g_key)) = ground_info {
                let mu_sun_g =
                    ((r_sun_y + dist_ground * view_dot_sun) / shell.surface_radius_m)
                        .clamp(-1.0, 1.0);
                if mu_sun_g > 0.0 {
                    let t_sun_g = trans_lut.eval_at(g_key, mu_sun_g);
                    for k in 0..SPECTRAL_BANDS {
                        acc[k] += t_end[k]
                            * t_sun_g[k]
                            * (medium.ground_albedo[k].max(0.0) * inv_pi)
                            * mu_sun_g;
                    }
                }
            }
        }
    }

    for v in &mut f_ms {
        *v *= inv_n;
    }
    for row in &mut l2 {
        for v in row {
            *v *= inv_n;
        }
    }

    (f_ms, l2)
}

impl MultiOrderField {
    /// Builds the precomputed isotropic multiple-scattering field over squared altitude warp
    /// and a focused solar zenith window `[acos(sun_mu) - angle_reach_rad, acos(sun_mu) + angle_reach_rad]`
    /// clamped to `[0, pi]`.
    pub fn build<D: DensityModel>(
        shell: &ShellGeometry,
        density: &D,
        medium: &OpticalMedium,
        trans_lut: &TransmittanceLut,
        sun_mu: f64,
        cfg: &MultiOrderConfig,
    ) -> Self {
        let nh = cfg.height_samples.max(2);
        let nc = cfg.coarse_angle_samples.max(2);
        let nd = cfg.dense_angle_samples.max(2);
        let reach = cfg.angle_reach_rad.clamp(0.01, PI);
        let theta_sun = sun_mu.clamp(-1.0, 1.0).acos();
        let theta_min = (theta_sun - reach).clamp(0.0, PI);
        let theta_max = (theta_sun + reach).clamp(0.0, PI);
        let (theta_min, theta_max) = if theta_max > theta_min {
            (theta_min, theta_max)
        } else {
            (0.0, reach.min(PI))
        };
        let theta_span = theta_max - theta_min;
        let log_floor = cfg.log_floor.max(1.0e-30);
        let gain = medium.multi_scatter_gain.max(0.0);

        let base_dirs = fibonacci_sphere(cfg.base_directions.max(4));
        let use_twilight = cfg.twilight_directions > cfg.base_directions;
        let twilight_dirs = if use_twilight {
            fibonacci_sphere(cfg.twilight_directions)
        } else {
            Vec::new()
        };

        let mut sun_vecs = Vec::with_capacity(nc);
        let mut depressions = Vec::with_capacity(nc);
        for ic in 0..nc {
            let theta = theta_min + theta_span * (ic as f64 / (nc - 1) as f64);
            let sy = theta.cos();
            let sx = theta.sin();
            sun_vecs.push([sx, sy, 0.0]);
            depressions.push(theta - FRAC_PI_2);
        }

        let mut table = vec![[0.0_f32; SPECTRAL_BANDS]; nh * nd];
        let mut coarse_log = vec![0.0_f64; nc];
        let mut dense_log = vec![0.0_f64; nd];
        let thickness = (shell.dense_top_radius_m - shell.surface_radius_m).max(0.0);

        for ih in 0..nh {
            let uh = ih as f64 / (nh - 1) as f64;
            let r = shell.surface_radius_m + thickness * uh * uh;

            let (f_base, l2_base) = accumulate_multi_order_row(
                shell,
                density,
                medium,
                trans_lut,
                r,
                &base_dirs,
                &sun_vecs,
                cfg.dense_ray_steps,
                cfg.outer_ray_steps,
            );
            let twilight_pair = if use_twilight {
                Some(accumulate_multi_order_row(
                    shell,
                    density,
                    medium,
                    trans_lut,
                    r,
                    &twilight_dirs,
                    &sun_vecs,
                    cfg.dense_ray_steps,
                    cfg.outer_ray_steps,
                ))
            } else {
                None
            };

            for k in 0..SPECTRAL_BANDS {
                for ic in 0..nc {
                    let (f_val, l2_val) = if let Some((ref f_tw, ref l2_tw)) = twilight_pair {
                        let w = smoothstep(
                            cfg.twilight_blend_start_rad,
                            cfg.twilight_blend_end_rad,
                            depressions[ic],
                        );
                        (
                            f_base[k] + w * (f_tw[k] - f_base[k]),
                            l2_base[ic][k] + w * (l2_tw[ic][k] - l2_base[ic][k]),
                        )
                    } else {
                        (f_base[k], l2_base[ic][k])
                    };

                    let f_clamped = f_val.clamp(0.0, 0.99);
                    let psi = gain * l2_val.max(0.0) / (1.0 - f_clamped);
                    coarse_log[ic] = psi.max(log_floor).ln();
                }

                resample_monotone_cubic(&coarse_log, &mut dense_log);
                let row_offset = ih * nd;
                for id in 0..nd {
                    table[row_offset + id][k] = dense_log[id].exp() as f32;
                }
            }
        }

        Self {
            shell: *shell,
            height_samples: nh,
            dense_angle_samples: nd,
            theta_min,
            theta_max,
            table,
        }
    }

    /// Computes the reusable height row interpolation key for radius `r`.
    #[inline]
    pub fn height_key(&self, r: f64) -> ScatterHeightKey {
        let r_surf = self.shell.surface_radius_m;
        let r_dense = self.shell.dense_top_radius_m;
        let thickness = (r_dense - r_surf).max(1.0);
        let uh = ((r.clamp(r_surf, r_dense) - r_surf) / thickness)
            .clamp(0.0, 1.0)
            .sqrt();
        let hf = uh * (self.height_samples - 1) as f64;
        let h0 = (hf.floor() as usize).min(self.height_samples - 2);
        let h1 = h0 + 1;
        let h_frac = (hf - h0 as f64).clamp(0.0, 1.0);
        ScatterHeightKey { h0, h1, h_frac }
    }

    /// Bilinearly evaluates the isotropic multiple-scattering source `Psi(r, mu_sun)`,
    /// clamping zenith angles safely to the precomputed `[theta_min, theta_max]` window.
    #[inline]
    pub fn eval(&self, key: ScatterHeightKey, mu_sun: f64) -> BandSpectrum {
        let theta = mu_sun.clamp(-1.0, 1.0).acos();
        let span = (self.theta_max - self.theta_min).max(1.0e-12);
        let u = ((theta - self.theta_min) / span).clamp(0.0, 1.0);
        let af = u * (self.dense_angle_samples - 1) as f64;
        let a0 = (af.floor() as usize).min(self.dense_angle_samples - 2);
        let a1 = a0 + 1;
        let a_frac = (af - a0 as f64).clamp(0.0, 1.0);

        let row0 = key.h0 * self.dense_angle_samples;
        let row1 = key.h1 * self.dense_angle_samples;
        let p00 = self.table[row0 + a0];
        let p01 = self.table[row0 + a1];
        let p10 = self.table[row1 + a0];
        let p11 = self.table[row1 + a1];

        let mut out = [0.0_f64; SPECTRAL_BANDS];
        for k in 0..SPECTRAL_BANDS {
            let v0 = p00[k] as f64 + a_frac * (p01[k] as f64 - p00[k] as f64);
            let v1 = p10[k] as f64 + a_frac * (p11[k] as f64 - p10[k] as f64);
            out[k] = v0 + key.h_frac * (v1 - v0);
        }
        out
    }
}

/// Pre-weighted ray-march sample independent of solar azimuth and phase functions.
#[derive(Clone, Copy, Debug)]
pub struct RaySample {
    pub dist_m: f64,
    pub radius_m: f64,
    pub air_weight: BandSpectrum,
    pub aerosol_weight: BandSpectrum,
    pub strat_weight: BandSpectrum,
    pub trans_key: AltitudeKey,
    pub scatter_key: ScatterHeightKey,
}

/// Phase-free spectral radiance components accumulated along a view ray.
#[derive(Clone, Copy, Debug, Default)]
pub struct PhaseSplitRadiance {
    pub air: BandSpectrum,
    pub aerosol: BandSpectrum,
    pub strat: BandSpectrum,
    pub multi: BandSpectrum,
}

/// Appends quadratically distributed step boundaries over `[from, to]` into `out`.
///
/// When `crowd_start` is `true`, nodes cluster near `from`; otherwise they cluster near `to`.
pub fn build_quadratic_bounds(
    from: f64,
    to: f64,
    steps: usize,
    crowd_start: bool,
    out: &mut Vec<f64>,
) {
    if steps == 0 || to <= from {
        return;
    }
    let tol = 1.0e-12 * to.abs().max(from.abs()).max(1.0);
    if out
        .last()
        .is_none_or(|&last| (last - from).abs() > tol)
    {
        out.push(from);
    }
    let span = to - from;
    let inv_n = 1.0 / steps as f64;
    for i in 1..=steps {
        let u = i as f64 * inv_n;
        let f = if crowd_start {
            u * u
        } else {
            let v = 1.0 - u;
            1.0 - v * v
        };
        let val = if i == steps { to } else { from + span * f };
        out.push(val);
    }
}

/// Appends ray-march boundaries starting at `from` to either the planet surface (if hit)
/// or across the dense and outer atmospheric shells.
pub fn build_escape_bounds(
    shell: &ShellGeometry,
    r0: f64,
    view_sin: f64,
    from: f64,
    dense_steps: usize,
    outer_steps: usize,
    out: &mut Vec<f64>,
) {
    if shell.ray_hits_surface(r0, view_sin) {
        let dist_surf = shell.dist_to_surface(r0, view_sin);
        build_quadratic_bounds(from, dist_surf, dense_steps, true, out);
        return;
    }
    let dist_dense = shell.dist_to_dense_top(r0, view_sin);
    let dist_outer = shell.dist_to_outer_top(r0, view_sin);
    if dist_dense > from {
        build_quadratic_bounds(from, dist_dense, dense_steps, true, out);
        if dist_outer > dist_dense {
            build_quadratic_bounds(dist_dense, dist_outer, outer_steps, true, out);
        }
    } else if dist_outer > from {
        build_quadratic_bounds(from, dist_outer, outer_steps, true, out);
    }
}

/// Generates bounds for a ray from `r0` with `mu_graze < view_sin < 0` that descends
/// to periapsis `t_min = -r0 * view_sin` and rises back out through the dense and outer shells.
///
/// Crowds the falling leg toward `t_min` (`crowd_start = false`) and the rising leg away from
/// `t_min` (`crowd_start = true`), where atmospheric density peaks.
#[allow(clippy::too_many_arguments)]
pub fn build_dipping_bounds(
    shell: &ShellGeometry,
    r0: f64,
    view_sin: f64,
    from: f64,
    fall_steps: usize,
    rise_steps: usize,
    outer_steps: usize,
    out: &mut Vec<f64>,
) {
    let t_min = -r0 * view_sin;
    let dist_dense = shell.dist_to_dense_top(r0, view_sin);
    let dist_outer = shell.dist_to_outer_top(r0, view_sin);

    let fall_end = t_min.min(dist_dense);
    if fall_end > from {
        build_quadratic_bounds(from, fall_end, fall_steps, false, out);
    }
    let rise_start = t_min.max(from);
    if dist_dense > rise_start {
        build_quadratic_bounds(rise_start, dist_dense, rise_steps, true, out);
    }
    if dist_outer > dist_dense && dist_outer > from {
        let outer_start = dist_dense.max(from);
        build_quadratic_bounds(outer_start, dist_outer, outer_steps, true, out);
    }
}

/// Marches a view ray across `bounds` using exact homogeneous step transmittance weighting,
/// returning pre-weighted samples and total end-of-ray transmittance.
#[allow(clippy::too_many_arguments)]
pub fn march_ray_bounds<D: DensityModel>(
    shell: &ShellGeometry,
    density: &D,
    medium: &OpticalMedium,
    trans_lut: &TransmittanceLut,
    multi_field: &MultiOrderField,
    r0: f64,
    view_sin: f64,
    bounds: &[f64],
    mut cumulative_depths: Option<&mut Vec<BandSpectrum>>,
) -> (Vec<RaySample>, BandSpectrum) {
    let mut depth = [0.0_f64; SPECTRAL_BANDS];
    if bounds.len() < 2 {
        return (Vec::new(), [1.0_f64; SPECTRAL_BANDS]);
    }
    let mut samples = Vec::with_capacity(bounds.len() - 1);
    let b = r0 * view_sin;

    for pair in bounds.windows(2) {
        let t0 = pair[0];
        let t1 = pair[1];
        let ds = t1 - t0;
        if ds <= 0.0 {
            continue;
        }
        let tm = 0.5 * (t0 + t1);
        let rm = shell.radius_after(r0, view_sin, tm);
        let mu_m = if rm > 0.0 {
            ((b + tm) / rm).clamp(-1.0, 1.0)
        } else {
            view_sin
        };

        let d = density.sample_segment(rm, mu_m, ds, true);
        let ext = medium.total_extinction(d);
        let sca_air = medium.molecular_scattering(d);
        let sca_aer = medium.low_aerosol_scattering(d);
        let sca_strat = medium.strat_scattering(d);

        let mut air_weight = [0.0_f64; SPECTRAL_BANDS];
        let mut aerosol_weight = [0.0_f64; SPECTRAL_BANDS];
        let mut strat_weight = [0.0_f64; SPECTRAL_BANDS];

        for k in 0..SPECTRAL_BANDS {
            let tau = ext[k] * ds;
            let t_prev = (-depth[k]).exp();
            let w_step = step_transmittance_weight(tau);
            let factor = t_prev * w_step * ds;
            air_weight[k] = factor * sca_air[k];
            aerosol_weight[k] = factor * sca_aer[k];
            strat_weight[k] = factor * sca_strat[k];
            depth[k] += tau;
        }

        if let Some(ref mut depths) = cumulative_depths {
            depths.push(depth);
        }

        samples.push(RaySample {
            dist_m: tm,
            radius_m: rm,
            air_weight,
            aerosol_weight,
            strat_weight,
            trans_key: trans_lut.altitude_key(rm),
            scatter_key: multi_field.height_key(rm),
        });
    }

    let mut trans_end = [0.0_f64; SPECTRAL_BANDS];
    for k in 0..SPECTRAL_BANDS {
        trans_end[k] = (-depth[k]).exp();
    }
    (samples, trans_end)
}

/// Integrates phase-free single- and multiple-scattered radiance along pre-marched `samples`.
///
/// If `on_step` is provided, it receives the cumulative [`PhaseSplitRadiance`] after every step.
pub fn integrate_in_scatter(
    samples: &[RaySample],
    trans_lut: &TransmittanceLut,
    multi_field: &MultiOrderField,
    r0: f64,
    sun_sin: f64,
    view_sun_cos: f64,
    mut on_step: Option<&mut dyn FnMut(&PhaseSplitRadiance)>,
) -> PhaseSplitRadiance {
    let mut acc = PhaseSplitRadiance::default();
    let r_sun_y = r0 * sun_sin;

    for s in samples {
        let mu_sun = if s.radius_m > 0.0 {
            ((r_sun_y + s.dist_m * view_sun_cos) / s.radius_m).clamp(-1.0, 1.0)
        } else {
            sun_sin
        };
        let t_sun = trans_lut.eval_at(&s.trans_key, mu_sun);
        let psi = multi_field.eval(s.scatter_key, mu_sun);

        for k in 0..SPECTRAL_BANDS {
            let aw = s.air_weight[k];
            let bw = s.aerosol_weight[k];
            let sw = s.strat_weight[k];
            let ts = t_sun[k];
            acc.air[k] += aw * ts;
            acc.aerosol[k] += bw * ts;
            acc.strat[k] += sw * ts;
            acc.multi[k] += (aw + bw + sw) * psi[k];
        }

        if let Some(cb) = on_step.as_deref_mut() {
            cb(&acc);
        }
    }

    acc
}

/// Azimuth-symmetric phase-free sky-view table storing RGB projections for molecular,
/// lower aerosol, stratospheric aerosol, and multiple-scattering planes.
pub struct PhaseFreeSkyTable {
    pub width: usize,
    pub height: usize,
    pub air: Vec<[f32; 3]>,
    pub aerosol: Vec<[f32; 3]>,
    pub strat: Vec<[f32; 3]>,
    pub multi: Vec<[f32; 3]>,
}

impl PhaseFreeSkyTable {
    /// Internal shared builder parameterized by row coordinate `v in [0, 1]` -> elevation (rad).
    #[allow(clippy::too_many_arguments)]
    fn build_with_elevation<D, C, E>(
        shell: &ShellGeometry,
        density: &D,
        medium: &OpticalMedium,
        trans_lut: &TransmittanceLut,
        multi_field: &MultiOrderField,
        observer_radius_m: f64,
        sun_sin: f64,
        width: usize,
        height: usize,
        dense_steps: usize,
        outer_steps: usize,
        project_rgb: C,
        elev_from_v: E,
    ) -> Self
    where
        D: DensityModel,
        C: Fn(&BandSpectrum) -> [f32; 3],
        E: Fn(f64) -> f64,
    {
        let w = width.max(2);
        let h = height.max(2);
        let total = w * h;
        let mut air = vec![[0.0_f32; 3]; total];
        let mut aerosol = vec![[0.0_f32; 3]; total];
        let mut strat = vec![[0.0_f32; 3]; total];
        let mut multi = vec![[0.0_f32; 3]; total];

        let sun_cos = ((1.0 - sun_sin) * (1.0 + sun_sin)).max(0.0).sqrt();
        let mut bounds = Vec::with_capacity(dense_steps + outer_steps + 4);

        for iy in 0..h {
            let v = iy as f64 / (h - 1) as f64;
            let elev = elev_from_v(v);
            let view_sin = elev.sin();
            let view_cos = elev.cos();

            bounds.clear();
            build_escape_bounds(
                shell,
                observer_radius_m,
                view_sin,
                0.0,
                dense_steps,
                outer_steps,
                &mut bounds,
            );
            let (samples, _) = march_ray_bounds(
                shell,
                density,
                medium,
                trans_lut,
                multi_field,
                observer_radius_m,
                view_sin,
                &bounds,
                None,
            );

            let row_offset = iy * w;
            for ix in 0..w {
                let u = ix as f64 / (w - 1) as f64;
                let phi = PI * u;
                let view_sun_cos =
                    (view_cos * phi.cos() * sun_cos + view_sin * sun_sin).clamp(-1.0, 1.0);
                let rad = integrate_in_scatter(
                    &samples,
                    trans_lut,
                    multi_field,
                    observer_radius_m,
                    sun_sin,
                    view_sun_cos,
                    None,
                );
                let idx = row_offset + ix;
                air[idx] = project_rgb(&rad.air);
                aerosol[idx] = project_rgb(&rad.aerosol);
                strat[idx] = project_rgb(&rad.strat);
                multi[idx] = project_rgb(&rad.multi);
            }
        }

        Self {
            width: w,
            height: h,
            air,
            aerosol,
            strat,
            multi,
        }
    }

    /// Builds a full-sphere sky-view table covering azimuth `phi in [0, pi]` and signed-squared
    /// horizon-warped elevation `[-pi/2, +pi/2]` for an observer at `observer_radius_m`.
    ///
    /// An odd `height` places a row directly on the horizon (`elev = 0.0`), while an even
    /// `height` straddles the horizon symmetrically.
    #[allow(clippy::too_many_arguments)]
    pub fn build<D, C>(
        shell: &ShellGeometry,
        density: &D,
        medium: &OpticalMedium,
        trans_lut: &TransmittanceLut,
        multi_field: &MultiOrderField,
        observer_radius_m: f64,
        sun_sin: f64,
        width: usize,
        height: usize,
        dense_steps: usize,
        outer_steps: usize,
        project_rgb: C,
    ) -> Self
    where
        D: DensityModel,
        C: Fn(&BandSpectrum) -> [f32; 3],
    {
        Self::build_with_elevation(
            shell,
            density,
            medium,
            trans_lut,
            multi_field,
            observer_radius_m,
            sun_sin,
            width,
            height,
            dense_steps,
            outer_steps,
            project_rgb,
            |v| {
                let u = 2.0 * v - 1.0;
                u.signum() * u * u * FRAC_PI_2
            },
        )
    }

    /// Builds an upper-hemisphere sky-view table covering azimuth `phi in [0, pi]` and
    /// horizon-warped elevation `elev = v^2 * pi/2` over `[0, +pi/2]`.
    #[allow(clippy::too_many_arguments)]
    pub fn build_upper_hemisphere<D, C>(
        shell: &ShellGeometry,
        density: &D,
        medium: &OpticalMedium,
        trans_lut: &TransmittanceLut,
        multi_field: &MultiOrderField,
        observer_radius_m: f64,
        sun_sin: f64,
        width: usize,
        height: usize,
        dense_steps: usize,
        outer_steps: usize,
        project_rgb: C,
    ) -> Self
    where
        D: DensityModel,
        C: Fn(&BandSpectrum) -> [f32; 3],
    {
        Self::build_with_elevation(
            shell,
            density,
            medium,
            trans_lut,
            multi_field,
            observer_radius_m,
            sun_sin,
            width,
            height,
            dense_steps,
            outer_steps,
            project_rgb,
            |v| v * v * FRAC_PI_2,
        )
    }

    /// Internal bilinear sampler for azimuth `phi` (folded into `[0, pi]`) and warped row `v`.
    fn sample_uv(&self, phi: f32, v: f32) -> [[f32; 3]; 4] {
        if !phi.is_finite() || !v.is_finite() {
            return [[0.0_f32; 3]; 4];
        }
        let tau = std::f32::consts::TAU;
        let pi = std::f32::consts::PI;

        let p = phi.rem_euclid(tau);
        let phi_sym = if p > pi { tau - p } else { p };

        let u = (phi_sym / pi).clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);

        let xf = u * (self.width - 1) as f32;
        let yf = v * (self.height - 1) as f32;
        let x0 = (xf.floor() as usize).min(self.width - 2);
        let y0 = (yf.floor() as usize).min(self.height - 2);
        let tx = (xf - x0 as f32).clamp(0.0, 1.0);
        let ty = (yf - y0 as f32).clamp(0.0, 1.0);

        let bilerp = |plane: &[[f32; 3]]| -> [f32; 3] {
            let p00 = plane[y0 * self.width + x0];
            let p10 = plane[y0 * self.width + (x0 + 1)];
            let p01 = plane[(y0 + 1) * self.width + x0];
            let p11 = plane[(y0 + 1) * self.width + (x0 + 1)];
            let mut out = [0.0_f32; 3];
            for c in 0..3 {
                let top = p00[c] + tx * (p10[c] - p00[c]);
                let bot = p01[c] + tx * (p11[c] - p01[c]);
                out[c] = top + ty * (bot - top);
            }
            out
        };

        [
            bilerp(&self.air),
            bilerp(&self.aerosol),
            bilerp(&self.strat),
            bilerp(&self.multi),
        ]
    }

    /// Bilinearly samples a full-sphere table built with [`Self::build`] at azimuth `phi`
    /// (folded into `[0, pi]`) and elevation `elevation` (clamped to `[-pi/2, +pi/2]`).
    pub fn sample_planes(&self, phi: f32, elevation: f32) -> [[f32; 3]; 4] {
        if !phi.is_finite() || !elevation.is_finite() {
            return [[0.0_f32; 3]; 4];
        }
        let half_pi = std::f32::consts::FRAC_PI_2;
        let elev = elevation.clamp(-half_pi, half_pi);
        let u = elev.signum() * (elev.abs() / half_pi).sqrt();
        let v = (0.5 + 0.5 * u).clamp(0.0, 1.0);
        self.sample_uv(phi, v)
    }

    /// Bilinearly samples an upper-hemisphere table built with [`Self::build_upper_hemisphere`]
    /// at azimuth `phi` (folded into `[0, pi]`) and elevation (clamped to `[0, +pi/2]`).
    pub fn sample_upper_planes(&self, phi: f32, elevation: f32) -> [[f32; 3]; 4] {
        if !phi.is_finite() || !elevation.is_finite() {
            return [[0.0_f32; 3]; 4];
        }
        let half_pi = std::f32::consts::FRAC_PI_2;
        let elev = elevation.clamp(0.0, half_pi);
        let v = (elev / half_pi).sqrt();
        self.sample_uv(phi, v)
    }

    /// Multiplies every texel across all four radiance planes channel-wise by `rgb`.
    pub fn scale(&mut self, rgb: [f32; 3]) {
        for plane in [&mut self.air, &mut self.aerosol, &mut self.strat, &mut self.multi] {
            for px in plane.iter_mut() {
                px[0] *= rgb[0];
                px[1] *= rgb[1];
                px[2] *= rgb[2];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spectral_core::{
        band_ozone_cross_sections, band_rayleigh_extinction_sea_level, band_to_rec709,
        rayleigh_phase, spectrum_to_rec709, DOBSON_UNIT_M2,
    };

    const R_EARTH: f64 = 6_371_000.0;
    const R_DENSE: f64 = R_EARTH + 60_000.0;
    const R_OUTER: f64 = R_EARTH + 100_000.0;

    fn earth_shell() -> ShellGeometry {
        ShellGeometry {
            surface_radius_m: R_EARTH,
            dense_top_radius_m: R_DENSE,
            outer_top_radius_m: R_OUTER,
        }
    }

    #[derive(Clone, Copy)]
    struct ExpAtmosphere {
        surface_r: f64,
        h_ray: f64,
        h_aer: f64,
        h_oz_center: f64,
        h_oz_width: f64,
        oz_peak_m3: f64,
        mixed_layer_height_m: f64,
        mixed_layer_frac: f64,
    }

    impl ExpAtmosphere {
        fn standard() -> Self {
            Self {
                surface_r: R_EARTH,
                h_ray: 8_000.0,
                h_aer: 1_200.0,
                h_oz_center: 25_000.0,
                h_oz_width: 15_000.0,
                // Roughly 300 DU integrated over the triangular profile.
                oz_peak_m3: (300.0 * DOBSON_UNIT_M2) / 15_000.0,
                mixed_layer_height_m: 0.0,
                mixed_layer_frac: 0.0,
            }
        }

        fn with_mixed_layer(height_m: f64, frac: f64) -> Self {
            let mut a = Self::standard();
            a.mixed_layer_height_m = height_m;
            a.mixed_layer_frac = frac;
            a
        }
    }

    impl DensityModel for ExpAtmosphere {
        fn sample_segment(
            &self,
            r: f64,
            _mu: f64,
            _ds: f64,
            include_mixed_layer: bool,
        ) -> SpeciesDensities {
            let h = (r - self.surface_r).max(0.0);
            let air = (-h / self.h_ray).exp();
            let mut aer = (-h / self.h_aer).exp();
            if include_mixed_layer && self.mixed_layer_frac > 0.0 && h <= self.mixed_layer_height_m
            {
                aer += self.mixed_layer_frac;
            }
            let oz = (1.0 - (h - self.h_oz_center).abs() / self.h_oz_width).max(0.0)
                * self.oz_peak_m3;
            let strat = (-(h - 20_000.0).powi(2) / (2.0 * 4_000.0_f64.powi(2))).exp() * 0.05;
            [air, aer, oz, strat]
        }

        fn mixed_layer(&self) -> Option<(f64, f64)> {
            if self.mixed_layer_height_m > 0.0 && self.mixed_layer_frac > 0.0 {
                Some((self.surface_r + self.mixed_layer_height_m, self.mixed_layer_frac))
            } else {
                None
            }
        }
    }

    fn earth_medium(ground_albedo: f64) -> OpticalMedium {
        let rayleigh_ext = band_rayleigh_extinction_sea_level();
        let ozone_ext = band_ozone_cross_sections();
        let aerosol_ext = [2.0e-5; SPECTRAL_BANDS];
        let aerosol_sca = [1.8e-5; SPECTRAL_BANDS];
        let strat_ext = [2.0e-6; SPECTRAL_BANDS];
        let strat_sca = [1.9e-6; SPECTRAL_BANDS];
        OpticalMedium {
            rayleigh_ext,
            aerosol_ext,
            aerosol_sca,
            strat_ext,
            strat_sca,
            ozone_ext,
            ground_albedo: [ground_albedo; SPECTRAL_BANDS],
            multi_scatter_gain: 1.0,
        }
    }

    fn default_lut_cfg() -> TransmittanceLutConfig {
        TransmittanceLutConfig {
            height_samples: 64,
            angle_samples: 128,
            column_segments: 32,
            penumbra: LimbPenumbraConfig {
                angular_radius_rad: 0.266_f64.to_radians(),
                limb_darkening: 0.6,
                strip_count: 16,
                blend_start_radii: 1.2,
                blend_end_radii: 2.5,
            },
        }
    }

    fn default_multi_cfg() -> MultiOrderConfig {
        MultiOrderConfig {
            height_samples: 12,
            coarse_angle_samples: 11,
            dense_angle_samples: 91,
            angle_reach_rad: 9.0_f64.to_radians(),
            dense_ray_steps: 20,
            outer_ray_steps: 6,
            base_directions: 48,
            twilight_directions: 96,
            twilight_blend_start_rad: 0.02,
            twilight_blend_end_rad: 0.12,
            log_floor: 1.0e-18,
        }
    }

    // Group 1: Cancellation-free spherical-shell geometry precision.
    #[test]
    fn spherical_shell_geometry_precision() {
        let shell = earth_shell();
        for &h_m in &[0.0, 10.0, 1_000.0, 12_000.0, 35_000.0, 59_999.0] {
            let r = R_EARTH + h_m;
            let mu_g = shell.grazing_cosine(r);
            assert!(mu_g <= 0.0 && mu_g > -0.2);

            // Consistency between grazing_cosine and ray_hits_surface.
            if h_m > 0.0 {
                assert!(shell.ray_hits_surface(r, mu_g - 1.0e-9));
                assert!(!shell.ray_hits_surface(r, mu_g + 1.0e-9));
            } else {
                assert!(shell.ray_hits_surface(r, -1.0e-9));
                assert!(!shell.ray_hits_surface(r, 0.0));
            }

            // Accuracy across grazing-to-zenith angles.
            for &mu in &[mu_g.max(-1.0), 0.0, 1.0e-5, 0.01, 0.25, 0.7, 1.0] {
                let d_dense = shell.dist_to_dense_top(r, mu);
                let r_dense_hit = shell.radius_after(r, mu, d_dense);
                assert!(
                    (r_dense_hit - R_DENSE).abs() < 1.0e-4,
                    "h={h_m}, mu={mu}: dense err = {}",
                    r_dense_hit - R_DENSE
                );

                let d_outer = shell.dist_to_outer_top(r, mu);
                let r_outer_hit = shell.radius_after(r, mu, d_outer);
                assert!(
                    (r_outer_hit - R_OUTER).abs() < 1.0e-4,
                    "h={h_m}, mu={mu}: outer err = {}",
                    r_outer_hit - R_OUTER
                );
            }

            if h_m > 1.0 {
                for &mu in &[mu_g - 1.0e-7, mu_g - 1.0e-3, -0.25, -0.8, -1.0] {
                    if mu < -1.0 {
                        continue;
                    }
                    let d_surf = shell.dist_to_surface(r, mu);
                    let r_surf_hit = shell.radius_after(r, mu, d_surf);
                    assert!(
                        (r_surf_hit - R_EARTH).abs() < 1.0e-4,
                        "h={h_m}, mu={mu}: surf err = {}",
                        r_surf_hit - R_EARTH
                    );
                }
            }
        }

        // Exact chord fractions for centred segment and half-line ray.
        let r_bound = R_EARTH + 2_000.0;
        assert!((shell.segment_chord_inside(R_EARTH + 1_000.0, 1.0, 400.0, r_bound) - 1.0).abs() < 1.0e-12);
        assert!((shell.segment_chord_inside(R_EARTH + 3_000.0, 1.0, 400.0, r_bound)).abs() < 1.0e-12);
        assert_eq!(shell.segment_chord_inside(R_EARTH + 1_000.0, 1.0, 0.0, r_bound), 1.0);
        assert_eq!(shell.segment_chord_inside(R_EARTH + 3_000.0, 1.0, 0.0, r_bound), 0.0);
        assert_eq!(shell.segment_chord_inside(R_EARTH + 1_000.0, 1.0, -5.0, r_bound), 0.0);
        assert_eq!(shell.segment_chord_inside(R_EARTH + 1_000.0, 1.0, f64::NAN, r_bound), 0.0);
        assert!(
            (shell.segment_chord_inside(r_bound, 1.0, 1_000.0, r_bound) - 0.5).abs() < 1.0e-6,
            "boundary straddle fraction should be ~0.5"
        );
        assert!((shell.ray_chord_inside(R_EARTH, 1.0, r_bound) - 2_000.0).abs() < 1.0e-6);
        assert!((shell.ray_chord_inside(R_EARTH + 3_000.0, 1.0, r_bound)).abs() < 1.0e-12);
        assert!((shell.ray_chord_inside(R_EARTH + 3_000.0, -1.0, r_bound) - 2.0 * r_bound).abs() < 1.0e-3);
    }

    // Group 2: Gauss-Legendre 2-point optical column convergence and grazing finiteness.
    #[test]
    fn optical_column_gauss2_convergence_and_grazing() {
        let shell = earth_shell();
        let atm = ExpAtmosphere::standard();

        // Pure vertical exponential integral: H * (1 - exp(-(R_dense - R_earth) / H)).
        let exact_vert_air = atm.h_ray * (1.0 - (-(R_DENSE - R_EARTH) / atm.h_ray).exp());
        let col_4 = integrate_optical_column(&shell, &atm, R_EARTH, 1.0, 4, false, true).unwrap();
        let col_8 = integrate_optical_column(&shell, &atm, R_EARTH, 1.0, 8, false, true).unwrap();
        let col_16 = integrate_optical_column(&shell, &atm, R_EARTH, 1.0, 16, false, true).unwrap();

        let err_4 = (col_4[0] - exact_vert_air).abs() / exact_vert_air;
        let err_8 = (col_8[0] - exact_vert_air).abs() / exact_vert_air;
        let err_16 = (col_16[0] - exact_vert_air).abs() / exact_vert_air;
        assert!(err_16 < 1.0e-5, "err_16={err_16}");
        // Composite 2-point Gauss-Legendre converges as O(N^-4) -> ratio ~16 per doubling.
        let ratio = err_4 / err_8;
        assert!(ratio > 10.0, "expected O(N^-4) convergence ratio, got {ratio}");

        // Grazing horizontal column is finite, positive, and far larger than vertical.
        let col_graze =
            integrate_optical_column(&shell, &atm, R_EARTH, 0.0, 32, false, false).unwrap();
        assert!(col_graze[0].is_finite() && col_graze[0] > 30.0 * col_16[0]);

        // Below horizon blocked when check_surface = true.
        assert!(integrate_optical_column(&shell, &atm, R_EARTH + 1_000.0, -0.5, 16, false, true).is_none());
    }

    // Group 3: Transmittance LUT accuracy, shadow, penumbra, re-entry, and mixed layer.
    #[test]
    fn transmittance_lut_accuracy_penumbra_and_reentry() {
        let shell = earth_shell();
        let atm = ExpAtmosphere::standard();
        let med = earth_medium(0.2);
        let cfg = default_lut_cfg();
        let lut = TransmittanceLut::build(&shell, &atm, &med, &cfg);

        // Compare LUT vs exact column across non-grazing angles and heights.
        for &h_m in &[0.0, 2_000.0, 15_000.0, 40_000.0] {
            let r = R_EARTH + h_m;
            for &mu in &[0.08, 0.2, 0.5, 0.85, 1.0] {
                let exact = exact_column_transmittance(&shell, &atm, &med, r, mu, 64);
                let approx = lut.eval(r, mu);
                for k in 0..SPECTRAL_BANDS {
                    let rel = (approx[k] - exact[k]).abs() / exact[k].max(1.0e-6);
                    assert!(
                        rel < 0.02,
                        "h={h_m}, mu={mu}, k={k}: approx={}, exact={}, rel={rel}",
                        approx[k],
                        exact[k]
                    );
                }
            }
        }

        // Shadow, smooth monotone penumbra, and continuity at mu_clear.
        let r_obs = R_EARTH + 10_000.0;
        let key = lut.altitude_key(r_obs);
        assert_eq!(lut.eval_at(&key, key.mu_hidden), [0.0; SPECTRAL_BANDS]);
        assert_eq!(lut.eval_at(&key, key.mu_hidden - 0.05), [0.0; SPECTRAL_BANDS]);

        let mut prev = 0.0_f64;
        for i in 0..=20 {
            let t = i as f64 / 20.0;
            let mu = key.mu_hidden + t * (key.mu_clear - key.mu_hidden);
            let val = lut.eval_at(&key, mu)[7];
            assert!(val.is_finite() && val >= prev - 1.0e-12, "non-monotone penumbra at t={t}");
            prev = val;
        }
        assert!(prev > 0.0);

        let left = lut.eval_at(&key, key.mu_clear - 1.0e-7)[7];
        let right = lut.eval_at(&key, key.mu_clear + 1.0e-7)[7];
        assert!((left - right).abs() < 0.02 * right.max(1.0e-6), "seam jump at mu_clear: {left} vs {right}");

        // sep_radii = 1.5 preserves clearance above the limb and must exceed sep_radii = 1.0.
        let alpha = cfg.penumbra.angular_radius_rad;
        let theta_limb = key.mu_graze.clamp(-1.0, 1.0).acos();
        let mu_sep_10 = (theta_limb - 1.0 * alpha).cos();
        let mu_sep_15 = (theta_limb - 1.5 * alpha).cos();
        let t_sep_10 = lut.eval_at(&key, mu_sep_10)[7];
        let t_sep_15 = lut.eval_at(&key, mu_sep_15)[7];
        assert!(
            t_sep_15 > t_sep_10,
            "expected sep_radii=1.5 brighter than 1.0: {t_sep_15} vs {t_sep_10}"
        );

        // Continuity across mu_blend_end.
        let blend_left = lut.eval_at(&key, key.mu_blend_end - 1.0e-7)[7];
        let blend_right = lut.eval_at(&key, key.mu_blend_end + 1.0e-7)[7];
        assert!(
            (blend_left - blend_right).abs() < 1.0e-4 * blend_right.max(1.0e-6),
            "seam jump at mu_blend_end: {blend_left} vs {blend_right}"
        );

        // Mesosphere re-entry above dense_top_radius_m.
        let r_space = R_DENSE + 20_000.0;
        assert_eq!(lut.eval(r_space, 0.2), [1.0; SPECTRAL_BANDS]);
        let mu_miss = shell.grazing_cosine(r_space) * 0.25;
        let b_miss = r_space * mu_miss;
        assert!((R_DENSE - r_space) * (R_DENSE + r_space) + b_miss * b_miss < 0.0);
        assert_eq!(lut.eval(r_space, mu_miss), [1.0; SPECTRAL_BANDS]);
        // Steep downward ray hits the planet -> zero transmittance.
        assert_eq!(lut.eval(r_space, -0.5), [0.0; SPECTRAL_BANDS]);
        // Limb-grazing ray enters dense shell and escapes the far side -> in (0, 1).
        let s_dense = R_DENSE / r_space;
        let mu_dense_limb = -((1.0 - s_dense) * (1.0 + s_dense)).sqrt();
        let mu_earth_limb = shell.grazing_cosine(r_space);
        let mu_skim = 0.5 * (mu_dense_limb + mu_earth_limb);
        let t_reentry = lut.eval(r_space, mu_skim);
        let t_reentry_keyed = lut.eval_at(&lut.altitude_key(r_space), mu_skim);
        assert_eq!(t_reentry, t_reentry_keyed);
        assert!(
            t_reentry[0] < 1.0 && t_reentry[0] > 0.0,
            "expected partial re-entry transmittance at mu={mu_skim}, got {:?}",
            t_reentry
        );

        // Sharp mixed-layer analytical chord attenuation matches exact column.
        let atm_ml = ExpAtmosphere::with_mixed_layer(1_500.0, 2.0);
        let lut_ml = TransmittanceLut::build(&shell, &atm_ml, &med, &cfg);
        let exact_ml = exact_column_transmittance(&shell, &atm_ml, &med, R_EARTH, 0.5, 64);
        let approx_ml = lut_ml.eval(R_EARTH, 0.5);
        for k in 0..SPECTRAL_BANDS {
            let rel = (approx_ml[k] - exact_ml[k]).abs() / exact_ml[k].max(1.0e-6);
            assert!(rel < 0.02, "mixed layer k={k}: approx={}, exact={}", approx_ml[k], exact_ml[k]);
        }
    }

    // Group 4: Exact step-transmittance energy conservation in uniform pure-scattering slab.
    #[test]
    fn step_transmittance_energy_conservation() {
        for &tau_tot in &[0.1_f64, 1.0, 10.0, 50.0] {
            let expected = -(-tau_tot).exp_m1();
            for &steps in &[1_usize, 2, 4] {
                let dtau = tau_tot / steps as f64;
                let mut depth = 0.0_f64;
                let mut scattered = 0.0_f64;
                for _ in 0..steps {
                    let t_prev = (-depth).exp();
                    let w = step_transmittance_weight(dtau);
                    scattered += t_prev * w * dtau;
                    depth += dtau;
                }
                assert!(
                    (scattered - expected).abs() < 1.0e-12,
                    "tau_tot={tau_tot}, steps={steps}: scattered={scattered}, expected={expected}"
                );
            }
        }
    }

    // Group 5: MultiOrderField positivity, twilight monotonicity, log-cubic accuracy, albedo & gain.
    #[test]
    fn multi_order_field_and_monotone_cubic() {
        // Monotone cubic exactness on exponential curve and zero overshoot on step.
        let n_src = 9;
        let mut src = Vec::with_capacity(n_src);
        for i in 0..n_src {
            let x = i as f64 / (n_src - 1) as f64;
            src.push((2.5 * (-3.0 * x).exp()).ln());
        }
        let mut dst = vec![0.0_f64; 65];
        resample_monotone_cubic(&src, &mut dst);
        for (j, &y_log) in dst.iter().enumerate() {
            let x = j as f64 / (dst.len() - 1) as f64;
            let exact = 2.5 * (-3.0 * x).exp();
            let got = y_log.exp();
            let rel = (got - exact).abs() / exact;
            assert!(rel < 1.0e-4, "monotone cubic rel err = {rel}");
        }

        // Step data must exhibit zero overshoot.
        let step_src = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let mut step_dst = vec![0.0_f64; 61];
        resample_monotone_cubic(&step_src, &mut step_dst);
        for &v in &step_dst {
            assert!((0.0..=1.0).contains(&v), "overshoot in monotone cubic: {v}");
        }

        let shell = earth_shell();
        let atm = ExpAtmosphere::standard();
        let lut_cfg = default_lut_cfg();
        let multi_cfg = default_multi_cfg();

        let med_dark = earth_medium(0.05);
        let lut_dark = TransmittanceLut::build(&shell, &atm, &med_dark, &lut_cfg);

        // Per-sun focused builds stay positive & finite over [-30, -18, -6, 0, 30, 90] deg.
        for &elev_deg in &[90.0_f64, 30.0, 0.0, -6.0, -18.0, -30.0] {
            let mu = elev_deg.to_radians().sin();
            let mo = MultiOrderField::build(&shell, &atm, &med_dark, &lut_dark, mu, &multi_cfg);
            let hk = mo.height_key(R_EARTH);
            let psi = mo.eval(hk, mu);
            for k in 0..SPECTRAL_BANDS {
                assert!(
                    psi[k].is_finite() && psi[k] > 0.0,
                    "invalid psi at {elev_deg} deg, band {k}: {}",
                    psi[k]
                );
            }
            // Out-of-window queries clamp safely without NaN/Inf.
            let psi_lo = mo.eval(hk, -1.0);
            let psi_hi = mo.eval(hk, 1.0);
            for k in 0..SPECTRAL_BANDS {
                assert!(psi_lo[k].is_finite() && psi_lo[k] > 0.0);
                assert!(psi_hi[k].is_finite() && psi_hi[k] > 0.0);
            }
        }

        // Focused twilight window centered at -9 deg with 10 deg reach spans [-19, +1] deg.
        let mut tw_cfg = multi_cfg;
        tw_cfg.angle_reach_rad = 10.0_f64.to_radians();
        let mo_tw = MultiOrderField::build(
            &shell,
            &atm,
            &med_dark,
            &lut_dark,
            (-9.0_f64).to_radians().sin(),
            &tw_cfg,
        );
        let hk = mo_tw.height_key(R_EARTH);
        let mut prev_twilight = f64::INFINITY;
        for &elev_deg in &[0.0_f64, -6.0, -12.0, -18.0] {
            let mu = elev_deg.to_radians().sin();
            let lum: f64 = mo_tw.eval(hk, mu).iter().sum();
            assert!(
                lum < prev_twilight,
                "twilight not decreasing at {elev_deg} deg: {lum} vs {prev_twilight}"
            );
            prev_twilight = lum;
        }

        // Ground-albedo coupling monotonicity (focused around ~44 deg elevation).
        let sun_mid = 0.7_f64;
        let mo_dark =
            MultiOrderField::build(&shell, &atm, &med_dark, &lut_dark, sun_mid, &multi_cfg);
        let med_bright = earth_medium(0.8);
        let lut_bright = TransmittanceLut::build(&shell, &atm, &med_bright, &lut_cfg);
        let mo_bright =
            MultiOrderField::build(&shell, &atm, &med_bright, &lut_bright, sun_mid, &multi_cfg);
        let p_dark: f64 = mo_dark.eval(hk, sun_mid).iter().sum();
        let p_bright: f64 = mo_bright.eval(hk, sun_mid).iter().sum();
        assert!(p_bright > p_dark, "expected higher albedo to boost multi-scatter");

        // Multi-scatter gain linearity.
        let mut med_2x = earth_medium(0.05);
        med_2x.multi_scatter_gain = 2.0;
        let mo_2x =
            MultiOrderField::build(&shell, &atm, &med_2x, &lut_dark, sun_mid, &multi_cfg);
        let p1 = mo_dark.eval(hk, sun_mid);
        let p2 = mo_2x.eval(hk, sun_mid);
        for k in 0..SPECTRAL_BANDS {
            let rel = (p2[k] / p1[k] - 2.0).abs();
            assert!(rel < 1.0e-5, "gain linearity band {k}: ratio = {}", p2[k] / p1[k]);
        }
    }

    // Group 5b: Vacuum over bright Lambertian ground has zero self-amplification (f_ms == 0).
    #[test]
    fn multi_order_vacuum_ground_no_self_amplification() {
        let shell = earth_shell();
        let atm = ExpAtmosphere::standard();
        let albedo = 0.99_f64;
        let med_vac = OpticalMedium {
            rayleigh_ext: [0.0; SPECTRAL_BANDS],
            aerosol_ext: [0.0; SPECTRAL_BANDS],
            aerosol_sca: [0.0; SPECTRAL_BANDS],
            strat_ext: [0.0; SPECTRAL_BANDS],
            strat_sca: [0.0; SPECTRAL_BANDS],
            ozone_ext: [0.0; SPECTRAL_BANDS],
            ground_albedo: [albedo; SPECTRAL_BANDS],
            multi_scatter_gain: 1.0,
        };
        let lut_vac = TransmittanceLut::build(&shell, &atm, &med_vac, &default_lut_cfg());
        let sun_mu = 0.8_f64;
        let mut cfg = default_multi_cfg();
        cfg.base_directions = 256;
        cfg.twilight_directions = 256;
        let mo_vac = MultiOrderField::build(&shell, &atm, &med_vac, &lut_vac, sun_mu, &cfg);

        // At surface in a vacuum, half the sphere sees the directly lit ground with L = (rho/pi) * mu_sun
        // and zero atmosphere exists to bounce light back down (so f_ms must be exactly 0.0).
        let hk = mo_vac.height_key(R_EARTH);
        let psi = mo_vac.eval(hk, sun_mu);
        let expected = 0.5 * (albedo / PI) * sun_mu;
        for k in 0..SPECTRAL_BANDS {
            let rel = (psi[k] - expected).abs() / expected;
            assert!(
                rel < 1.0e-3,
                "vacuum ground band {k}: got={}, expected={expected}, rel={rel}",
                psi[k]
            );
        }
    }

    // Group 6: End-to-end PhaseFreeSkyTable, bounds clustering, and on_step prefix consistency.
    #[test]
    fn phase_free_sky_table_and_physical_sanity() {
        // build_quadratic_bounds endpoints & crowding direction.
        let mut b_start = Vec::new();
        build_quadratic_bounds(10.0, 110.0, 4, true, &mut b_start);
        assert_eq!(b_start.len(), 5);
        assert_eq!(b_start[0], 10.0);
        assert_eq!(b_start[4], 110.0);
        assert!((b_start[1] - b_start[0]) < (b_start[4] - b_start[3]));

        let mut b_end = Vec::new();
        build_quadratic_bounds(10.0, 110.0, 4, false, &mut b_end);
        assert_eq!(b_end.len(), 5);
        assert_eq!(b_end[0], 10.0);
        assert_eq!(b_end[4], 110.0);
        assert!((b_end[1] - b_end[0]) > (b_end[4] - b_end[3]));

        // build_dipping_bounds monotonicity, endpoints, and crowding around periapsis t_min.
        let shell = earth_shell();
        let r_elev = R_EARTH + 20_000.0;
        let mu_dip = 0.5 * shell.grazing_cosine(r_elev);
        let t_min = -r_elev * mu_dip;
        let dist_outer = shell.dist_to_outer_top(r_elev, mu_dip);
        let mut dip = Vec::new();
        build_dipping_bounds(&shell, r_elev, mu_dip, 0.0, 6, 8, 4, &mut dip);
        assert_eq!(dip.len(), 1 + 6 + 8 + 4);
        assert!((dip[0] - 0.0).abs() < 1.0e-12);
        assert!((dip[6] - t_min).abs() < 1.0e-6);
        assert!((*dip.last().unwrap() - dist_outer).abs() < 1.0e-6);
        for pair in dip.windows(2) {
            assert!(pair[1] > pair[0], "dipping bounds not strictly monotonic: {:?}", pair);
        }
        // Falling leg crowds toward t_min; rising leg crowds away from t_min.
        assert!((dip[6] - dip[5]) < (dip[1] - dip[0]));
        assert!((dip[7] - dip[6]) < (dip[14] - dip[13]));

        // Starting past periapsis (from > t_min) must stay strictly increasing starting at `from`.
        let from_past = t_min + 50_000.0;
        let mut dip_past = Vec::new();
        build_dipping_bounds(&shell, r_elev, mu_dip, from_past, 6, 8, 4, &mut dip_past);
        assert!((dip_past[0] - from_past).abs() < 1.0e-9);
        assert!((*dip_past.last().unwrap() - dist_outer).abs() < 1.0e-6);
        for pair in dip_past.windows(2) {
            assert!(
                pair[1] > pair[0],
                "post-periapsis dipping bounds not strictly increasing: {:?}",
                pair
            );
        }

        let atm = ExpAtmosphere::standard();
        let med = earth_medium(0.2);
        let lut = TransmittanceLut::build(&shell, &atm, &med, &default_lut_cfg());
        let multi_cfg = default_multi_cfg();
        let m_rgb = band_to_rec709();
        let project = |spec: &BandSpectrum| -> [f32; 3] {
            let rgb = spectrum_to_rec709(&m_rgb, spec);
            [rgb[0] as f32, rgb[1] as f32, rgb[2] as f32]
        };

        // Check on_step final prefix matches returned sum.
        let sun_check = 0.8_f64;
        let mo_check =
            MultiOrderField::build(&shell, &atm, &med, &lut, sun_check, &multi_cfg);
        let mut bounds = Vec::new();
        build_escape_bounds(&shell, R_EARTH, 0.6, 0.0, 16, 4, &mut bounds);
        let (samples, _) =
            march_ray_bounds(&shell, &atm, &med, &lut, &mo_check, R_EARTH, 0.6, &bounds, None);
        let mut last_step = PhaseSplitRadiance::default();
        let mut calls = 0usize;
        let final_rad = integrate_in_scatter(
            &samples,
            &lut,
            &mo_check,
            R_EARTH,
            sun_check,
            0.5,
            Some(&mut |p| {
                last_step = *p;
                calls += 1;
            }),
        );
        assert_eq!(calls, samples.len());
        for k in 0..SPECTRAL_BANDS {
            assert!((last_step.air[k] - final_rad.air[k]).abs() < 1.0e-15);
            assert!((last_step.multi[k] - final_rad.multi[k]).abs() < 1.0e-15);
        }

        // Noon sky: zenith bluer than horizon; azimuth symmetry; scale() linearity.
        let sun_noon = 1.0_f64;
        let mo_noon = MultiOrderField::build(&shell, &atm, &med, &lut, sun_noon, &multi_cfg);
        let mut noon_tbl = PhaseFreeSkyTable::build(
            &shell, &atm, &med, &lut, &mo_noon, R_EARTH, sun_noon, 8, 17, 16, 4, project,
        );
        let z_px = noon_tbl.sample_planes(0.4, 1.4)[0];
        let h_px = noon_tbl.sample_planes(0.4, 0.05)[0];
        assert!(
            z_px[2] / z_px[0].max(1.0e-8) > h_px[2] / h_px[0].max(1.0e-8),
            "expected noon zenith bluer than horizon: z={z_px:?}, h={h_px:?}"
        );
        let sym_a = noon_tbl.sample_planes(0.7, 0.5);
        let sym_b = noon_tbl.sample_planes(-0.7, 0.5);
        for p in 0..4 {
            for c in 0..3 {
                assert!((sym_a[p][c] - sym_b[p][c]).abs() < 1.0e-6);
            }
        }
        // Upper-hemisphere builder/sampler matches full-sphere table at horizon and zenith.
        let noon_upper = PhaseFreeSkyTable::build_upper_hemisphere(
            &shell, &atm, &med, &lut, &mo_noon, R_EARTH, sun_noon, 8, 9, 16, 4, project,
        );
        for &elev in &[0.0_f32, 0.25, std::f32::consts::FRAC_PI_2] {
            let full_s = noon_tbl.sample_planes(0.5, elev);
            let upper_s = noon_upper.sample_upper_planes(0.5, elev);
            for p in 0..4 {
                for c in 0..3 {
                    assert!(
                        (full_s[p][c] - upper_s[p][c]).abs() < 1.0e-5,
                        "upper hemisphere mismatch at elev={elev}, plane={p}, ch={c}: {} vs {}",
                        full_s[p][c],
                        upper_s[p][c]
                    );
                }
            }
        }

        noon_tbl.scale([2.0, 3.0, 0.5]);
        let scaled = noon_tbl.sample_planes(0.7, 0.5);
        for p in 0..4 {
            assert!((scaled[p][0] - sym_a[p][0] * 2.0).abs() < 1.0e-5);
            assert!((scaled[p][1] - sym_a[p][1] * 3.0).abs() < 1.0e-5);
            assert!((scaled[p][2] - sym_a[p][2] * 0.5).abs() < 1.0e-5);
        }
        assert_eq!(noon_tbl.sample_planes(f32::NAN, 0.5), [[0.0; 3]; 4]);
        assert_eq!(noon_tbl.sample_planes(0.5, f32::NAN), [[0.0; 3]; 4]);
        assert_eq!(noon_upper.sample_upper_planes(f32::INFINITY, 0.5), [[0.0; 3]; 4]);

        // Sunset sky: with Rayleigh + forward Mie aerosol phase, the solar horizon is brighter
        // and redder than the anti-solar horizon, and far redder than zenith.
        let sun_sunset = 2.0_f64.to_radians().sin();
        let mo_sunset =
            MultiOrderField::build(&shell, &atm, &med, &lut, sun_sunset, &multi_cfg);
        let sunset_tbl = PhaseFreeSkyTable::build(
            &shell, &atm, &med, &lut, &mo_sunset, R_EARTH, sun_sunset, 12, 17, 20, 4, project,
        );
        let fwd_planes = sunset_tbl.sample_planes(0.0, 0.05);
        let anti_planes = sunset_tbl.sample_planes(std::f32::consts::PI, 0.05);
        let zen_planes = sunset_tbl.sample_planes(0.0, 1.4);
        let p_ray_fwd = rayleigh_phase(0.999) as f32;
        let p_ray_anti = rayleigh_phase(-0.999) as f32;
        let p_aer_fwd = crate::spectral_core::cornette_shanks_phase(0.999, 0.76) as f32;
        let p_aer_anti = crate::spectral_core::cornette_shanks_phase(-0.999, 0.76) as f32;
        let fwd_tot = [
            fwd_planes[0][0] * p_ray_fwd + fwd_planes[1][0] * p_aer_fwd,
            fwd_planes[0][1] * p_ray_fwd + fwd_planes[1][1] * p_aer_fwd,
            fwd_planes[0][2] * p_ray_fwd + fwd_planes[1][2] * p_aer_fwd,
        ];
        let anti_tot = [
            anti_planes[0][0] * p_ray_anti + anti_planes[1][0] * p_aer_anti,
            anti_planes[0][1] * p_ray_anti + anti_planes[1][1] * p_aer_anti,
            anti_planes[0][2] * p_ray_anti + anti_planes[1][2] * p_aer_anti,
        ];
        let r_over_b_fwd = fwd_tot[0] / fwd_tot[2].max(1.0e-8);
        let r_over_b_anti = anti_tot[0] / anti_tot[2].max(1.0e-8);
        let r_over_b_zen = zen_planes[0][0] / zen_planes[0][2].max(1.0e-8);
        assert!(
            r_over_b_fwd > r_over_b_anti && fwd_tot[0] > anti_tot[0],
            "expected sunset horizon brighter/redder toward sun: fwd={fwd_tot:?} (R/B={r_over_b_fwd}), anti={anti_tot:?} (R/B={r_over_b_anti})"
        );
        assert!(
            fwd_planes[0][0] / fwd_planes[0][2].max(1.0e-8) > 3.0 * r_over_b_zen,
            "expected sunset horizon far redder than zenith"
        );
        assert!(
            fwd_planes[0][0] > anti_planes[0][0],
            "expected anti-solar Rayleigh horizon dimmer toward Earth shadow"
        );

        // Astronomical twilight (-18 deg) markedly darker than civil twilight (-6 deg).
        let sun_civil = (-6.0_f64).to_radians().sin();
        let sun_astro = (-18.0_f64).to_radians().sin();
        let mo_civil =
            MultiOrderField::build(&shell, &atm, &med, &lut, sun_civil, &multi_cfg);
        let mo_astro =
            MultiOrderField::build(&shell, &atm, &med, &lut, sun_astro, &multi_cfg);
        let civil_tbl = PhaseFreeSkyTable::build(
            &shell, &atm, &med, &lut, &mo_civil, R_EARTH, sun_civil, 6, 9, 16, 4, project,
        );
        let astro_tbl = PhaseFreeSkyTable::build(
            &shell, &atm, &med, &lut, &mo_astro, R_EARTH, sun_astro, 6, 9, 16, 4, project,
        );
        let civil_z: f32 = civil_tbl.sample_planes(0.0, 1.2).iter().map(|p| p[0] + p[1] + p[2]).sum();
        let astro_z: f32 = astro_tbl.sample_planes(0.0, 1.2).iter().map(|p| p[0] + p[1] + p[2]).sum();
        assert!(
            astro_z < 0.05 * civil_z,
            "expected astronomical twilight much darker than civil: astro={astro_z}, civil={civil_z}"
        );
    }
}
