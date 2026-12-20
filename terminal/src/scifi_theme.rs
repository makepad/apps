//! Color roles are shared by the glass, terminal palette and instruments.
use crate::term::color::Rgb;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScifiPreset {
    #[default]
    Orbital,
    Blade,
    Solaris,
    Hyperion,
    Stealth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxLevel {
    Low,
    #[default]
    Cinema,
    Overdrive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Nebula, Scanlines, Glow, Ignition, Trail, Shockwaves, Scroll, Rail, Drawer,
}

impl Layer {
    pub const ALL: [Self; 9] = [
        Self::Nebula, Self::Scanlines, Self::Glow, Self::Ignition, Self::Trail,
        Self::Shockwaves, Self::Scroll, Self::Rail, Self::Drawer,
    ];

    pub fn name(self) -> &'static str {
        ["Nebula & grid", "Aperture scanlines", "Selective bloom", "Text ignition",
         "Cursor trail", "Shockwaves", "Smooth scroll", "Minimap rail", "Telemetry drawer"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cinema {
    pub preset: ScifiPreset,
    pub level: VfxLevel,
    disabled: u16,
}

impl Cinema {
    pub fn toggle(&mut self, layer: Layer) {
        self.disabled ^= 1 << layer as u16;
    }

    pub fn enabled(self, layer: Layer) -> bool {
        self.disabled & (1 << layer as u16) == 0
    }

    pub fn intensity(self) -> f32 {
        if self.preset == ScifiPreset::Stealth {
            return 0.0;
        }
        match self.level {
            VfxLevel::Low => 0.35,
            VfxLevel::Cinema => 0.75,
            VfxLevel::Overdrive => 1.0,
        }
    }

    pub fn encode(self) -> String {
        format!("{}/{}/{:x}", self.preset.name(), self.level.name(), self.disabled)
    }

    pub fn decode(s: &str) -> Option<Self> {
        let mut parts = s.split('/');
        let (p, l) = (parts.next()?, parts.next()?);
        let preset = ScifiPreset::ALL.into_iter().find(|v| v.name() == p)?;
        let level = VfxLevel::ALL.into_iter().find(|v| v.name() == l)?;
        let disabled = u16::from_str_radix(parts.next()?, 16).ok()?;
        (disabled < 1 << Layer::ALL.len() && parts.next().is_none())
            .then_some(Self { preset, level, disabled })
    }
}

impl VfxLevel {
    pub const ALL: [Self; 3] = [Self::Low, Self::Cinema, Self::Overdrive];

    pub fn name(self) -> &'static str {
        ["LOW", "CINEMA", "OVERDRIVE"][self as usize]
    }

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy)]
pub struct Colors {
    pub ansi: [Rgb; 16],
    pub accent: Rgb,
    pub secondary: Rgb,
}

pub const fn rgb(hex: u32) -> Rgb {
    Rgb::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl ScifiPreset {
    pub const ALL: [Self; 5] = [Self::Orbital, Self::Blade, Self::Solaris, Self::Hyperion, Self::Stealth];

    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }

    pub fn name(self) -> &'static str {
        ["ORBITAL", "BLADE", "SOLARIS", "HYPERION", "STEALTH"][self as usize]
    }

    pub fn colors(self) -> Colors {
        let (accent, secondary, palette) = match self {
            Self::Orbital => (0x38e8ff, 0xffb84d, [
                0x050911, 0xff4466, 0x44ebb0, 0xffb84d, 0x65aaff, 0xc495ff, 0x38e8ff, 0xd9f0ff,
                0x748ca5, 0xff8097, 0x9cffcf, 0xffdf8a, 0x91cfff, 0xe7beff, 0x99f7ff, 0xf6fcff]),
            Self::Blade => (0xffaa33, 0xff6b2b, [
                0x0c0907, 0xff3b30, 0xadd887, 0xffaa33, 0x7bbaff, 0xf39eb2, 0x67d9db, 0xf5e6cc,
                0xa18b76, 0xff8566, 0xd4f299, 0xffd981, 0xadd8ff, 0xffbfdb, 0xa8f3eb, 0xfff9ed]),
            Self::Solaris => (0x2ef2a2, 0x19c4d8, [
                0x040d0a, 0xff5c5c, 0x2ef2a2, 0xffc867, 0x6dafff, 0xe998e0, 0x19c4d8, 0xd4f7e8,
                0x739c90, 0xff9985, 0x93ffd0, 0xffedac, 0x9cd4ff, 0xffbbec, 0x72f4f4, 0xf1fffa]),
            Self::Hyperion => (0x3ca8ff, 0xe048ff, [
                0x070614, 0xff4d79, 0x51eaaa, 0xffc559, 0x3ca8ff, 0xe048ff, 0x47dcff, 0xe0e4ff,
                0x918eb4, 0xff8bab, 0x91ffdb, 0xffe6a1, 0x91c6ff, 0xefafff, 0xaefbff, 0xf9f8ff]),
            Self::Stealth => (0xacc4d7, 0xc3b49b, [
                0x0c1016, 0xed8087, 0x8cccc0, 0xe3c583, 0x90b4e1, 0xc5acce, 0x88c8d6, 0xdde8f1,
                0x8293a8, 0xffa4ac, 0xb2e6d4, 0xf5dfaa, 0xbbd8fa, 0xdfc9ed, 0xbfe5ef, 0xffffff]),
        };
        Colors { ansi: palette.map(rgb), accent: rgb(accent), secondary: rgb(secondary) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinema_roundtrip_and_contrast() {
        let mut config = Cinema::default();
        for preset in ScifiPreset::ALL {
            assert_eq!(preset, config.preset);
            let p = preset.colors().ansi;
            assert!((p[7].luminance() + 0.05) / (p[0].luminance() + 0.05) > 12.0);
            for _ in VfxLevel::ALL {
                for layer in Layer::ALL {
                    config.toggle(layer);
                    assert_eq!(Some(config), Cinema::decode(&config.encode()));
                }
                config.level = config.level.next();
            }
            assert_eq!(config.level, VfxLevel::Cinema);
            config.preset = preset.next();
        }
        assert_eq!(config.preset, ScifiPreset::Orbital);
        assert!(Cinema::decode("ORBITAL/LOW/200").is_none());
        assert_eq!(ScifiPreset::Orbital.colors().accent, rgb(0x38e8ff));
    }
}
