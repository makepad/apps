//! The bundled effect library: every document in `stage/resources/effects`
//! compiled into the binary (bundled_effects.rs), with what hosts ask of it — a
//! document by name, its
//! title, whether it is a transition (and its rank) or shows text, its
//! category (the store's `effect_doc` rule), and a placeholder picture.
//! A user's own documents live in the asset store and its observed folders
//! (makepad-asset-store's `observe`), which publish `vjfx/<stem>` like any
//! asset.

#[cfg(feature = "catalog")]
use makepad_asset_data::effect_doc::{self, EffectCategory};
#[cfg(feature = "catalog")]
use std::collections::HashMap;
use std::sync::OnceLock;

#[path = "bundled_effects.rs"]
mod bundled_effects;
use bundled_effects::BUNDLED;

/// Every bundled effect document, name + splash source, in numeric order
/// of its stem (bundled_effects.rs lists the directory's documents).
pub fn bundled_presets() -> &'static [(&'static str, &'static str)] {
    BUNDLED
}

/// Whether `source` is exactly a bundled document's text (the only
/// effect documents that run as trusted code).
pub fn is_bundled_text(source: &str) -> bool {
    use std::hash::{Hash, Hasher};
    fn digest(s: &str) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        s.hash(&mut h);
        h.finish()
    }
    static DIGESTS: std::sync::OnceLock<std::collections::HashMap<u64, usize>> = std::sync::OnceLock::new();
    let digests = DIGESTS.get_or_init(|| BUNDLED.iter().enumerate().map(|(i, (_, t))| (digest(t), i)).collect());
    digests.get(&digest(source)).is_some_and(|i| BUNDLED[*i].1 == source)
}

/// A bundled preset by name. `None` = no such preset.
pub fn resolve_preset(name: &str) -> Option<(&'static str, &'static str)> {
    bundled_presets().iter().find(|(n, _)| *n == name).copied()
}

/// A bundled document's text by its stem, else by the display name its
/// `name:` line gives (the first such document in the library's order).
/// `None` = neither. A livecoded stand-in is [`preset_source`]'s.
pub fn bundled_source(stem_or_name: &str) -> Option<&'static str> {
    if let Some((_, source)) = resolve_preset(stem_or_name) {
        return Some(source);
    }
    bundled_presets().iter().find(|(stem, source)| title_of(source, stem) == stem_or_name).map(|(_, source)| *source)
}

/// LIVECODED DOCUMENTS: effect documents the host reads from a folder an
/// operator (or an agent) edits, by the file's stem. One of a bundled
/// preset's name stands in for it while it is there. The live frame graph
/// asks [`preset_source`], so a saved file plays on the next plan.
fn live_table() -> &'static std::sync::RwLock<Vec<(String, std::sync::Arc<str>)>> {
    static LIVE: OnceLock<std::sync::RwLock<Vec<(String, std::sync::Arc<str>)>>> = OnceLock::new();
    LIVE.get_or_init(Default::default)
}

static LIVE_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Moves whenever a livecoded document arrives, changes or goes: what a
/// list of the effects watches to read them again.
pub fn live_generation() -> u64 {
    LIVE_GENERATION.load(std::sync::atomic::Ordering::Acquire)
}

/// A livecoded document, new or changed.
pub fn set_live_document(name: &str, source: &str) {
    LIVE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let mut table = live_table().write().unwrap_or_else(std::sync::PoisonError::into_inner);
    table.retain(|(held, _)| held != name);
    table.push((name.to_string(), std::sync::Arc::from(source)));
}

/// A livecoded document gone (its file was removed).
pub fn forget_live_document(name: &str) {
    LIVE_GENERATION.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    live_table().write().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(held, _)| held != name);
}

