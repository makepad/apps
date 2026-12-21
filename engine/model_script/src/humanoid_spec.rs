//! Splash values and trusted host inputs for the model worker's humanoid operation.
#![forbid(unsafe_code)]

use crate::reader::{Reader, V};
use crate::ModelHost;
use makepad_model::character::SpecTree;
use makepad_model::humanoid::HumanoidSpec;
use makepad_script::{ScriptValue, ScriptVm};

thread_local! {
    static PRESETS: Vec<(String, V)> = crate::character_spec::load_presets(
        "humanoid_presets.splash", include_str!("humanoid_presets.splash"),
    );
}

pub fn preset_names() -> Vec<String> { PRESETS.with(|p| p.iter().map(|(n, _)| n.clone()).collect()) }

fn preset(name: &str) -> Option<V> { PRESETS.with(|p| p.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())) }

pub fn preset_spec(name: &str) -> Result<HumanoidSpec, String> {
    HumanoidSpec::read(&V::Str(name.into()), &preset)
}

pub fn read(vm: &mut ScriptVm, value: ScriptValue) -> Result<HumanoidSpec, String> {
    let v = Reader::new(vm, Vec::new()).read(value);
    if v.get("mhr_path").is_some() {
        return Err("only the host can select a local Momentum archive".into());
    }
    HumanoidSpec::read(&v, &preset)
}

