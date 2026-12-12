use kalaa_character::{build, CharacterSpec, Model};
use std::path::Path;

fn spec(json: &str) -> CharacterSpec {
    serde_json::from_str(json).unwrap()
}

#[test]
fn builds_a_rigged_character_from_the_code_base() {
    let s = spec(r##"{
        "name": "t", "height": 1.7,
        "body": { "legs": 1.1, "head_size": 1.1, "muscle": 0.5 },
        "hair": { "style": "ponytail" },
        "outfit": [ { "piece": "shirt" }, { "piece": "skirt" }, { "piece": "boots" } ],
        "weapon": { "at": "hand_right" }
    }"##);
    let built = build(&s, Path::new("."), 0.02).unwrap();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let m = &built.model;
    let names: Vec<&str> = m.meshes.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["body", "face", "hair", "outfit", "weapon"]);
    // Height is honoured.
    let top = m.mesh("body").unwrap().positions.iter().map(|p| p.y).fold(0.0f32, f32::max);
    assert!((top - 1.7).abs() < 0.01, "top {top}");
    // Every vertex is skinned with normalized weights to real joints.
    for mesh in &m.meshes {
        for (j, w) in mesh.joints.iter().zip(&mesh.weights) {
            assert!((w.iter().sum::<f32>() - 1.0).abs() < 1e-3);
            assert!(j.iter().all(|&j| (j as usize) < m.joints.len()));
        }
    }
    // Expressions are on the face, with VRM names.
    let face = m.mesh("face").unwrap();
    for e in ["blink", "happy", "aa", "oh"] {
        let t = face.target(e).expect(e);
        assert!(t.positions.iter().any(|d| d.length() > 1e-4), "{e} moves nothing");
    }
    // Every primitive's material exists and resolves without a "base".
    for mesh in &m.meshes {
        for p in &mesh.primitives {
            let mat = m.materials.get(&p.material).unwrap_or_else(|| panic!("no material {}", p.material));
            assert!(mat.get("base").is_none());
        }
    }
}

#[test]
fn glb_round_trips() {
    let built = build(&CharacterSpec::default(), Path::new("."), 0.025).unwrap();
    let bytes = built.model.to_glb();
    let back = Model::from_glb(&bytes).unwrap();
    assert_eq!(back.joints.len(), built.model.joints.len());
    assert_eq!(back.meshes.len(), built.model.meshes.len());
    let face = back.mesh("face").unwrap();
    assert_eq!(face.targets.len(), kalaa_character::face::EXPRESSIONS.len());
    assert_eq!(back.materials.len(), built.model.materials.len());
    let a = built.model.joint_pos("head").unwrap();
    let b = back.joint_pos("head").unwrap();
    assert!((a - b).length() < 1e-5);
}

#[test]
fn makehuman_bases_build() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/bases/makehuman-female.glb");
    let m = Model::load(&base).unwrap();
    assert!(m.joint("leftIndexProximal").is_some(), "fingers come through");
    assert!(m.meshes[0].target("body_bust").is_some());
    let s = spec(r#"{ "base": "makehuman-female.glb", "body": { "waist": -0.5, "bust": 0.3 }, "outfit": [ { "piece": "hakama" } ] }"#);
    let built = build(&s, base.parent().unwrap(), 0.0).unwrap();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn unknown_spec_fields_are_errors() {
    assert!(serde_json::from_str::<CharacterSpec>(r#"{ "hieght": 1.7 }"#).is_err());
}