/// Every livecoded document, by name.
pub fn live_documents() -> Vec<(String, std::sync::Arc<str>)> {
    live_table().read().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// What a preset name plays: its livecoded document, else the bundled one.
pub fn preset_source(name: &str) -> Option<std::sync::Arc<str>> {
    let live = live_table().read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().find(|(held, _)| held == name).map(|(_, source)| source.clone());
    live.or_else(|| resolve_preset(name).map(|(_, source)| std::sync::Arc::from(source)))
}

/// Bundled presets that work as CROSSFADE TRANSITIONS: the screen/warp
/// family plus the input-driven tiles/lens looks — every one of them shapes
/// `input0` (the program mix, in transition-slot mode) rather than replacing
/// it with an unrelated scene.
/// ORDER IS THE LANE ORDER: everyday → rare. The plain crossfade leads,
/// then the broadcast classics (wipes, iris, push, blinds), the MX50
/// keys/overlays, and the art transitions last. `transition_rank` turns an
/// alias into its index here — the TRANSITION chip sorts by it, so the
/// lane reads the same every night regardless of publish stamps.
pub const TRANSITION_PRESETS: &[&str] = &[
    // The everyday one, #1 by law.
    "101_trans_dissolve",
    // Broadcast classics.
    "102_trans_wipe",
    "104_trans_iris",
    "105_trans_push",
    "106_trans_blinds",
    // Geometric mask wipes.
    "114_trans_barn_doors_h",
    "118_trans_slat_sweep_u",
    "124_trans_jaws_h",
    "126_trans_brickwork",
    "127_trans_checker_tiles",
    "130_trans_ring_bloom",
    "138_trans_grain_dissolve",
    "136_trans_rect_field",
    // Pattern wipes.
    "140_trans_ripple_wipe",
    "141_trans_panel_wipe",
    "142_trans_press_wipe",
    "143_trans_roto_wipe",
    // Colour band wipes: a flat-colour shape covers deck A and uncovers
    // deck B behind it (BAND 0 is the plain shape wipe).
    "600_trans_band_sweep",
    "601_trans_band_bars",
    "602_trans_band_stripes",
    "603_trans_band_iris",
    "604_trans_band_cross",
    "605_trans_band_rings",
    "606_trans_band_waves",
    "607_trans_band_swirl",
    // Liquid wipes: paint with fillets, drips and drops.
    "608_trans_liquid_drip",
    "609_trans_liquid_blobs",
    "610_trans_liquid_splash",
    "611_trans_liquid_streaks",
    "612_trans_liquid_tide",
    // Light: a burst of warm light hides the cut.
    "615_trans_light_leak",
    // Hand-drawn: ink, a rolling dust wall, a curling wave, comic speed
    // lines, colour ribbons.
    "616_trans_dust_wall",
    "617_trans_curl_wave",
    "618_trans_speed_lines",
    "619_trans_ribbon_sweep",
    "622_trans_cloud_bank",
    "623_trans_fire_wall",
    "624_trans_electric_wipe",
    "625_trans_smoke_burst",
    // Hand-drawn liquid shapes and paint: tiles, blooms, swirls,
    // strokes, a pour, bands, splatter and splats.
    "626_trans_liquid_tiles",
    "627_trans_liquid_bloom",
    "628_trans_liquid_swirl",
    "629_trans_liquid_strokes",
    "630_trans_paint_pour",
    "631_trans_paint_bands",
    "632_trans_paint_splatter",
    "633_trans_liquid_splat",
    // Hand-drawn splashes, slashes, bursts and scribbles.
    "634_trans_spiral_splash",
    "635_trans_slash_burst",
    "636_trans_ray_burst",
    "637_trans_liquid_flood",
    "638_trans_smoke_cover",
    "639_trans_scribble_fill",
    // Cartoon puffs, drips, bursts and covers.
    "660_trans_puff_burst",
    "661_trans_drip_sweep",
    "663_trans_bolt_burst",
    "664_trans_sparkle_swipe",
    "665_trans_blast_flicker",
    "670_trans_dust_cloud",
    "671_trans_popcorn_puffs",
    "672_trans_frost_burst",
    "674_trans_scallop_close",
    "675_trans_ember_bubbles",
    "676_trans_candy_clouds",
    "681_trans_liquid_cover",
    "682_trans_paint_cover",
    "685_trans_iris_cover",
    "686_trans_swoosh_cover",
    "687_trans_puff_burst",
    "688_trans_smoke_shear",
    "689_trans_water_flood",
    "693_trans_speed_streaks",
    "697_trans_meteor_cloud",
    "698_trans_whip_paint",
    "699_trans_shard_flash",
    "700_trans_blast_billows",
    "701_trans_stream_flood",
    "702_trans_blast_ring",
    "703_trans_flash_rip",
    // MX50 keys / overlays.
    "107_trans_lumakey",
    "108_trans_chromakey",
    "109_trans_additive",
    "110_trans_negative",
    "111_trans_pip",
    // Blend / combine modes.
    "145_trans_multiply",
    "149_trans_dither_fade",
    "150_trans_dither_multiply",
    "153_trans_tint_blend",
    "154_trans_overlay",
    "155_trans_alpha_layer",
    // Art transitions, rarest last.
    "17_video_trails",
    "18_video_tiltshift",
    "16_kaleido_video",
    "49_vhs_breakup",
    "50_mosaic_pump",
    "51_uv_maelstrom",
    "52_spectral_smear",
    "58_kaleido_bloom_feed",
    "59_zoom_echo",
    "79_tile_lagoon",
    "80_bar_shatter",
    "81_conveyor_wall",
    "89_beat_lens",
    // Plane-in-3D: the picture as a card in a room.
    "211_trans_turn_away",
    "213_trans_zoom_in",
    "215_trans_barn_doors_rotating",
    "216_trans_card_flip",
    // The two-deck videomesh art transition (video shell off a sphere).
    "242_trans_ball",
    // The gl-transitions ports (github.com/gl-transitions/gl-transitions,
    // each file MIT except 564 and 565, which are BSD; its author and
    // licence in its header), 501-598, one
    // group per ten-block:
    // Shape wipes and irises.
    "501_trans_heart",
    "502_trans_star_wipe",
    "504_trans_polar_function",
    "505_trans_polka_dots",
    "506_trans_circle_crop",
    "508_trans_bow_tie",
    "509_trans_bow_tie_split",
    "510_trans_squares_wire",
    "511_trans_wind",
    "512_trans_window_blinds",
    "513_trans_undulating_burn_out",
    "514_trans_static_wipe",
    "515_trans_zoom_in_circles",
    // Slides and moves.
    "520_trans_split_slide",
    "521_trans_slide_over",
    "522_trans_directional_scaled",
    "523_trans_slides",
    "524_trans_rolls",
    "525_trans_rotate_scale_vanish",
    "526_trans_rotate_scale_fade",
    "527_trans_rotate_tiles",
    "528_trans_fold",
    "529_trans_simple_flip",
    "530_trans_bounce",
    "531_trans_squeeze",
    "532_trans_zoom_wipe",
    // Zooms and warps.
    "540_trans_simple_zoom",
    "542_trans_zoom_in_out",
    "543_trans_scale_in",
    "544_trans_dreamy_zoom",
    "545_trans_cross_zoom",
    "546_trans_directional_warp",
    "547_trans_swirl",
    "548_trans_water_drop",
    "549_trans_ripple",
    "550_trans_butterfly_wave",
    "551_trans_fly_eye",
    "552_trans_crazy_parametric",
    "553_trans_dreamy",
    "554_trans_morph",
    "555_trans_coord_from_in",
    "556_trans_revolve",
    "557_trans_tangent_motion_blur",
    "558_trans_mosaic_flight",
    // Faces in 3D.
    "560_trans_cube",
    "561_trans_doorway",
    "562_trans_swap",
    "563_trans_book_flip",
    "564_trans_page_curl",
    "565_trans_stereo_viewer",
    // Colour, blur and pixel fades.
    "570_trans_defocus_blur",
    "571_trans_hsv_fade",
    "572_trans_fade_grayscale",
    "573_trans_color_phase",
    "574_trans_colour_distance",
    "575_trans_edge_fade",
    "576_trans_pixelize",
    "578_trans_kaleidoscope",
    "579_trans_power_kaleido",
    // Burns and melts.
    "580_trans_perlin",
    "581_trans_burn_noise",
    "582_trans_luma_burn",
    "583_trans_luminance_melt",
    "584_trans_crosshatch",
    "585_trans_film_burn",
    "586_trans_fragment",
    // Glitch and static.
    "590_trans_glitch_displace",
    "591_trans_glitch_memories",
    "592_trans_parametric_glitch",
    "593_trans_tv_static",
    "594_trans_static_fade",
    "595_trans_old_tv_lost_signal",
    "596_trans_strip_datamosh",
    // The datamosh engine in the live crossfader (its document is the
    // stand-in elsewhere).
    "139_trans_datamosh",
    "597_trans_drop_zone_flicker",
    "598_trans_doom_melt",
    // Seamless camera moves: the picture whips away, the cut hides in the
    // motion blur, the next picture lands.
    "640_trans_seamless_pan",
    "641_trans_seamless_zoom",
    "642_trans_seamless_spin",
    "643_trans_seamless_perspective",
    // Both pictures cut into pieces hung in one volume, the view swinging
    // from one viewpoint to the other.
    "644_trans_collage",
    // A displacement-map distortion: the pictures tear along a grey
    // pattern as one is pushed off and the other pushed in.
    "645_trans_distortion",
];

pub fn is_transition_preset(name: &str) -> bool {
    TRANSITION_PRESETS.contains(&name)
}

/// The alias's position in the rarity order above; unknown docs (imported
/// or generated transitions) sort after every bundled one.
pub fn transition_rank(alias: &str) -> usize {
    let name = alias.rsplit('/').next().unwrap_or(alias);
    TRANSITION_PRESETS
        .iter()
        .position(|preset| *preset == name)
        .unwrap_or(usize::MAX)
}

/// What a bundled preset does to the picture, read once from the
/// `category:` line its document carries (or its engine, when it has
/// none). `None` for a transition — that has its own lane — and for a name
/// that is not bundled. The categories are the store's (`effect_doc`), so
/// this is part of `catalog`.
#[cfg(feature = "catalog")]
pub fn preset_category(name: &str) -> Option<EffectCategory> {
    static CATEGORIES: OnceLock<HashMap<&'static str, EffectCategory>> = OnceLock::new();
    CATEGORIES
        .get_or_init(|| {
            bundled_presets()
                .iter()
                .filter(|(name, _)| !is_transition_preset(name))
                .map(|(name, source)| (*name, effect_doc::effect_category(source)))
                .collect()
        })
        .get(name)
        .copied()
}

/// The value of a top-level `key:` in a document, as written: the store's
/// own scanner rule (`effect_doc`), which that crate keeps to itself. The
/// key must OPEN its line or follow a `{` / `,`, so a prose header that
/// quotes `input0: "text"` in backticks never counts.
fn doc_field(source: &str, key: &str) -> Option<String> {
    let needle = format!("{key}:");
    let bytes = source.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = source[from..].find(&needle) {
        let at = from + rel;
        from = at + needle.len();
        // A longer key ending in this one (`xinput0:`) is not it.
        if at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_') {
            continue;
        }
        let line_start = bytes[..at].iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
        let opens_line = bytes[line_start..at].iter().all(u8::is_ascii_whitespace);
        let prev = bytes[..at].iter().rev().find(|b| !b.is_ascii_whitespace()).copied();
        if !opens_line && !matches!(prev, None | Some(b'{') | Some(b',')) {
            continue;
        }
        let rest = source[at + needle.len()..].lines().next().unwrap_or_default().trim();
        let value = rest.split(&[',', '}'][..]).next().unwrap_or_default().trim().trim_matches('"');
        return Some(value.to_string());
    }
    None
}

