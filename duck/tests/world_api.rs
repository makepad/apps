//! The room's map as another crate uses it: every type that it needs has a name there.
use makepad_app_duck::world::entities::{label_of, Label};
use makepad_app_duck::world::hub_client::Shot;
use makepad_app_duck::world::tools::WorldTools;
use makepad_app_duck::world::{Beam, Order, Sensed, WorldConfig, WorldEngine};
use makepad_app_duck::{Act, CameraFrame, DuckSnapshot, DuckSource, Now, Picture, Reply, ShortStr, SkillRequest, TOF_ZONES};
use std::sync::Arc;

#[test]
fn the_room_is_mapped_and_asked_about_from_outside() {
    let duck = DuckSnapshot::new(DuckSource::Sim);
    let mut engine = WorldEngine::new(WorldConfig::default());
    engine.order(Order::StartOver);
    let sensed = Sensed::of(&duck, 1, 0.);
    let _: &[Beam; TOF_ZONES] = &sensed.beams;
    engine.sense(&sensed);
    let frame = CameraFrame { width: 32, height: 18, rgb: vec![9; 32 * 18 * 3] };
    let picture = Picture { width: 32, height: 18, rgba: vec![9; 32 * 18 * 4] };
    for shot in [Shot::of_frame(sensed, 52., frame), Shot::of_picture(sensed, 52., &picture)] {
        engine.see(Arc::new(shot.unwrap()));
    }
    let mut jobs = Vec::new();
    let skill: Option<SkillRequest> = engine.tick(0., &mut jobs).skill;
    assert!(skill.is_none() && jobs.len() == 1);
    let ball: ShortStr<24> = label_of("the ball");
    assert_eq!(ball, Label::of("ball"));
    let now = Now { at: 0., duck: &duck, stopped: true, paused: false, hands: false, sees: true, mute: None, docked: false };
    let (mut orders, mut acts): (Vec<Order>, Vec<Act>) = Default::default();
    let refused: Option<Reply> = WorldTools::default().call("scan_surroundings", &[], &now, &engine.snapshot(), &mut orders, &mut acts);
    assert!(refused.is_some_and(|(why, is_error)| is_error && why.contains("operator E-STOP is active")) && orders.is_empty() && acts.is_empty());
}
