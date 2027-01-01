//! The duck itself as a part of the home: its lamp is one of the lights.
use super::{Backend, DeviceKind, ElvisOrder, HomeBackend, HomeDevice, HomeEvent, Want};

pub struct ElvisEntityBackend(HomeDevice);

impl Default for ElvisEntityBackend {
    fn default() -> Self {
        Self(HomeDevice { id: "elvis:lamp".into(), name: "Elvis lamp".into(), room: String::new(), kind: DeviceKind::Color, is_on: false, level: 1., color: Some([255; 3]), backend: Backend::Elvis })
    }
}

impl HomeBackend for ElvisEntityBackend {
    fn backend(&self) -> Backend {
        Backend::Elvis
    }

    /// Its lamp begins dark each time.
    fn load(&mut self, _: Vec<HomeDevice>) -> bool {
        true
    }

    fn apply(&mut self, wants: &[Want], out: &mut Vec<HomeEvent>) -> Result<(), String> {
        for want in wants {
            want.put(&mut self.0);
            let level = if self.0.is_on { self.0.level } else { 0. };
            out.push(HomeEvent::Elvis(ElvisOrder::Lamp(self.0.color.unwrap_or([255; 3]).map(|v| (f32::from(v) * level).round() as u8))));
        }
        Ok(())
    }

    fn devices(&self) -> &[HomeDevice] {
        std::slice::from_ref(&self.0)
    }

    fn status(&self) -> String {
        "Here".into()
    }
}