/// Whether an effect document shows TEXT: the kinetic engine, or the text
/// texture on any engine (`input0: "text"`) — read from its text, the same
/// facts `VjFxView::shows_text` gets from the parsed document.
pub fn source_shows_text(source: &str) -> bool {
    let word = |key: &str| {
        doc_field(source, key)
            .map(|v| v.split(|c: char| c == '"' || c.is_whitespace()).next().unwrap_or_default().to_string())
    };
    word("engine").as_deref() == Some("kinetic") || word("input0").as_deref() == Some("text")
}

/// A bundled KINETIC TEXT preset (the kinetic engine, or `input0: "text"`).
pub fn is_text_preset(name: &str) -> bool {
    static TEXT: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    TEXT.get_or_init(|| {
        bundled_presets()
            .iter()
            .filter(|(_, source)| source_shows_text(source))
            .map(|(name, _)| *name)
            .collect()
    })
    .contains(name)
}

/// A text document's words request as its text writes it: `text_source`,
/// `rss` and `text_file` — what a console's source picker starts from when
/// the document is cued; the pick policy and the rest keep their defaults.
/// `None` for a document that shows no text.
pub fn source_text_request(source: &str) -> Option<super::text_feed::TextRequest> {
    if !source_shows_text(source) {
        return None;
    }
    let named = |key: &str| doc_field(source, key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let mut req = super::text_feed::TextRequest::default();
    if let Some(text_source) = named("text_source") {
        req.source = text_source;
    }
    req.rss_url = named("rss");
    req.file_path = named("text_file");
    Some(req)
}

/// Whether an effect document takes a gradient wipe (`wipe_input: 1`): a
/// console shows its wipe row, a drop target and a picker, while it runs.
pub fn source_wipe_input(source: &str) -> bool {
    doc_field(source, "wipe_input").is_some_and(|v| !v.is_empty() && v != "0" && v != "false")
}

/// Whether an effect document reads a gradient wipe a console may choose for
/// it: `wipe_input: 1` (a `grid` draw's `wipe_tex`, Grid Shift) or a `wipe:`
/// line, whatever wipe it names (a time ring's `wipe_at`, 723 Time Wipe).
/// The console's wipe row shows while one runs.
pub fn source_reads_wipe(source: &str) -> bool {
    source_wipe_input(source) || doc_field(source, "wipe").is_some()
}


/// `name:` from the document (first occurrence), else the file stem.
fn title_of(source: &str, fallback: &str) -> String {
    for line in source.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("name:") {
            let v = rest.trim().trim_matches('"');
            if !v.is_empty() {
                return v.to_string();
            }
        }
    }
    fallback.to_string()
}

