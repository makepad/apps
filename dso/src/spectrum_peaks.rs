use super::SpectralPeak;

impl SpectralPeak {
    /// Label a measured family in amplitude order. Require a second or third
    /// harmonic within half an unpadded bin. A stronger overtone can rank first.
    pub(crate) fn harmonic_orders(peaks: &[Self], resolution_hz: f64) -> impl Iterator<Item = Option<u8>> + '_ {
        let tolerance = 0.5 * resolution_hz;
        let fundamental = peaks.iter().map(|p| p.hz)
            .filter(|&f| f >= 2.0 * resolution_hz && peaks.iter().any(|p| {
                (p.hz - 2.0 * f).abs() <= tolerance || (p.hz - 3.0 * f).abs() <= tolerance
            }))
            .reduce(f64::min);
        peaks.iter().map(move |p| {
            let f = fundamental?;
            (1..=3).find(|&n| (p.hz - f64::from(n) * f).abs() <= tolerance)
        })
    }
}

// Inspect maxima of the measured, one-sided RMS spectrum. An isolated Hann
// lobe spans two natural (unpadded) bins to its first zero. Its sidelobes
// then fall within 1/(π x (x²−1)) of the main amplitude, x in natural bins.
/// Puts the strongest peaks into the empty `peaks`.
pub(super) fn strongest(bins: &[f32], spacing: f64, natural: f64, peaks: &mut Vec<SpectralPeak>) {
    peaks.reserve_exact(3);
    if bins.len() < 3 { return; }
    let last = bins.len() - 1;
    let max = bins.iter().copied().filter(|v| v.is_finite()).fold(f32::NEG_INFINITY, f32::max);
    if !max.is_finite() { return; }
    let floor = max - 90.0;
    let nyquist = last as f64 * spacing;
    for _ in 0..3 {
        let mut best: Option<SpectralPeak> = None;
        for (i, &db) in bins.iter().enumerate() {
            if !db.is_finite() || db < floor || best.is_some_and(|p| f64::from(db) <= p.dbv - 1.5) { continue; }
            let mut peak = SpectralPeak { hz: i as f64 * spacing, dbv: f64::from(db) };
            if i != 0 && i != last {
                let (a,b) = (f64::from(bins[i-1]),f64::from(bins[i+1]));
                if a >= peak.dbv || b > peak.dbv { continue; }
                let curvature = a - 2.0 * peak.dbv + b;
                if curvature.is_finite() && curvature < 0.0 {
                    let offset = (0.5 * (a-b)/curvature).clamp(-0.5,0.5);
                    peak.hz += offset * spacing;
                    // A Hann-windowed sine centered between two unpadded bins
                    // loses at most 1.42 dB at the closest measured bin.
                    peak.dbv += (-0.25 * (a-b) * offset).clamp(0.0, 1.5);
                }
            }
            let independent = peaks.iter().all(|p| {
                let distance = (p.hz - peak.hz).abs()/natural;
                if distance < 2.0 { return false; }
                // DC and Nyquist are calibrated separately and removed before
                // windowing. Interior real sinusoids have both frequency images.
                if p.hz == 0.0 || p.hz == nyquist || i == 0 || i == last { return true; }
                let envelope = |x: f64| {
                    let x = (x-0.15).max(1.8);
                    1.0 / (std::f64::consts::PI*x*(x*x-1.0))
                };
                let reflected = (p.hz+peak.hz).min(2.0*nyquist-p.hz-peak.hz)/natural;
                peak.dbv > p.dbv + 3.0 + 20.0*(envelope(distance)+envelope(reflected)).log10()
            });
            if independent && best.is_none_or(|p| p.dbv < peak.dbv) { best=Some(peak); }
        }
        let Some(best)=best else { break; };
        peaks.push(best);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harmonic_markers_follow_measured_frequency_instead_of_rank() {
        let orders = |frequencies: [f64; 3]| {
            let peaks = frequencies.map(|hz| SpectralPeak { hz, dbv: -3.0 });
            SpectralPeak::harmonic_orders(&peaks, 10.0).collect::<Vec<_>>()
        };
        assert_eq!(orders([2004.0, 1000.0, 2997.0]), [Some(2), Some(1), Some(3)]);
        assert_eq!(orders([0.0, 3000.0, 1000.0]), [None, Some(3), Some(1)]);
        assert_eq!(orders([0.0, 1000.0, 2006.0]), [None; 3]);
        assert_eq!(orders([8.0, 16.0, 24.0]), [None; 3]);
    }
}
