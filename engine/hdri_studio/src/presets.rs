use crate::{ScrimParams, StudioBackdropParams, StudioLightParams, StudioLightShape, StudioSceneParams};

pub fn preset(name: &str) -> Option<StudioSceneParams> {
    let name = name.trim().replace(['_', '-'], " ");
    name.eq_ignore_ascii_case("Product table").then(product_table)
}

/// The key, overhead diffusion cloth, edge strips, and bounce card of the product table.
pub fn product_table() -> StudioSceneParams {
    let rect = |name: &str, azimuth_deg, elevation_deg, width_deg, height_deg, intensity_ev, kelvin, corner, softness, hotspot| StudioLightParams {
        name: name.to_string(), shape: StudioLightShape::Rect, azimuth_deg, elevation_deg, width_deg, height_deg,
        intensity_ev, kelvin, corner, softness, hotspot, ..Default::default()
    };
    let overhead = StudioLightParams {
        name: "Overhead scrim".to_string(),
        shape: StudioLightShape::Scrim,
        azimuth_deg: 0.0,
        elevation_deg: 70.0,
        width_deg: 100.0,
        height_deg: 70.0,
        intensity_ev: 2.0,
        kelvin: 6000.0,
        scrim: Some(ScrimParams { source_size: 0.6, frame: 0.02 }),
        ..StudioLightParams::default()
    };
    StudioSceneParams {
        seed: 24,
        studio: StudioBackdropParams { top: [0.025; 3], horizon: [0.03; 3], floor: [0.02; 3], horizon_softness: 0.25 },
        lights: vec![
            StudioLightParams { key: true, ..rect("Key", 250.0, 52.0, 45.0, 35.0, 5.2, 5600.0, 0.15, 0.35, 0.2) },
            overhead,
            rect("Strip left", 280.0, 20.0, 8.0, 60.0, 3.0, 6500.0, 0.1, 0.2, 0.0),
            rect("Strip right", 80.0, 20.0, 8.0, 60.0, 3.0, 6500.0, 0.1, 0.2, 0.0),
            rect("Bounce card", 180.0, 5.0, 70.0, 15.0, -0.5, 5500.0, 0.3, 0.8, 0.0),
        ],
        ..Default::default()
    }
}
