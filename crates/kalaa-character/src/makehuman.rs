//! Import MakeHuman's CC0 base body as a Kalaa base: the hm08 mesh, its default skeleton and weights, with
//! MakeHuman's targets mixed for a gender and kept as Kalaa's shape sliders.
//!
//! MakeHuman's assets (mesh, targets, skeleton, weights) are CC0 (`LICENSE.ASSETS.md` in the MakeHuman
//! repository); no MakeHuman code is used. Point [`import`] at a MakeHuman checkout's `makehuman/data`.
//!
//! What the import does:
//! - Keeps the `body` group (helper geometry such as eyeballs, teeth and tights is dropped) and fills the
//!   eye openings, because Kalaa draws anime eyes onto the face.
//! - Mixes the macro targets for the chosen gender (ethnicities averaged) and, by default, an anime face
//!   pass: a smaller nose and lips and a smoothed face front.
//! - Merges the 163-bone MakeHuman skeleton into the VRM humanoid joints (with fingers), summing weights.
//! - Poses the arms into a T-pose and bakes it as the rest pose, scales to metres, puts the feet on y = 0.

use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::model::{Joint, Mesh, Model, ModelError, Target};

#[derive(Clone, Debug)]
pub struct ImportOptions {
    /// 0 female to 1 male.
    pub gender: f32,
    /// MakeHuman's "ideal proportions" amount, 0 to 1.
    pub ideal_proportions: f32,
    /// Smaller nose and lips and a smoothed face, for drawn-on anime features.
    pub anime_face: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self { gender: 0.5, ideal_proportions: 1.0, anime_face: true }
    }
}

/// VRM joint, MakeHuman joint that sets its position, and the MakeHuman bones whose weights it takes.
fn joint_map() -> Vec<(String, Option<String>, String, Vec<String>)> {
    let mut m: Vec<(String, Option<String>, String, Vec<String>)> = Vec::new();
    let s = |x: &str| x.to_string();
    let mut add = |name: &str, parent: Option<&str>, at: &str, bones: &[&str]| {
        m.push((s(name), parent.map(s), s(at), bones.iter().map(|b| s(b)).collect()));
    };
    add("hips", None, "root____head", &["root", "pelvis.L", "pelvis.R"]);
    add("spine", Some("hips"), "spine04____head", &["spine05", "spine04"]);
    add("chest", Some("spine"), "spine02____head", &["spine03", "spine02"]);
    add("upperChest", Some("chest"), "spine01____head", &["spine01", "breast.L", "breast.R"]);
    add("neck", Some("upperChest"), "neck01____head", &["neck01", "neck02", "neck03"]);
    add("head", Some("neck"), "head____head", &["head"]);
    for (side, mh) in [("left", "L"), ("right", "R")] {
        let n = |x: &str| format!("{side}{x}");
        let b = |x: &str| format!("{x}.{mh}");
        let leak = |v: String| -> &'static str { Box::leak(v.into_boxed_str()) };
        add(leak(n("Shoulder")), Some("upperChest"), leak(b("clavicle") + "____head"), &[leak(b("clavicle"))]);
        add(leak(n("UpperArm")), Some(leak(n("Shoulder"))), leak(b("upperarm01") + "____head"), &[leak(b("shoulder01")), leak(b("upperarm01")), leak(b("upperarm02"))]);
        add(leak(n("LowerArm")), Some(leak(n("UpperArm"))), leak(b("lowerarm01") + "____head"), &[leak(b("lowerarm01")), leak(b("lowerarm02"))]);
        add(leak(n("Hand")), Some(leak(n("LowerArm"))), leak(b("wrist") + "____head"), &[leak(b("wrist")), leak(b("metacarpal1")), leak(b("metacarpal2")), leak(b("metacarpal3")), leak(b("metacarpal4"))]);
        let fingers = [("Thumb", 1, ["Metacarpal", "Proximal", "Distal"]), ("Index", 2, ["Proximal", "Intermediate", "Distal"]), ("Middle", 3, ["Proximal", "Intermediate", "Distal"]), ("Ring", 4, ["Proximal", "Intermediate", "Distal"]), ("Little", 5, ["Proximal", "Intermediate", "Distal"])];
        for (fname, fi, segs) in fingers {
            let mut parent = n("Hand");
            for (k, seg) in segs.iter().enumerate() {
                let bone = b(&format!("finger{fi}-{}", k + 1));
                let jn = n(&format!("{fname}{seg}"));
                add(leak(jn.clone()), Some(leak(parent.clone())), leak(format!("{bone}____head")), &[leak(bone)]);
                parent = jn;
            }
        }
        add(leak(n("UpperLeg")), Some("hips"), leak(b("upperleg01") + "____head"), &[leak(b("upperleg01")), leak(b("upperleg02"))]);
        add(leak(n("LowerLeg")), Some(leak(n("UpperLeg"))), leak(b("lowerleg01") + "____head"), &[leak(b("lowerleg01")), leak(b("lowerleg02"))]);
        add(leak(n("Foot")), Some(leak(n("LowerLeg"))), leak(b("foot") + "____head"), &[leak(b("foot"))]);
        let toes: Vec<&str> = (1..=5).flat_map(|t| (1..=3).map(move |s| (t, s))).map(|(t, s)| leak(format!("toe{t}-{s}.{mh}"))).collect();
        add(leak(n("Toes")), Some(leak(n("Foot"))), leak(b("toe3-1") + "____head"), &toes);
    }
    m
}

