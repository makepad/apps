//! Reading preferences shared by all accounts, independent of the cache and sign-in.
use crate::credentials::{private_dir, write_private_atomic};
use makepad_strict_json::{obj, parse, s, Value};
use makepad_widgets::{Html, TextStyle};
use std::path::Path;

const FILE: &str = "preferences.json";

/// The reader's header at the default scale: 13, 12 and 15 px (a `font_size` is 3/4 of the pixels).
pub const READER_FROM_PT: f32 = 9.75;
pub const READER_META_PT: f32 = 9.0;
pub const READER_SUBJECT_PT: f32 = 11.25;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadingFont {
    #[default]
    Sans,
    Serif,
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextScale {
    Compact,
    #[default]
    Default,
    Large,
    ExtraLarge,
}

impl TextScale {
    pub fn larger(self) -> Self {
        match self {
            Self::Compact => Self::Default,
            Self::Default => Self::Large,
            Self::Large | Self::ExtraLarge => Self::ExtraLarge,
        }
    }

    pub fn smaller(self) -> Self {
        match self {
            Self::Compact | Self::Default => Self::Compact,
            Self::Large => Self::Default,
            Self::ExtraLarge => Self::Large,
        }
    }

    /// The body text in logical pixels, which are macOS points. HTML mail and plain text share it.
    fn body_px(self) -> u16 {
        match self {
            Self::Compact => 12,
            Self::Default => 13,
            Self::Large => 15,
            Self::ExtraLarge => 17,
        }
    }

    /// `body_px` as a `font_size`: 96 pixels are 72 of its points.
    pub fn body_pt(self) -> f32 {
        f32::from(self.body_px()) * 0.75
    }

    /// Scale the list and headers more gently so sender, date and subject still fit.
    pub fn ui_scale(self) -> f32 {
        match self {
            Self::Compact => 0.9,
            Self::Default => 1.0,
            Self::Large => 1.12,
            Self::ExtraLarge => 1.24,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MailPreferences {
    pub auto_dark: bool,
    pub reading_font: ReadingFont,
    pub text_scale: TextScale,
    pub block_remote_images: bool,
}

impl Default for MailPreferences {
    fn default() -> Self {
        Self {
            auto_dark: true,
            reading_font: ReadingFont::Sans,
            text_scale: TextScale::Default,
            block_remote_images: true,
        }
    }
}

impl MailPreferences {
    pub fn load(mail_dir: &Path) -> Self {
        let Ok(bytes) = std::fs::read(mail_dir.join(FILE)) else { return Self::default() };
        let Ok(value) = parse(&bytes) else { return Self::default() };
        let defaults = Self::default();
        Self {
            auto_dark: value.get("auto_dark").and_then(Value::as_bool).unwrap_or(defaults.auto_dark),
            reading_font: match value.get("reading_font").and_then(Value::as_str) {
                Some("serif") => ReadingFont::Serif,
                Some("mono") => ReadingFont::Mono,
                _ => defaults.reading_font,
            },
            text_scale: match value.get("text_scale").and_then(Value::as_str) {
                Some("compact") => TextScale::Compact,
                Some("large") => TextScale::Large,
                Some("extra_large") => TextScale::ExtraLarge,
                _ => defaults.text_scale,
            },
            block_remote_images: value.get("block_remote_images").and_then(Value::as_bool).unwrap_or(defaults.block_remote_images),
        }
    }

    pub fn save(&self, mail_dir: &Path) -> Result<(), String> {
        let json = obj(vec![
            ("auto_dark", Value::Bool(self.auto_dark)),
            ("reading_font", s(match self.reading_font {
                ReadingFont::Sans => "sans",
                ReadingFont::Serif => "serif",
                ReadingFont::Mono => "mono",
            })),
            ("text_scale", s(match self.text_scale {
                TextScale::Compact => "compact",
                TextScale::Default => "default",
                TextScale::Large => "large",
                TextScale::ExtraLarge => "extra_large",
            })),
            ("block_remote_images", Value::Bool(self.block_remote_images)),
        ]).to_json();
        private_dir(mail_dir)?;
        write_private_atomic(&mail_dir.join(FILE), json.as_bytes())
    }

    /// Plain text and its preview use the same style, including links in the text flow.
    pub fn apply_body(self, html: &mut Html, sans: &TextStyle) {
        let flow = &mut html.text_flow;
        flow.font_size = self.text_scale.body_pt();
        flow.text_style_normal = match self.reading_font {
            ReadingFont::Sans => sans,
            ReadingFont::Serif => &flow.text_style_serif,
            ReadingFont::Mono => &flow.text_style_fixed,
        }.clone();
    }

    /// StaticHtmlView applies these defaults underneath the sender's own styles.
    pub fn base_css(self) -> String {
        let family = match self.reading_font {
            ReadingFont::Sans => "system-ui, -apple-system, sans-serif",
            ReadingFont::Serif => "Georgia, serif",
            ReadingFont::Mono => "'JetBrains Mono', monospace",
        };
        let px = self.text_scale.body_px();
        format!("html{{background:#ffffff;color:#1a1a1a;font-family:{family};font-size:{px}px;line-height:1.5}}\
            body{{margin:0}}a{{color:#0b57d0}}img{{max-width:100%;height:auto}}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gmail::testutil::TempDir;

    #[test]
    fn preferences_round_trip_and_replace_the_previous_file() {
        let dir = TempDir::new("preferences");
        let mail = dir.path().join("mail");
        let mut prefs = MailPreferences::default();
        assert_eq!(MailPreferences::load(&mail), prefs);
        for font in [ReadingFont::Sans, ReadingFont::Serif, ReadingFont::Mono] {
            prefs.reading_font = font;
            prefs.auto_dark = !prefs.auto_dark;
            for scale in [TextScale::Compact, TextScale::Default, TextScale::Large, TextScale::ExtraLarge] {
                prefs.text_scale = scale;
                prefs.block_remote_images = !prefs.block_remote_images;
                prefs.save(&mail).unwrap();
                assert_eq!(MailPreferences::load(&mail), prefs);
            }
        }
        assert_eq!(std::fs::read_dir(mail).unwrap().count(), 1);
    }

    #[test]
    fn corrupt_preferences_keep_privacy_defaults() {
        let dir = TempDir::new("corrupt-prefs");
        let path = dir.path().join(FILE);
        std::fs::write(&path, br#"{"block_remote_images":false,"#).unwrap();
        assert_eq!(MailPreferences::load(dir.path()), MailPreferences::default());
        std::fs::write(&path, br#"{"reading_font":"other","text_scale":"large","block_remote_images":"false"}"#).unwrap();
        let prefs = MailPreferences::load(dir.path());
        assert_eq!(prefs, MailPreferences { text_scale: TextScale::Large, ..Default::default() });
    }

    #[test]
    fn reading_sizes_and_fonts_scale_together() {
        let mut prefs = MailPreferences::default();
        assert_eq!(prefs.text_scale.ui_scale(), 1.0);
        prefs.text_scale = prefs.text_scale.smaller();
        assert_eq!(prefs.text_scale.smaller(), TextScale::Compact);
        let mut last_scale = 0.0;
        for (pt, px) in [(9.0, 12), (9.75, 13), (11.25, 15), (12.75, 17)] {
            assert_eq!(prefs.text_scale.body_pt(), pt);
            assert!(prefs.text_scale.ui_scale() > last_scale);
            last_scale = prefs.text_scale.ui_scale();
            for (font, family) in [
                (ReadingFont::Sans, "system-ui, -apple-system, sans-serif"),
                (ReadingFont::Serif, "Georgia, serif"),
                (ReadingFont::Mono, "'JetBrains Mono', monospace"),
            ] {
                prefs.reading_font = font;
                assert!(prefs.base_css().contains(&format!("font-family:{family};font-size:{px}px;line-height:1.5")));
            }
            prefs.text_scale = prefs.text_scale.larger();
        }
        assert_eq!(prefs.text_scale, TextScale::ExtraLarge);
    }
}