pub(crate) fn use_archive(host: &dyn ModelHost, spec: &mut HumanoidSpec) {
    spec.mhr_archive = host.humanoid_archive().cloned();
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_model::humanoid::HumanoidLod;
    use makepad_model::{build_program, Limits, ProgramOp};
    use makepad_render::{asset_morph::AssetMorph, skin::SkinnedModel};

    fn check_design(name: &str, lod: HumanoidLod) {
        let mut spec = preset_spec(name).unwrap();
        spec.lod = lod;
        assert_eq!(spec.name, name);
        assert!(spec.warnings.is_empty(), "{name}: {:?}", spec.warnings);
        let built = build_program(&[ProgramOp::Humanoid(Box::new(spec))], Limits::default(),
            &mut |_| Err("presets are self-contained".into()), None).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        let glb = &built.compiled.glb;
        let skin = SkinnedModel::parse_glb_validated(glb).unwrap();
        assert!(skin.gait_clips().is_some() && skin.joint_node("hand_r").is_some(), "{name}");
        for clip in ["idle", "walk", "walk_back", "run", "sprint", "jump", "stance_reach", "stance_stride",
            "sit", "drive", "wave", "lean", "chat"] {
            assert!(skin.clip_index_exact(clip).is_some(), "{name} lacks {clip}");
        }
        let morph = AssetMorph::parse(glb, true).unwrap().expect("facial expressions");
        assert!(morph.targets >= 7, "{name}");
    }

    // One build per test keeps the cold compilation work independently schedulable.
    macro_rules! designs {
        ($($name:ident),+ $(,)?) => {
            $(#[test] fn $name() { check_design(stringify!($name), HumanoidLod::Game) })+
            #[test] fn all_designs_covered() {
                use makepad_model::humanoid::{BodySpec, FaceSpec, HAIR_STYLES};
                assert_eq!(preset_names(), vec![$(stringify!($name)),+]);
                let designs: Vec<_> = preset_names().iter().map(|name| preset_spec(name).unwrap()).collect();
                for key in BodySpec::CONTROLS {
                    assert!(designs.iter().any(|d| d.body.get(key) != BodySpec::default().get(key)), "{key}");
                }
                for key in FaceSpec::CONTROLS {
                    assert!(designs.iter().any(|d| d.face.get(key) != FaceSpec::default().get(key)), "{key}");
                }
                for style in HAIR_STYLES {
                    assert!(designs.iter().any(|d| d.hair.style == style), "{style}");
                }
            }
        };
    }
    designs!(studio_porcelain, athletic_runner, petite_bob, urban_jacket, tall_sculptor,
        heavy_brawler, cyber_ops, classic_blazer, amsterdam_cyclist, studio_painter,
        gallery_curator, neutral, coastal_driver, record_collector, skatepark, bass_player);

    #[test]
    fn studio_portrait_fits_the_skin_and_morph_loaders() {
        check_design("studio_porcelain", HumanoidLod::Studio);
    }

    #[test]
    fn flat_and_nested_controls_key_the_same_model() {
        let src = r##"
            let game = mod.game
            let designs = game.humanoid_presets()
            game.humanoid_new({preset: designs[0], height: 165, muscle: 9, hair: "curly", eyes: #x405d7b})
            game.humanoid_new({preset: "studio_porcelain", body: {height: 165, muscle: 9},
                hair: {style: "curly"}, eyes: {iris: "#405d7b"}})
            game.humanoid_new({preset: designs[0], height: 165, muscle: 9, hair: "bob", eyes: #x405d7b})
            game.humanoid_new({preset: designs[0], name: "Gallery", muscle: 9})
            game.humanoid_new({preset: designs[0], name: "Gallery", muscle: 45})
        "##;
        let out = crate::headless::evaluate("designs.splash", src).unwrap();
        assert!(out.messages.is_empty(), "{:?}", out.messages);
        let p = &out.programs;
        assert_eq!(p.len(), 5);
        assert_eq!(p[0].alias, p[1].alias);
        assert_eq!(p[0].hash, p[1].hash);
        assert_ne!(p[0].alias, p[2].alias);
        assert_ne!(p[0].hash, p[2].hash);
        assert_eq!(p[3].alias, "gen/mdl/humanoid-gallery");
        assert_eq!(p[3].alias, p[4].alias);
        assert_ne!(p[3].hash, p[4].hash);
    }

    #[test]
    fn long_names_keep_distinct_editable_catalog_aliases() {
        let out = crate::headless::evaluate("names.splash", r#"
            let game = mod.game
            game.humanoid_new({name: "123456789012345678901234567890123456789"})
            game.humanoid_new({name: "Gallery visiting artists winter collection edition one", height: 164})
            game.humanoid_new({name: "Gallery visiting artists winter collection edition two", height: 164})
            game.humanoid_new({name: "Gallery visiting artists winter collection edition one", height: 182})
        "#).unwrap();
        assert!(out.messages.is_empty(), "{:?}", out.messages);
        let p = &out.programs;
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].alias, "gen/mdl/humanoid-123456789012345678901234567890123456789");
        for request in p { assert!(request.alias.rsplit('/').next().unwrap().len() <= 48); }
        assert_ne!(p[1].alias, p[2].alias);
        assert_eq!(p[1].alias, p[3].alias);
        assert_ne!(p[1].hash, p[3].hash);
    }

    #[test]
    fn embedded_humanoid_merges_and_supplies_bind_landmarks() {
        let src = r#"
            use mod.pod.*
            let game = mod.game
            let m = game.model_new("guest", {class: "character"})
            let joints = m.humanoid({preset: "petite_bob", height: 161, body: {muscle: 22},
                face: {jaw_width: -8}, hair: {color: #x392b2c}})
            let cuff = m.sphere({pos: joints.hand_r, radius: 0.045})
            m.bind(cuff, "hand_r")
            m.socket("wrist", {joint: "hand_r"})
            m.socket("earpiece", {joint: "jaw"})
            m.clip("greet", {keys: [{f: 0}, {f: 10, pose: {
                jaw: vec3(7, 0, 0), index_1_r: vec3(10, 0, 0), root: vec3(0, 0.04, 0)
            }}]})
            m.build()
        "#;
        let out = crate::headless::evaluate("guest.splash", src).unwrap();
        assert!(out.messages.is_empty(), "{:?}", out.messages);
        let request = &out.programs[0];
        let ProgramOp::Humanoid(spec) = &request.program[0] else { panic!("expected humanoid") };
        assert_eq!((spec.body.height, spec.body.muscle, spec.face.jaw_width), (161., 22., -8.));
        assert_eq!(spec.hair.style, "bob");
        assert_ne!(spec.hair.color, preset_spec("petite_bob").unwrap().hair.color);
        assert!(matches!(request.program.last(), Some(ProgramOp::BindAll)));
        let rest = crate::rig_rest::rig_rest(&request.program).unwrap();
        assert!(rest.index("jaw").is_some());
        let built = build_program(&request.program, Limits::default(), &mut |_| Err("no imports".into()), None).unwrap();
        let channels = &built.document.clips()["greet"].channels;
        assert_eq!(channels.len(), 3);
        for joint in ["jaw", "index_1_r"] {
            assert!(channels.iter().any(|c| c.joint as usize == rest.index(joint).unwrap()));
        }
        let hips = channels.iter().find(|c| c.joint == 0).unwrap();
        assert!((hips.keys.last().unwrap().value[1] - rest.pos[0][1] as f64 - 0.04).abs() < 1e-6);
        assert!(SkinnedModel::parse_glb_validated(&built.compiled.glb).unwrap().gait_clips().is_some());
    }

    #[test]
    fn filesystem_choice_is_host_only() {
        struct Local(crate::HumanoidArchive);
        impl ModelHost for Local {
            fn log(&self, message: String) { panic!("{message}"); }
            fn humanoid_archive(&self) -> Option<&crate::HumanoidArchive> { Some(&self.0) }
        }
        let errors = crate::headless::evaluate("file.splash",
            r#"let game = mod.game
               let m = game.model_new("file")
               m.humanoid({mhr_path: "my.fmr"})"#).err().unwrap();
        assert!(errors.iter().any(|e| e.contains("only the host")), "{errors:?}");
        let mut spec = preset_spec("neutral").unwrap();
        let key = |spec: &HumanoidSpec| crate::model_verbs::op_key(&ProgramOp::Humanoid(Box::new(spec.clone()))).unwrap();
        let local = key(&spec);
        let host = Local(crate::HumanoidArchive::new("one.fmr".into(), (11, 42)));
        use_archive(&host, &mut spec);
        assert!(spec.has_mhr() && spec.mhr_path.is_none());
        assert_eq!(spec.mhr_archive.as_ref().unwrap().revision(), (11, 42));
        let installed = key(&spec);
        assert_ne!(local, installed);
        spec.mhr_archive = Some(crate::HumanoidArchive::new("two.fmr".into(), (11, 42)));
        assert_eq!(installed, key(&spec));
        spec.mhr_archive = Some(crate::HumanoidArchive::new("two.fmr".into(), (11, 43)));
        assert_ne!(installed, key(&spec));
    }
}
