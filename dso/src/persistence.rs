use crate::host::Instant;
use std::time::Duration;

/// Auto preserves the existing 450 ms phosphor half-life. The numbered settings
/// specify a visible duration, with an eight-stop fade to display black.
#[derive(Clone,Copy,Debug,Default,PartialEq,Eq)]
pub(crate) enum Persistence {
    #[default]
    Auto, Minimum, Ms100, Ms200, Ms500, S1, S2, S5, S10, Infinite,
}

impl Persistence {
    pub const ALL:[Self;10]=[Self::Auto,Self::Minimum,Self::Ms100,Self::Ms200,Self::Ms500,Self::S1,Self::S2,Self::S5,Self::S10,Self::Infinite];
    pub fn name(self)->&'static str {
        match self {Self::Auto=>"auto",Self::Minimum=>"min",Self::Ms100=>"100ms",Self::Ms200=>"200ms",Self::Ms500=>"500ms",Self::S1=>"1s",Self::S2=>"2s",Self::S5=>"5s",Self::S10=>"10s",Self::Infinite=>"infinite"}
    }
    pub fn decay(self)->(f32,f32) {
        let seconds=match self {
            Self::Auto=>return (0.45,4.5),Self::Minimum=>return (0.,0.),Self::Infinite=>return (-1.,f32::INFINITY),
            Self::Ms100=>0.1,Self::Ms200=>0.2,Self::Ms500=>0.5,Self::S1=>1.,Self::S2=>2.,Self::S5=>5.,Self::S10=>10.,
        };
        (seconds/8.,seconds)
    }
}

/// Acquisition timestamps and rendering use the same local monotonic clock.
/// Time spent holding a stopped waveform does not age its retained exposure.
pub(crate) struct Clock {
    origin:Instant,
    held:Option<Instant>,
    paused:Duration,
}

impl Clock {
    pub fn new(origin:Instant)->Self {Self{origin,held:None,paused:Duration::ZERO}}
    pub fn advance(&mut self,now:Instant,stopped:bool)->f32 {
        if stopped {self.held.get_or_insert(now);}
        else if let Some(start)=self.held.take() {self.paused+=now.saturating_duration_since(start);}
        self.stamp(now)
    }
    pub fn stamp(&self,t:Instant)->f32 {
        let t=self.held.map_or(t,|stop|stop.min(t));
        1.+t.saturating_duration_since(self.origin).saturating_sub(self.paused).as_secs_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_lifetimes_hold_and_resume_with_the_capture_clock() {
        let t=Instant::now();
        let mut clock=Clock::new(t);
        assert_eq!(clock.advance(t+Duration::from_secs(1),false),2.);
        assert_eq!(clock.advance(t+Duration::from_secs(2),true),3.);
        assert_eq!(clock.advance(t+Duration::from_secs(22),true),3.);
        assert_eq!(clock.advance(t+Duration::from_secs(32),false),3.);
        assert_eq!(clock.advance(t+Duration::from_secs(33),false),4.);
        for (mode,limit) in Persistence::ALL[2..9].iter().zip([0.1,0.2,0.5,1.,2.,5.,10.]) {
            assert_eq!(mode.decay(),(limit/8.,limit));
        }
        assert!(Persistence::Infinite.decay().1.is_infinite());
        assert_eq!(Persistence::Minimum.decay(),(0.,0.));
    }
}