fn err(path: &Path, e: impl std::fmt::Display) -> ModelError {
    ModelError(format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<String, ModelError> {
    std::fs::read_to_string(path).map_err(|e| err(path, e))
}

type Deltas = HashMap<u32, Vec3>;

fn target(data: &Path, rel: &str) -> Result<Deltas, ModelError> {
    let path = data.join("targets").join(rel);
    let text = read(&path)?;
    let mut out = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let v: Vec<&str> = line.split_whitespace().collect();
        if v.len() < 4 {
            continue;
        }
        let i: u32 = v[0].parse().map_err(|e| err(&path, e))?;
        let f = |s: &str| s.parse::<f32>().map_err(|e| err(&path, e));
        out.insert(i, Vec3::new(f(v[1])?, f(v[2])?, f(v[3])?));
    }
    Ok(out)
}

fn add(pos: &mut [Vec3], d: &Deltas, w: f32) {
    if w == 0.0 {
        return;
    }
    for (&i, &v) in d {
        if let Some(p) = pos.get_mut(i as usize) {
            *p += v * w;
        }
    }
}

/// A slider as a dense delta: (plus - minus) / 2, mixed over genders.
fn slider(data: &Path, n: usize, parts: &[(&str, &str, f32)]) -> Result<Vec<Vec3>, ModelError> {
    let mut out = vec![Vec3::ZERO; n];
    for (plus, minus, w) in parts {
        if *w == 0.0 {
            continue;
        }
        // Some combinations don't exist (male breast sizes): those parts add nothing.
        for (name, sign) in [(plus, 0.5), (minus, -0.5)] {
            if !name.is_empty() && data.join("targets").join(name).exists() {
                add(&mut out, &target(data, name)?, sign * w);
            }
        }
    }
    Ok(out)
}

/// Import a MakeHuman base. `data` is MakeHuman's `makehuman/data` folder.
pub fn import(data: &Path, opt: &ImportOptions) -> Result<Model, ModelError> {
    // Mesh: every vertex (targets and joints index them all), faces of the body group.
    let obj_path = data.join("3dobjs/base.obj");
    let obj = read(&obj_path)?;
    let mut pos: Vec<Vec3> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    let mut group = String::new();
    for line in obj.lines() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("v") => {
                let v: Vec<f32> = it.take(3).filter_map(|s| s.parse().ok()).collect();
                if v.len() == 3 {
                    pos.push(Vec3::new(v[0], v[1], v[2]));
                }
            }
            Some("g") => group = it.next().unwrap_or("").to_string(),
            Some("f") if group == "body" => {
                faces.push(it.filter_map(|s| s.split('/').next()?.parse::<u32>().ok()).map(|i| i - 1).collect());
            }
            _ => {}
        }
    }
    let n = pos.len();
    let g = opt.gender.clamp(0.0, 1.0);
    let (wf, wm) = (1.0 - g, g);
    // Macro: ethnicities averaged, young adult, average muscle and weight.
    for race in ["african", "asian", "caucasian"] {
        add(&mut pos, &target(data, &format!("macrodetails/{race}-female-young.target"))?, wf / 3.0);
        add(&mut pos, &target(data, &format!("macrodetails/{race}-male-young.target"))?, wm / 3.0);
    }
    for (gn, w) in [("female", wf), ("male", wm)] {
        if w > 0.0 && opt.ideal_proportions > 0.0 {
            add(&mut pos, &target(data, &format!("macrodetails/proportions/{gn}-young-averagemuscle-averageweight-idealproportions.target"))?, w * opt.ideal_proportions);
        }
    }
    if opt.anime_face {
        for (t, w) in [
            ("nose/nose-scale-depth-decr.target", 1.0),
            ("nose/nose-volume-decr.target", 1.0),
            ("nose/nose-scale-horiz-decr.target", 0.6),
            ("nose/nose-nostrils-width-decr.target", 1.0),
            ("mouth/mouth-upperlip-volume-decr.target", 1.0),
            ("mouth/mouth-lowerlip-volume-decr.target", 1.0),
            ("mouth/mouth-scale-horiz-decr.target", 0.5),
            ("chin/chin-prominent-decr.target", 0.4),
            ("head/head-round.target", 0.4),
            ("eyes/l-eye-bag-decr.target", 1.0),
            ("eyes/r-eye-bag-decr.target", 1.0),
        ] {
            add(&mut pos, &target(data, t)?, w);
        }
    }
    // Sliders, mixed for this gender.
    let gm = |f: &str| f.replace("{g}", "female");
    let mm = |f: &str| f.replace("{g}", "male");
    let both = |plus: &'static str, minus: &'static str| -> Vec<(String, String, f32)> {
        vec![(gm(plus), gm(minus), wf), (mm(plus), mm(minus), wm)]
    };
    let mut sliders: Vec<(&str, Vec<(String, String, f32)>)> = vec![
        ("body_muscle", both("macrodetails/universal-{g}-young-maxmuscle-averageweight.target", "macrodetails/universal-{g}-young-minmuscle-averageweight.target")),
        ("body_weight", both("macrodetails/universal-{g}-young-averagemuscle-maxweight.target", "macrodetails/universal-{g}-young-averagemuscle-minweight.target")),
        ("body_bust", both("breast/{g}-young-averagemuscle-averageweight-maxcup-averagefirmness.target", "breast/{g}-young-averagemuscle-averageweight-mincup-averagefirmness.target")),
    ];
    let single = |plus: &str, minus: &str| vec![(plus.to_string(), minus.to_string(), 1.0)];
    sliders.push(("body_waist", single("measure/measure-waist-circ-incr.target", "measure/measure-waist-circ-decr.target")));
    sliders.push(("body_hips", single("measure/measure-hips-circ-incr.target", "measure/measure-hips-circ-decr.target")));
    sliders.push(("body_belly", single("stomach/stomach-pregnant-incr.target", "stomach/stomach-pregnant-decr.target")));
    sliders.push(("face_width", single("head/head-scale-horiz-incr.target", "head/head-scale-horiz-decr.target")));
    sliders.push(("face_jaw", single("chin/chin-bones-incr.target", "chin/chin-bones-decr.target")));
    sliders.push(("face_chin", single("chin/chin-prominent-incr.target", "chin/chin-prominent-decr.target")));
    sliders.push(("face_length", single("chin/chin-height-incr.target", "chin/chin-height-decr.target")));
    let mut cheeks = single("cheek/l-cheek-volume-incr.target", "cheek/l-cheek-volume-decr.target");
    cheeks.extend(single("cheek/r-cheek-volume-incr.target", "cheek/r-cheek-volume-decr.target"));
    sliders.push(("face_cheeks", cheeks));
    let mut targets: Vec<(String, Vec<Vec3>)> = Vec::new();
    for (name, parts) in &sliders {
        let refs: Vec<(&str, &str, f32)> = parts.iter().map(|(a, b, w)| (a.as_str(), b.as_str(), *w)).collect();
        // Breasts barely exist on the male targets; double the slider so +1 reads clearly.
        let k = if *name == "body_bust" { 2.0 } else { 1.0 };
        let d = slider(data, n, &refs)?;
        targets.push((name.to_string(), d.into_iter().map(|v| v * k).collect()));
    }

    // Skeleton.
    let skel_path = data.join("rigs/default.mhskel");
    let skel: Value = serde_json::from_str(&read(&skel_path)?).map_err(|e| err(&skel_path, e))?;
    let joint_pos = |p: &[Vec3], name: &str| -> Result<Vec3, ModelError> {
        let ids = skel["joints"][name].as_array().ok_or_else(|| err(&skel_path, format!("no joint {name}")))?;
        let s: Vec3 = ids.iter().filter_map(|i| i.as_u64()).map(|i| p[i as usize]).sum();
        Ok(s / ids.len().max(1) as f32)
    };
    let map = joint_map();
    let names: Vec<String> = map.iter().map(|m| m.0.clone()).collect();
    let idx = |name: &str| names.iter().position(|n| n == name);
    let mut world: Vec<Vec3> = map.iter().map(|m| joint_pos(&pos, &m.2)).collect::<Result<_, _>>()?;
    let parents: Vec<Option<usize>> = map.iter().map(|m| m.1.as_deref().and_then(idx)).collect();

    // Weights, summed into the VRM joints.
    let wpath = data.join("rigs/default_weights.mhw");
    let wjson: Value = serde_json::from_str(&read(&wpath)?).map_err(|e| err(&wpath, e))?;
    let mut bone_to_joint: HashMap<&str, usize> = HashMap::new();
    for (ji, m) in map.iter().enumerate() {
        for b in &m.3 {
            bone_to_joint.insert(b.as_str(), ji);
        }
    }
    let mut per_vertex: Vec<BTreeMap<usize, f32>> = vec![BTreeMap::new(); n];
    if let Some(ws) = wjson["weights"].as_object() {
        for (bone, list) in ws {
            // Face bones and other extras all move with the head.
            let ji = bone_to_joint.get(bone.as_str()).copied().unwrap_or_else(|| idx("head").unwrap());
            for pair in list.as_array().into_iter().flatten() {
                let (Some(v), Some(w)) = (pair[0].as_u64(), pair[1].as_f64()) else { continue };
                if let Some(slot) = per_vertex.get_mut(v as usize) {
                    *slot.entry(ji).or_default() += w as f32;
                }
            }
        }
    }
    let mut joints4 = vec![[0u16; 4]; n];
    let mut weights4 = vec![[0f32; 4]; n];
    for v in 0..n {
        let mut r: Vec<(usize, f32)> = per_vertex[v].iter().map(|(a, b)| (*a, *b)).collect();
        r.sort_by(|a, b| b.1.total_cmp(&a.1));
        r.truncate(4);
        let sum: f32 = r.iter().map(|x| x.1).sum();
        if sum <= 0.0 {
            weights4[v] = [1.0, 0.0, 0.0, 0.0];
            continue;
        }
        for (k, (j, w)) in r.iter().enumerate() {
            joints4[v][k] = *j as u16;
            weights4[v][k] = w / sum;
        }
    }

    // T-pose: point each arm segment straight out along x, baking it as the rest pose.
    let mut rot = vec![Quat::IDENTITY; names.len()];
    for (side, x) in [("left", 1.0f32), ("right", -1.0)] {
        for (seg, to) in [("UpperArm", "LowerArm"), ("LowerArm", "Hand"), ("Hand", "MiddleProximal")] {
            let (a, b) = (idx(&format!("{side}{seg}")).unwrap(), idx(&format!("{side}{to}")).unwrap());
            rot[a] = Quat::from_rotation_arc((world[b] - world[a]).normalize(), Vec3::X * x);
        }
    }
    // Joints without their own rotation turn with their parent.
    let explicit: Vec<bool> = rot.iter().map(|r| *r != Quat::IDENTITY).collect();
    for j in 0..names.len() {
        if !explicit[j] {
            if let Some(p) = parents[j] {
                rot[j] = rot[p];
            }
        }
    }
    let mut posed = world.clone();
    for j in 0..names.len() {
        if let Some(p) = parents[j] {
            posed[j] = posed[p] + rot[p] * (world[j] - world[p]);
        }
    }
    let skin: Vec<Mat4> = (0..names.len())
        .map(|j| Mat4::from_translation(posed[j]) * Mat4::from_quat(rot[j]) * Mat4::from_translation(-world[j]))
        .collect();
    let blend = |v: usize| -> Mat4 {
        let mut m = Mat4::ZERO;
        for k in 0..4 {
            m += skin[joints4[v][k] as usize] * weights4[v][k];
        }
        m
    };
    for v in 0..n {
        let m = blend(v);
        let p = pos[v];
        pos[v] = m.transform_point3(p);
        for (_, t) in &mut targets {
            t[v] = m.transform_vector3(t[v]);
        }
    }
    world = posed;

    // Keep the body's vertices only; fill the eye openings; smooth the face front.
    let mut used = vec![u32::MAX; n];
    let mut kept: Vec<usize> = Vec::new();
    let mut tris: Vec<u32> = Vec::new();
    for f in &faces {
        for &i in f {
            if used[i as usize] == u32::MAX {
                used[i as usize] = kept.len() as u32;
                kept.push(i as usize);
            }
        }
        let f: Vec<u32> = f.iter().map(|&i| used[i as usize]).collect();
        for k in 1..f.len() - 1 {
            tris.extend([f[0], f[k], f[k + 1]]);
        }
    }
    let mut mesh = Mesh {
        name: "body".into(),
        positions: kept.iter().map(|&i| pos[i] * 0.1).collect(),
        joints: kept.iter().map(|&i| joints4[i]).collect(),
        weights: kept.iter().map(|&i| weights4[i]).collect(),
        ..Default::default()
    };
    mesh.targets = targets
        .into_iter()
        .map(|(name, d)| Target { name, positions: kept.iter().map(|&i| d[i] * 0.1).collect() })
        .collect();
    let head = idx("head").unwrap() as u16;
    let head_w = |m: &Mesh, i: usize| -> f32 { (0..4).filter(|&k| m.joints[i][k] == head).map(|k| m.weights[i][k]).sum() };
    fill_holes(&mut mesh, &mut tris, |m, i| head_w(m, i) > 0.5);
    mesh.primitive("skin").extend(tris);
    mesh.recompute_normals();
    if opt.anime_face {
        smooth_face(&mut mesh, head, world[idx("head").unwrap()] * 0.1);
    }
    let floor = mesh.positions.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    for p in &mut mesh.positions {
        p.y -= floor;
    }
    let world: Vec<Vec3> = world.iter().map(|p| *p * 0.1 - Vec3::Y * floor).collect();
    mesh.recompute_normals();
    let joints = (0..names.len())
        .map(|j| Joint {
            name: names[j].clone(),
            parent: parents[j],
            translation: match parents[j] {
                Some(p) => world[j] - world[p],
                None => world[j],
            },
            rotation: Quat::IDENTITY,
        })
        .collect();
    let mut model = Model { joints, meshes: vec![mesh], ..Default::default() };
    model.materials.insert("skin".into(), json!({ "color": "#ffe6d8" }));
    model.extras.insert(
        "kalaa_base".into(),
        json!({ "name": "makehuman", "gender": g, "ideal_proportions": opt.ideal_proportions, "anime_face": opt.anime_face,
                "source": "MakeHuman hm08 base mesh, default skeleton and weights, targets (CC0)" }),
    );
    Ok(model)
}