/// The document's leading comment block, stripped of `//`.
#[cfg(test)]
fn description_of(source: &str) -> String {
    let mut out = String::new();
    for line in source.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("//") {
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(rest.trim());
        } else if !t.is_empty() {
            break;
        }
        if out.len() > 300 {
            break;
        }
    }
    out
}

/// THE PLACEHOLDER ART ITSELF, at any size, as opaque BGRA words.
///
/// This is what a seeded preset publishes as its thumbnail — AND what the
/// grid paints for a preset it has not heard back about yet. The VJ boots
/// with the whole compiled-in library on screen by generating this locally
/// for every bundled name, so a fresh store shows a COMPLETE grid in the
/// first frame instead of trickling tiles in as publishes land. Because
/// both paths run the same weave, the moment the real row arrives the
/// picture does not change: the animated bake is the only thing that ever
/// visibly replaces it.
pub fn placeholder_bgra(name: &str, w: usize, h: usize) -> Vec<u32> {
    let mut hash: u32 = 2166136261;
    for b in name.bytes() {
        hash ^= b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    let hue = (hash % 360) as f32 / 360.0;
    let hue2 = (hue + 0.33).fract();
    let mut bgra = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let u = x as f32 / w as f32;
            let v = y as f32 / h as f32;
            let t = (u * 0.7 + v * 0.3 + ((u * 9.0).sin() * 0.03)).fract();
            let hh = hue + (hue2 - hue) * t;
            let band = 1.0 - ((u + v - 1.0).abs() * 2.5).min(1.0);
            let (r, g, b) = hsv(hh, 0.75, 0.28 + 0.62 * band);
            bgra[y * w + x] = 0xff00_0000
                | (((r * 255.0) as u32) << 16)
                | (((g * 255.0) as u32) << 8)
                | ((b * 255.0) as u32);
        }
    }
    bgra
}

/// The display name a bundled preset seeds under — its `name:` line, or the
/// file stem. The grid's prefill labels its tiles with exactly this, so a
/// prefab tile carries the same title the catalog row will.
pub fn preset_title(name: &str, source: &str) -> String {
    title_of(source, name)
}

