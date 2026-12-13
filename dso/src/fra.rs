//! A frequency-response point from the excitation and response measured in one acquisition.
use crate::{bus_record::timed, capture::Frame};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub inputs: [u8; 2],
    pub record: u64,
    pub frequency: f64,
    pub gain_db: f64,
    pub phase_deg: f64,
    pub peak: [f64; 2],
    pub fraction: [f64; 2],
    pub source: [&'static str; 2],
    pub count: usize,
    pub dt: f64,
    pub origin: f64,
}

fn fit(x: &[f32], y: &[f32], dt: f64, hz: f64) -> Result<([f64; 2], [f64; 2], f64), &'static str> {
    if x.len() != y.len()
        || x.len() < 3
        || !dt.is_finite()
        || !hz.is_finite()
        || hz <= 0.
        || dt <= 0.
        || hz * dt >= 0.5
    {
        return Err("The tone must lie below the Nyquist frequency");
    }
    let n = x.len() as f64;
    let means = [
        x.iter().map(|&v| f64::from(v)).sum::<f64>() / n,
        y.iter().map(|&v| f64::from(v)).sum::<f64>() / n,
    ];
    let (mut s, mut c, mut ss, mut cc, mut sc) = (0., 0., 0., 0., 0.);
    let (mut sine, mut cosine, mut power) = ([0.; 2], [0.; 2], [0.; 2]);
    for (i, (&a, &b)) in x.iter().zip(y).enumerate() {
        let (si, co) = (TAU * hz * dt * i as f64).sin_cos();
        s += si;
        c += co;
        ss += si * si;
        cc += co * co;
        sc += si * co;
        for (k, v) in [a, b].into_iter().enumerate() {
            let v = f64::from(v) - means[k];
            sine[k] += v * si;
            cosine[k] += v * co;
            power[k] += v * v;
        }
    }
    // Fit an independent DC offset on each channel, including fractional periods.
    ss -= s * s / n;
    cc -= c * c / n;
    sc -= s * c / n;
    let det = ss * cc - sc * sc;
    if !det.is_finite() || det <= f64::EPSILON * n * n {
        return Err("The time window cannot resolve the tone");
    }
    let (mut peak, mut phase, mut fraction) = ([0.; 2], [0.; 2], [0.; 2]);
    for k in 0..2 {
        let a = (sine[k] * cc - cosine[k] * sc) / det;
        let b = (cosine[k] * ss - sine[k] * sc) / det;
        peak[k] = a.hypot(b);
        phase[k] = b.atan2(a);
        fraction[k] = (a * sine[k] + b * cosine[k]) / power[k];
        if !peak[k].is_finite() || peak[k] <= 0. || !fraction[k].is_finite() || fraction[k] < 0.90 {
            return Err(if k == 0 {
                "Excitation needs a stable sine tone"
            } else {
                "Response needs a measurable sine tone"
            });
        }
        fraction[k] = fraction[k].min(1.);
    }
    let angle = ((phase[1] - phase[0]).to_degrees() + 180.).rem_euclid(360.) - 180.;
    Ok((peak, fraction, angle))
}

pub fn measure(input: &Frame, output: &Frame) -> Result<Point, &'static str> {
    if input.channel == output.channel {
        return Err("Choose two different analog inputs");
    }
    if input.hardware_frames != output.hardware_frames || input.sequence != output.sequence {
        return Err("Inputs belong to different acquisitions");
    }
    let (x, dt, t0) = timed(input).ok_or("Excitation needs unclipped timed samples")?;
    let (y, dy, ty) = timed(output).ok_or("Response needs unclipped timed samples")?;
    if x.len() != y.len() || (dt - dy).abs() * x.len() as f64 + (t0 - ty).abs() > dt * 1e-3 {
        return Err("Inputs need aligned sample clocks and origins");
    }
    let t = input.timing()?;
    let (peak, fraction, phase_deg) = fit(x, y, dt, t.frequency_hz)?;
    let origin = |f: &Frame| {
        if f.timed_samples == Some(true) {
            "timed_display"
        } else {
            "timed_raw"
        }
    };
    Ok(Point {
        inputs: [input.channel.number(), output.channel.number()],
        record: input.hardware_frames,
        frequency: t.frequency_hz,
        gain_db: 20. * (peak[1] / peak[0]).log10(),
        phase_deg,
        peak,
        fraction,
        source: [origin(input), origin(output)],
        count: x.len(),
        dt,
        origin: t0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_stale_clipped_shifted_and_uncertified_channels() {
        use crate::{capture::Channel, plot::test_waveform};
        let mut a = test_waveform(453);
        a.channel = Channel::Ch1;
        a.timed_samples = Some(true);
        a.x_increment = 1e-6;
        a.samples = (0..1024)
            .map(|i| (TAU * i as f64 / 32.).sin() as f32)
            .collect();
        let mut b = test_waveform(453);
        b.channel = Channel::Ch2;
        b.timed_samples = Some(true);
        b.x_increment = a.x_increment;
        b.x_origin = a.x_origin;
        b.samples = a.samples.clone();
        assert!(measure(&a, &b).is_ok());
        b.sequence += 1;
        assert!(measure(&a, &b).is_err());
        b.sequence = a.sequence;
        b.hardware_frames += 1;
        assert!(measure(&a, &b).is_err());
        b.hardware_frames = a.hardware_frames;
        b.clipped = true;
        assert!(measure(&a, &b).is_err());
        b.clipped = false;
        b.x_origin += a.x_increment;
        assert!(measure(&a, &b).is_err());
        b.x_origin = a.x_origin;
        b.timed_samples = None;
        assert!(measure(&a, &b).is_err());
    }
    #[test]
    fn filter_response_uses_a_dc_fit_and_reports_output_relative_to_excitation() {
        for hz in [150., 1000., 4700.] {
            let dt = 1. / 100_000.;
            let ratio: f64 = hz / 1000.;
            let gain = 1. / (1. + ratio * ratio).sqrt();
            let phase = -ratio.atan();
            let x: Vec<_> = (0..4321)
                .map(|i| (1.2 + 0.8 * (TAU * hz * i as f64 * dt + 1.3).sin()) as f32)
                .collect();
            let y: Vec<_> = (0..x.len())
                .map(|i| {
                    (-0.45 + gain * 0.8 * (TAU * hz * i as f64 * dt + 1.3 + phase).sin()) as f32
                })
                .collect();
            let (peak, q, p) = fit(&x, &y, dt, hz).unwrap();
            assert!((20. * (peak[1] / peak[0]).log10() - 20. * gain.log10()).abs() < 0.00001);
            assert!((p - phase.to_degrees()).abs() < 0.00001 && q.iter().all(|r| *r > 0.9999));
            assert!(fit(&x, &vec![1.; x.len()], dt, hz).is_err());
        }
    }
}