/// Close open boundary loops whose vertices pass `select` (the eye openings) with a fan.
fn fill_holes(mesh: &mut Mesh, tris: &mut Vec<u32>, select: impl Fn(&Mesh, usize) -> bool) {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in tris.chunks_exact(3) {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *edges.entry((a, b)).or_default() += 1;
        }
    }
    // Boundary edges are those whose reverse doesn't exist; walk them into loops.
    let mut next: HashMap<u32, u32> = HashMap::new();
    for &(a, b) in edges.keys() {
        if !edges.contains_key(&(b, a)) {
            next.insert(b, a);
        }
    }
    let mut seen = std::collections::HashSet::new();
    let starts: Vec<u32> = next.keys().copied().collect();
    for s in starts {
        if seen.contains(&s) {
            continue;
        }
        let mut lp = vec![s];
        seen.insert(s);
        let mut cur = s;
        while let Some(&nx) = next.get(&cur) {
            if nx == s || seen.contains(&nx) || lp.len() > 400 {
                break;
            }
            lp.push(nx);
            seen.insert(nx);
            cur = nx;
        }
        if lp.len() < 3 || !lp.iter().all(|&i| select(mesh, i as usize)) {
            continue;
        }
        let c: Vec3 = lp.iter().map(|&i| mesh.positions[i as usize]).sum::<Vec3>() / lp.len() as f32;
        let ci = mesh.positions.len() as u32;
        let first = lp[0] as usize;
        mesh.positions.push(c);
        mesh.joints.push(mesh.joints[first]);
        mesh.weights.push(mesh.weights[first]);
        for t in &mut mesh.targets {
            let d: Vec3 = lp.iter().map(|&i| t.positions[i as usize]).sum::<Vec3>() / lp.len() as f32;
            t.positions.push(d);
        }
        for k in 0..lp.len() {
            tris.extend([lp[k], lp[(k + 1) % lp.len()], ci]);
        }
    }
}