fn hsv(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = (h.fract() + 1.0).fract() * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i as u32 % 6 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_preset_has_a_name_line_and_parses_metadata() {
        let presets = bundled_presets();
        assert!(presets.len() >= 60, "the library shrank to {}", presets.len());
        for (name, source) in presets {
            assert!(!source.is_empty());
            let title = title_of(source, name);
            assert!(!title.is_empty());
            let desc = description_of(source);
            assert!(!desc.is_empty(), "{name} has no leading comment block");
        }
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    use super::super::doc;

    /// THE CATEGORY LAW: every bundled effect that is not a transition says
    /// in its own document what it does to the picture, so a forked file
    /// keeps its chip; a transition says nothing (it has its own lane).
    #[cfg(feature = "catalog")]
    #[test]
    fn every_bundled_effect_declares_its_category() {
        let mut undeclared = Vec::new();
        for (name, source) in bundled_presets() {
            let declared = effect_doc::declared_category(source);
            if is_transition_preset(name) {
                assert_eq!(declared, None, "{name} is a transition and declares a category");
            } else if declared.is_none() {
                undeclared.push(*name);
            }
        }
        assert!(undeclared.is_empty(), "these effects declare no category: {undeclared:?}");
        // The audio visualizers run on the screen engine and still draw
        // their own picture.
        for name in ["260_spectrum_bar_field", "266_spectro_kaleido", "271_scope_horizon"] {
            assert_eq!(preset_category(name), Some(EffectCategory::Generative), "{name}");
        }
        assert_eq!(preset_category("164_stretch"), Some(EffectCategory::Transform));
        assert_eq!(preset_category("01_fireworks"), Some(EffectCategory::Generative));
        assert_eq!(preset_category("101_trans_dissolve"), None);
    }

    /// THE TEXT LAW: every kinetic text preset (the text engine, or the
    /// text texture on any engine) is in the 313..=499 block, keeps its
    /// category, and nothing else shows text.
    #[cfg(feature = "catalog")]
    #[test]
    fn every_text_preset_is_in_the_text_block_and_no_other_is() {
        let mut text = Vec::new();
        for (name, source) in bundled_presets() {
            let shows = source_shows_text(source);
            assert_eq!(is_text_preset(name), shows, "{name}");
            if shows {
                text.push(*name);
                assert!(!is_transition_preset(name), "{name}: a text effect is not a transition");
                // It keeps its category: where a click sends it.
                assert!(preset_category(name).is_some(), "{name}");
            }
        }
        // The kinetic text library is the 313..=499 block, whole (313..=410
        // the first library, 411 on the title moves and designs after it).
        let number = |name: &str| name.split('_').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
        assert!(text.len() >= 60, "the text library shrank to {}", text.len());
        for name in &text {
            assert!((313..=499).contains(&number(name)), "{name} shows text outside the block");
        }
        for (name, _) in bundled_presets() {
            if (313..=499).contains(&number(name)) {
                assert!(is_text_preset(name), "{name} is in the text block but shows no text");
            }
        }
        assert!(is_text_preset("314_text_tunnel"));
        assert_eq!(preset_category("375_glass_slab"), Some(EffectCategory::Transform));
        assert!(is_text_preset("375_glass_slab"));
        assert!(!is_text_preset("01_fireworks"));
    }

    #[test]
    fn the_text_scanner_reads_the_declaration_not_the_prose() {
        assert!(source_shows_text("{\n    engine: \"kinetic\"\n}"));
        assert!(!source_shows_text("{\n    engine: \"text\"\n}"), "the text engine is gone");
        assert!(source_shows_text("{\n    engine: \"screen\"\n    input0: \"text\"\n}"));
        assert!(source_shows_text("{ engine: \"kinetic\", size: 2 }"), "the compact form");
        assert!(!source_shows_text("// Pattern: `input0: \"text\"` makes any engine a text carrier.\n{\n    engine: \"screen\"\n}"));
        assert!(!source_shows_text("{\n    engine: \"particles\"\n    xinput0: \"text\"\n}"));
        assert!(!source_shows_text("{\n    engine: \"texture\"\n}"));
    }

    #[test]
    fn a_text_documents_own_request_is_read_from_its_text() {
        let req = |name: &str| source_text_request(resolve_preset(name).unwrap().1);
        assert_eq!(req("314_text_tunnel").map(|r| r.source), Some("lyrics".to_string()));
        let rss = req("347_rss_ticker").unwrap();
        assert_eq!((rss.source.as_str(), rss.rss_url.as_deref()), ("rss", Some("https://example.com/news/rss.xml")));
        let file = req("349_book_lines").unwrap();
        assert_eq!((file.source.as_str(), file.file_path.as_deref()), ("file", Some("resources/text/book.txt")));
        assert_eq!(file.rss_url, None);
        assert!(req("01_fireworks").is_none(), "no text, no request");
        // No text_source: the document's own text.
        assert_eq!(source_text_request("{\n    engine: \"kinetic\"\n}").map(|r| r.source), Some("literal".to_string()));
    }

    /// `wipe_input:` is how a document says a console should show a wipe row.
    #[test]
    fn a_document_declares_a_wipe_input() {
        assert!(source_wipe_input("{ name: \"x\"\n    wipe_input: 1\n}"));
        assert!(!source_wipe_input("{ name: \"x\" }"));
        assert!(!source_wipe_input("{ name: \"x\" wipe_input: 0 }"));
        assert!(!source_wipe_input("{ name: \"x\",\n    wipe_input: 0\n}"), "0 is no wipe input");
        // The key must open its line (or follow a `{` or `,`): prose in a comment does not count.
        assert!(!source_wipe_input("// wipe_input: 1\n{ name: \"x\" }"));
        let (_, grid) = resolve_preset("191_grid_shift").expect("bundled");
        assert!(source_wipe_input(grid));
        let (_, other) = resolve_preset("190_endless_frame").expect("bundled");
        assert!(!source_wipe_input(other));
    }

    /// A document reads a wipe with `wipe_input: 1` or a `wipe:` line (an
    /// empty name too: the host may choose one); prose about `wipe:` in a
    /// comment and `wipe_input: 0` alone do not count.
    #[test]
    fn a_document_reads_a_wipe_by_its_input_or_its_wipe_line() {
        assert!(source_reads_wipe("{ name: \"x\"\n    wipe_input: 1\n}"));
        assert!(source_reads_wipe("{ name: \"x\"\n    wipe: \"\"\n}"));
        assert!(source_reads_wipe("{ name: \"x\", wipe: \"polka\" }"));
        assert!(!source_reads_wipe("{ name: \"x\" wipe_input: 0 }"));
        assert!(!source_reads_wipe("// the document's `wipe:` line\n// wipe: \"polka\"\n{ name: \"x\" }"));
        for (stem, reads) in [("191_grid_shift", true), ("723_time_wipe", true), ("720_time_sweep", false), ("722_time_melt", false), ("190_endless_frame", false)] {
            let (_, source) = resolve_preset(stem).expect("bundled");
            assert_eq!(source_reads_wipe(source), reads, "{stem}");
        }
    }

    /// THE DOC-CARRIES-ITS-SHADER LAW (CONTRACT.md).
    ///
    /// A preset is a COMPLETE, FORKABLE UNIT: the pixel math it runs is in
    /// the file, not hidden in a Rust engine, so an AI (or a person)
    /// rewriting `42_whatever.splash` can make a genuinely new look instead
    /// of only re-tuning parameters. This test pins that every shipped
    /// preset carries a `shader:` block that SUBCLASSES its engine's draw
    /// shader — the one structural mistake (a plain `{...}` object) is
    /// rejected at parse and would leave the doc silently running the
    /// engine default.
    ///
    /// The `screen` family is the documented exception: it draws no scene
    /// pass at all (input0 goes straight into the stage chain), so it has
    /// no pixel stage to carry. Remove it from here the day it grows one.
    /// A `kinetic` document carries its kit's name, and the kit its shader.
    #[test]
    fn every_bundled_preset_carries_its_own_shader() {
        let mut without = Vec::new();
        let mut screens = 0;
        for (name, source) in bundled_presets() {
            let engine = source
                .lines()
                .find_map(|l| l.trim().strip_prefix("engine: \""))
                .and_then(|l| l.split('"').next())
                .unwrap_or("");
            if engine == "screen" {
                screens += 1;
                continue;
            }
            // A kinetic document's pixel math is its kit's (it names one).
            if engine == "kinetic" && source.contains("kit: \"") {
                continue;
            }
            let has = source
                .lines()
                .any(|l| l.trim_start().starts_with("shader: draw.DrawVjFx"));
            if !has {
                without.push(*name);
            }
        }
        assert!(
            without.is_empty(),
            "these presets have no inline shader — every preset must carry \
             the pixel math it runs (see CONTRACT.md, \"A doc carries its \
             shader\"): {without:?}"
        );
        assert!(screens > 0, "the screen family vanished — update this test");
    }

    /// THE BOUNDED-CLOCK TRIPWIRE (CONTRACT.md, "a look must be a BOUNDED
    /// function of `time` and `beat`").
    ///
    /// `self.time_beat.y` is the BEAT COUNT — the host's song clock, which
    /// on a deck is already in the thousands when the effect is cued and
    /// grows all night. Every use of it has to be bounded at the point it
    /// steers something (`fract`, a `sin`/`cos` phase, a clamp); a raw
    /// monotone term walks the look off the screen. 86_fractal_descent
    /// shipped `angle = 0.52 + beat * 0.010`, which is a lovely fold for
    /// the two seconds a gallery capture ever runs and a BLACK FRAME on
    /// the deck, and that is what this list exists to stop repeating.
    ///
    /// BOUNDING THE OUTPUT IS ONLY HALF OF IT. `fract(uv + time * k)` is
    /// bounded and still wrong: the huge term is formed FIRST, so the uv
    /// it is added to loses every bit the exponent has moved past, and the
    /// picture bands and shimmers hours in even though nothing ever left
    /// 0..1. Wrap the CLOCK TERM at the consuming expression's own period
    /// before it meets anything spatial — `fract(uv + fract(time * k))`,
    /// `modf(time * k, period)` — which is the same phase, taken on a
    /// small number. A dial multiplied straight into the raw beat count is
    /// the same bug wearing a knob (158_pixel_walls shipped that way).
    ///
    /// Sound analysis of "is this use bounded?" needs dataflow we do not
    /// have here, so this is a REVIEW GATE, not a checker: a preset that
    /// reaches for the beat count must be named here, and naming it means
    /// someone looked. If this test fails, do not just add the file —
    /// grab it at t = 0 / 60 / 600 / 3600 s first:
    ///   `VJFX_ONLY=<name> VJFX_CAPTURE=600@1.0 VJFX_SWEEP=/tmp/x \
    ///    ./target/release/examples/effect_gallery`
    #[test]
    fn every_beat_count_use_is_reviewed() {
        // name -> why the unbounded beat count is safe in that preset.
        const REVIEWED: &[(&str, &str)] = &[
            ("189_vortex", "fract()-wrapped term into the zigzag ramp"),
            ("184_mirror_rotate_a", "floor()-quantised beat slot folded modf(.., steps) into the snap angle"),
            ("15_acid_bloom", "sine phase — the term only ever enters sin()"),
            // The 2026-08-23 batch, swept at t = 0/600/3600 via the gallery
            // capture — no flat/black frames, means 30-163, sd 48-62.
            ("158_pixel_walls", "modf(beat*rate, 8) — one wrapped cosine period"),
            ("162_pixel_jitter", "floor()-quantised hash seed"),
            ("163_pixel_hop", "floor()-quantised hop seed"),
            ("181_shuffle_h", "floor()-quantised per-strip shuffle seed"),
            ("182_grid_splice", "modf(beat, 7976) into floor()-quantised group and tick; hash seeds wrapped at 997"),
            ("187_wave", "sine phase on the displacement"),
            ("196_rays", "slow sine phase on the ray origin"),
            ("197_petal_fold", "modf() into the sector fold — one wrapped sector"),
            ("198_disc", "modf(.., 1) into the annulus angle — one wrapped turn"),
            ("200_maze", "beat-quantised maze re-roll via fract()"),
            ("205_strobe", "floor()-quantised gate hash + pulse envelope"),
            // The 2026-09-24 designer round + critic redesign: read line by
            // line — every use is floor()/fract()/modf()-wrapped or a sine phase.
            ("261_radial_spectrum_bloom", "floor()-quantised 8-beat palette step into fract()"),
            ("278_geo_jewels", "floor/fract bar index + fract()-wrapped zoom step + sine idle"),
            ("279_geo_kifs", "floor/fract 8-beat cut index + fract()-wrapped spin + sine idle"),
            ("281_geo_moire", "floor/fract bar index + floor()-quantised step phase"),
            ("284_demo_copper_cracktro", "fract(floor(beat)/8) chase index"),
            ("287_demo_tunnel", "fract()-wrapped scroll (x16 period)"),
            ("290_beat_colonnade", "fract/floor split of the beat for the hit column"),
            ("299_glow_garden", "fract(beat) phase into a sine bead"),
            ("302_flow_spectral_currents", "modf(beat, 4) into a sine idle"),
            ("304_flow_starling_tide", "modf(beat, 4) into a sine idle"),
            ("306_flow_transient_forge", "fract(beat - birth beat) idle blink"),
            ("307_light_afterglow", "floor bar/phrase indices hashed into fract()/sin()"),
            ("308_light_blinder_wall", "modf(beat*rate, 32) chase + floor/fract bar"),
            ("312_light_neon_tubes", "floor/fract beat + bar index"),
            // Kinetic text, 2026-09-26.
            // Kinetic text library, 2026-09-26: grabbed at t = 601 s and 3601 s.
            // The time effects, 2026-10-08: read line by line.
            ("722_time_melt", "floor()-quantised beat slot folded modf(.., 16) into the per-tile hash seed"),
            ("191_grid_shift", "modf(beat, 7936) first (64 x 124: a multiple of every band period 8/n and of the glide's 64 beats), then floor-folded into a band's age"),
        ];
        let mut unreviewed = Vec::new();
        for (name, source) in bundled_presets() {
            if !source.contains("time_beat.y") {
                continue;
            }
            if !REVIEWED.iter().any(|(n, _)| n == name) {
                unreviewed.push(*name);
            }
        }
        assert!(
            unreviewed.is_empty(),
            "these presets steer their look with the raw BEAT COUNT and are \
             not in the reviewed list: {unreviewed:?} — see CONTRACT.md \
             \"a look must be a BOUNDED function of time and beat\", verify \
             the preset still renders at t = 600 s, then add it here"
        );
        for (name, _) in REVIEWED {
            assert!(
                bundled_presets()
                    .iter()
                    .any(|(n, s)| n == name && s.contains("time_beat.y")),
                "{name} no longer uses the beat count — drop it from the \
                 reviewed list"
            );
        }
    }

    /// THE VECTOR-CLAMP TRIPWIRE.
    ///
    /// `clamp(v, 0.0, 1.0)` on a vector is legal GLSL and is NOT legal here:
    /// the shader compiler wants all three arguments the same type, and a
    /// mismatched one takes the WHOLE draw shader down —
    /// "draw shader 'DrawVjFxDuo' failed to compile and will NOT be drawn".
    /// Four transition presets shipped that way, and because a family shares
    /// one shader, those four killed the shader for every transition
    /// document: seventy tiles baked BLACK. It costs nothing to check, and
    /// the failure it catches is silent until someone looks at a thumbnail.
    #[test]
    fn no_preset_clamps_a_vector_between_scalars() {
        let mut bad = Vec::new();
        for (name, source) in bundled_presets() {
            for (n, line) in source.lines().enumerate() {
                let Some(at) = line.find("clamp(") else { continue };
                let rest = &line[at + "clamp(".len()..];
                // The first argument, up to the top-level comma.
                let mut depth = 0i32;
                let mut first = "";
                for (i, c) in rest.char_indices() {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        ',' if depth == 0 => {
                            first = &rest[..i];
                            break;
                        }
                        _ => {}
                    }
                }
                // `dot`/`length`/`distance` REDUCE a vector to a scalar, so
                // what is inside them says nothing about the clamp's type.
                let reduced = strip_reducers(first);
                let vectorish = reduced.contains(".xyz")
                    || reduced.contains(".xy ")
                    || reduced.contains("vec2(")
                    || reduced.contains("vec3(")
                    || reduced.contains("vec4(");
                // Scalar bounds look like `, 0.0, 1.0)` — no vec in them.
                let bounds = &rest[first.len()..];
                let scalar_bounds = !bounds.contains("vec");
                if vectorish && scalar_bounds {
                    bad.push(format!("{name}:{}", n + 1));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "these presets clamp a VECTOR between scalars, which fails the \
             shader compiler and takes the whole family's draw shader with \
             it — spell the bounds as vectors \
             (`clamp(v, vec3(0.0, 0.0, 0.0), vec3(1.0, 1.0, 1.0))`): {bad:?}"
        );
    }

    /// Blank out every `dot(…)` / `length(…)` / `distance(…)` span: those
    /// return a scalar whatever went in, so their contents must not make an
    /// expression look vector-typed.
    fn strip_reducers(expr: &str) -> String {
        let mut out = String::with_capacity(expr.len());
        let bytes = expr.as_bytes();
        let mut i = 0usize;
        'outer: while i < bytes.len() {
            for name in ["dot(", "length(", "distance("] {
                if expr[i..].starts_with(name) {
                    let mut depth = 0i32;
                    let mut j = i + name.len() - 1;
                    while j < bytes.len() {
                        match bytes[j] {
                            b'(' => depth += 1,
                            b')' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    out.push('0');
                    i = (j + 1).min(bytes.len());
                    continue 'outer;
                }
            }
            out.push(expr[i..].chars().next().unwrap());
            i += expr[i..].chars().next().unwrap().len_utf8();
        }
        out
    }

    /// THE BEAT-EDGE TRIPWIRE.
    ///
    /// `if fx.phase < fx.dt * 2.0` reads as "the beat just landed" and is a
    /// SINGLE-FRAME RACE: on a fixed-step clock whose per-frame phase step
    /// equals the window — the thumbnail bake runs 30fps at 120bpm, which
    /// is exactly `dt * 2` of phase per frame — the sampling can align so
    /// no frame ever lands inside it, and an emitters doc whose only light
    /// is that spawn bakes BLACK (54_beat_salvo did, nondeterministically,
    /// depending on the lane clock's float drift). The robust idiom is a
    /// floored window plus a per-beat `slot` so the extra frame a wider
    /// window sometimes catches REPLACES the spawn instead of doubling it:
    ///     if fx.phase < max(fx.dt * 2.0, 0.075) { ... slot: base + modf(floor(fx.beat), k) ... }
    #[test]
    fn no_frame_tick_gates_a_spawn_on_a_single_frame_phase_window() {
        let mut bad = Vec::new();
        for (name, source) in bundled_presets() {
            for (i, line) in source.lines().enumerate() {
                let flat: String = line.split_whitespace().collect::<Vec<_>>().join(" ");
                if flat.replace(' ', "").contains("fx.phase<fx.dt") {
                    bad.push(format!("{name}:{}", i + 1));
                }
            }
        }
        assert!(
            bad.is_empty(),
            "these frame ticks gate a spawn on the raced single-frame \
             window `fx.phase < fx.dt * …` — use the floored window + \
             per-beat slot idiom (see this test's doc comment): {bad:?}"
        );
    }

    /// THE DIAL LAW: every bundled effect and every kit declares four to ten
    /// dials, in order. Documents not yet authored are listed in PENDING_DIALS;
    /// an authoring batch removes its stems, and the list reaches empty. The
    /// list only shrinks: a pending stem that already declares four to ten
    /// dials fails until it is dropped. A document is counted by the dials
    /// the view gives it: its own `dials:` list, else, on the kinetic
    /// engine, its kit's list as the host reads it (doc.rs, kinetic_host.rs
    /// `KineticSpec::read`). No other document inherits a list here.
    #[test]
    fn every_bundled_effect_declares_four_to_ten_dials() {
        const PENDING_DIALS: &[&str] = &[
        "565_trans_stereo_viewer",
    ];
        let mut cx = doc::test_cx();
        // (its dial count, the most its law allows: a kinetic kit's list
        // KIT_MAX_DIALS)
        let mut given = |name: &str, source: &str| -> (usize, usize) {
            if let Some(own) = doc::dials_from_text(source) {
                return (own.len(), doc::MAX_DIALS);
            }
            match cx.with_vm(|vm| doc::EffectDoc::parse(vm, name, source)) {
                Ok(d) if matches!(d.engine, super::super::engines::Engine::Kinetic(_)) => (d.dials.len(), doc::KIT_MAX_DIALS),
                Ok(_) => (0, doc::MAX_DIALS),
                Err(e) => panic!("{name} does not load: {e}"),
            }
        };
        let (mut bad, mut done) = (Vec::new(), Vec::new());
        for (name, source) in bundled_presets() {
            let (n, max) = given(name, source);
            let lawful = (doc::MIN_DIALS..=max).contains(&n);
            if !PENDING_DIALS.contains(&name) {
                if !lawful { bad.push(format!("{name}: {n}")); }
            } else if lawful {
                done.push(format!("{name} is pending but already declares {n} dials: drop it from PENDING_DIALS"));
            }
        }
        assert!(bad.is_empty(), "outside the dial law (4..10, a kinetic kit 4..16): {bad:?}");
        assert!(done.is_empty(), "{}", done.join("; "));
        for name in PENDING_DIALS {
            assert!(bundled_presets().iter().any(|(n, _)| n == name), "{name} is pending but not bundled: drop it from PENDING_DIALS");
        }
    }

    /// THE DIAL LAW, for kits: every engine kit that declares dials
    /// (`stage/resources/effects/kits/*.splash` with a `dials:` line, read
    /// as a document's are) and every kinetic kit
    /// (`engine/resources/kits/kinetic/*.splash`, read through
    /// `makepad_kinetic_type_live::kit::load` as `KineticSpec::read` reads it,
    /// its held dials counted too: [`kinetic_kit_dials`]) declares four to
    /// ten dials. Kits not yet authored are listed by stem
    /// in PENDING_KIT_DIALS; an authoring batch removes its stems, and a
    /// pending stem that already declares four to ten fails until it is
    /// dropped. Every kit is read, pending or not.
    #[test]
    fn every_kit_declares_four_to_ten_dials() {
        const PENDING_KIT_DIALS: &[&str] = &[
            // engine kits, stage/resources/effects/kits
            // kinetic kits, engine/resources/kits/kinetic
            "text_picture",
            // 411-473 under the law: three dials (433: twelve, the last two held)
        ];
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources/effects/kits");
        let mut engine_kits = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|x| x != "splash") { continue; }
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            if text.lines().any(|l| l.trim_start().starts_with("dials:")) {
                engine_kits.push((path.file_stem().unwrap().to_string_lossy().to_string(), text));
            }
        }
        assert!(engine_kits.len() >= 20, "the engine kits with dials shrank to {}", engine_kits.len());
        // (where, stem, its dial count or why it could not be read)
        let mut counts: Vec<(&str, String, Result<usize, String>)> = Vec::new();
        for (stem, text) in &engine_kits {
            counts.push(("kits", stem.clone(), Ok(doc::dials_from_text(text).map(|d| d.len()).unwrap_or(0))));
        }
        let kinetic = makepad_kinetic_kits::kits();
        assert!(kinetic.len() >= 85, "the kinetic kits shrank to {}", kinetic.len());
        let mut cx = doc::test_cx();
        for (stem, source) in kinetic {
            let n = kinetic_kit_dials(&mut cx, stem, source);
            counts.push(("kinetic", stem.to_string(), n));
        }
        let (mut bad, mut done) = (Vec::new(), Vec::new());
        for (place, stem, count) in &counts {
            let pending = PENDING_KIT_DIALS.contains(&stem.as_str());
            // An engine kit keeps to ten, a kinetic kit to sixteen.
            let max = if *place == "kinetic" { doc::KIT_MAX_DIALS } else { doc::MAX_DIALS };
            match count {
                Err(e) => bad.push(format!("{place}/{stem}: does not load: {e}")),
                Ok(n) if (doc::MIN_DIALS..=max).contains(n) => {
                    if pending { done.push(format!("{stem} is pending but already declares {n} dials: drop it from PENDING_KIT_DIALS")); }
                }
                Ok(n) => {
                    if !pending { bad.push(format!("{place}/{stem}: {n}")); }
                }
            }
        }
        assert!(bad.is_empty(), "outside the dial law (4..10, a kinetic kit 4..16): {bad:?}");
        assert!(done.is_empty(), "{}", done.join("; "));
        for name in PENDING_KIT_DIALS {
            let known = counts.iter().any(|(_, stem, _)| stem == name);
            assert!(known, "{name} is pending but no kit by that stem declares dials: drop it from PENDING_KIT_DIALS");
        }
    }

    /// A kinetic kit's dials as the kit law counts them: every dial it
    /// declares. `kit::load` keeps the first sixteen as the kit's dials and
    /// holds any past the sixteenth at its default (`KitValues::held`), so
    /// the held ones count too: a kit that declares more than sixteen is
    /// outside the law however it loads.
    fn kinetic_kit_dials(cx: &mut makepad_widgets::Cx, stem: &str, source: &str) -> Result<usize, String> {
        cx.with_vm(|vm| makepad_kinetic_type_live::kit::load(vm, source, &format!("kinetic/{stem}")).map(|kit| kit.values.dials.len() + kit.values.held.len()))
    }

    /// The kit law sees held dials: a kinetic kit declaring eighteen loads
    /// with sixteen dials and two held and counts eighteen (outside four to
    /// sixteen); sixteen and three count as declared.
    #[test]
    fn the_kit_law_counts_a_kinetic_kits_held_dials() {
        let kit = |n: usize| format!("Kinetic{{\n  dials: {{{}}}\n}}\n", (1..=n).map(|k| format!("d{k}_amt: 0.5")).collect::<Vec<_>>().join(" "));
        let mut cx = doc::test_cx();
        let eighteen = kit(18);
        let loaded = cx.with_vm(|vm| makepad_kinetic_type_live::kit::load(vm, &eighteen, "kinetic/eighteen_dials").map(|k| (k.values.dials.len(), k.values.held.len())));
        assert_eq!(loaded, Ok((16, 2)), "kit::load keeps sixteen dials and holds the seventeenth and eighteenth");
        assert_eq!(kinetic_kit_dials(&mut cx, "eighteen_dials", &eighteen), Ok(18));
        assert!(!(doc::MIN_DIALS..=doc::KIT_MAX_DIALS).contains(&18));
        assert_eq!(kinetic_kit_dials(&mut cx, "sixteen_dials", &kit(16)), Ok(16));
        assert_eq!(kinetic_kit_dials(&mut cx, "three_dials", &kit(3)), Ok(3));
    }

    /// A host that knows an effect by the name its node runs (a stem) or
    /// by the title its tile shows (the `name:` line) finds the same
    /// bundled document; the stem is asked first.
    #[test]
    fn bundled_source_finds_a_document_by_stem_then_by_name_line() {
        let (_, twirl) = resolve_preset("189_vortex").expect("189_vortex is bundled");
        assert_eq!(bundled_source("189_vortex"), Some(twirl));
        assert_eq!(bundled_source("Twirl"), Some(twirl), "189_vortex's name line is Twirl");
        assert_eq!(bundled_source("no_such_effect"), None);
        assert_eq!(bundled_source(""), None);
        // Every bundled document is found by its own stem, never by a
        // title another document shares with it.
        for (stem, source) in bundled_presets() {
            assert_eq!(bundled_source(stem), Some(*source), "{stem}");
        }
    }

    #[test]
    fn transition_set_names_only_registered_presets() {
        for name in TRANSITION_PRESETS {
            assert!(
                bundled_presets().iter().any(|(n, _)| n == name),
                "transition preset {name} is not in the bundled registry"
            );
        }
    }
}
