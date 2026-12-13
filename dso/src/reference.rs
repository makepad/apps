//! Reference display adjustments affect only the stored trace's display.
//! Difference uses original calibrated volts and the common time interval.
use super::raw_record::{block_extrema,Record};
use crate::capture::PhaseSamples;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Appearance {
    pub gain: f64,
    pub offset: f64,
    pub color: usize,
    pub label: String,
}
impl Default for Appearance {
    fn default() -> Self { Self { gain:1., offset:0., color:0, label:String::new() } }
}

pub(crate) const COLORS: [(&str,[f32;3]);4] = [
    ("Blue",[0.56,0.73,1.]), ("Rose",[1.,0.54,0.72]), ("Mint",[0.47,0.91,0.68]), ("White",[0.93,0.95,0.96])
];

pub(crate) fn difference(a:&Record,b:&Record) -> Result<Record,&'static str> {
    let av=&a.data;
    let bv=&b.data;
    // Work relative to the origins so the small interval survives a shared
    // nonzero time offset. Restrict output to actual source sample times.
    let shift=av.x_origin-bv.x_origin;
    let first=((-shift/av.x_increment).ceil().max(0.)) as usize;
    let end=(bv.samples.len()-1) as f64*bv.x_increment;
    let last=(((end-shift)/av.x_increment).floor() as isize).min(av.samples.len() as isize-1);
    if last<0 || first>=last as usize { return Err("Reference has fewer than two overlapping sample times"); }
    let last=last as usize;
    let mut samples=Vec::with_capacity(last-first+1);
    for (k,&v) in av.samples[first..=last].iter().enumerate() {
        let pos=((shift+(k+first) as f64*av.x_increment)/bv.x_increment).clamp(0.,(bv.samples.len()-1) as f64);
        let i=pos.floor() as usize;
        let l=f64::from(bv.samples[i]);
        let r=f64::from(bv.samples[(i+1).min(bv.samples.len()-1)]);
        let value=(f64::from(v)-(l+(r-l)*pos.fract())) as f32;
        if !value.is_finite() { return Err("Difference exceeds the supported voltage range"); }
        samples.push(value);
    }
    let extrema=block_extrema(&samples);
    let data=Arc::new(PhaseSamples{ samples, x_origin:a.time(first), x_increment:av.x_increment });
    Ok(Record { data, extrema, offset:0., ..a.clone() })
}

impl super::raw_record::Inspector {
    pub fn difference(&mut self, on:bool) -> bool {
        self.delta=None;
        self.message=None;
        if !on { return true; }
        let pair=self.record.as_ref().zip(self.refs.slots[self.refs.selected].as_ref());
        let Some((source,reference))=pair else {return false;};
        match difference(source,reference) {
            Ok(r)=>{self.delta=Some(r);true}
            Err(e)=>{self.message=Some(e.into());false}
        }
    }

    pub fn reference_position(&mut self, gain:f64, offset:f64) -> bool {
        if self.refs.slots[self.refs.selected].is_none() || !gain.is_finite() || !(0.0625..=16.).contains(&gain) ||
            !offset.is_finite() || offset.abs()>1e9 {return false;}
        let a=&mut self.refs.appearance[self.refs.selected];
        a.gain=gain;
        a.offset=offset;
        true
    }

    pub fn reference_label(&mut self, label:&str) -> bool {
        if self.refs.slots[self.refs.selected].is_none() || label.chars().count()>20 || label.chars().any(char::is_control) { return false; }
        self.refs.appearance[self.refs.selected].label=label.into();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture::Channel, plot::test_waveform};
    fn record(id:u64, origin:f64, dt:f64, samples:Vec<f32>)->Record {
        let mut f=test_waveform(id);
        f.channel=Channel::Ch1;
        f.phase_raw=Some(Arc::new(PhaseSamples{x_origin:origin,x_increment:dt,samples}));
        Record::capture(&f).unwrap()
    }
    #[test]
    fn subtracts_only_common_time_samples_in_original_volts_with_offset_grids() {
        let a=record(6,-1.,0.25,vec![2.;9]);
        let b=record(3,-0.5,0.5,vec![0.,1.,-1.]);
        let d=difference(&a,&b).unwrap();
        assert_eq!((d.data.x_origin,d.data.x_increment),(-0.5,0.25));
        assert_eq!(d.data.samples,[2.,1.5,1.,2.,3.]);
        assert!(difference(&a,&record(2,3.,0.5,vec![0.,1.])).is_err());
    }
}