/// Smooth the front of the face (eye sockets, nose, lips) towards the simple planes of an anime face.
fn smooth_face(mesh: &mut Mesh, head: u16, head_joint: Vec3) {
    let n = mesh.positions.len();
    let mut nbr: Vec<Vec<u32>> = vec![Vec::new(); n];
    for p in &mesh.primitives {
        for t in p.indices.chunks_exact(3) {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                nbr[a as usize].push(b);
                nbr[b as usize].push(a);
            }
        }
    }
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for i in 0..n {
        let w: f32 = (0..4).filter(|&k| mesh.joints[i][k] == head).map(|k| mesh.weights[i][k]).sum();
        if w > 0.5 && mesh.positions[i].y > head_joint.y {
            lo = lo.min(mesh.positions[i]);
            hi = hi.max(mesh.positions[i]);
        }
    }
    let h = hi.y - lo.y;
    let cz = (lo.z + hi.z) * 0.5;
    // Weight: strongest over the eyes, nose and mouth, fading out by the cheeks, brow and chin.
    let mask: Vec<f32> = mesh
        .positions
        .iter()
        .map(|p| {
            if p.z < cz {
                return 0.0;
            }
            let fy = (p.y - lo.y) / h;
            let fx = p.x.abs() / ((hi.x - lo.x) * 0.5);
            let band = 1.0 - ((fy - 0.45) / 0.35).powi(2);
            let side = 1.0 - (fx / 0.8).powi(4);
            (band.max(0.0) * side.max(0.0)).min(1.0)
        })
        .collect();
    for _ in 0..12 {
        let prev = mesh.positions.clone();
        for i in 0..n {
            if mask[i] <= 0.0 || nbr[i].is_empty() {
                continue;
            }
            let avg: Vec3 = nbr[i].iter().map(|&j| prev[j as usize]).sum::<Vec3>() / nbr[i].len() as f32;
            mesh.positions[i] = prev[i] + (avg - prev[i]) * 0.6 * mask[i];
        }
    }
}
