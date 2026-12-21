//! End-to-end tests over small generated models. (Python's test_auto_lod_service.py checked the
//! file names and that each level was decimated from the one before.)

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::batch::{self, Event};
use crate::job::{self, Chain, Outcome, Settings};
use crate::load;
use crate::mesh::{bits, Mesh, Warning, NONE};

/// A 1×1 PNG.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\nIDATx\x9cc``\x00\x00\x00\x02\x00\x01\xe2!\xbc3\x00\x00\x00\x00IEND\xaeB`\x82";

fn put(dir: &Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, data).unwrap();
    path
}

fn textured_mtl(dir: &Path) {
    put(dir, "checker.png", PNG);
    put(dir, "model.mtl", "newmtl skin\nKd 1 1 1\nmap_Kd checker.png\n");
}

/// A closed UV sphere: shared positions, one UV seam, single pole vertices.
fn sphere_obj(dir: &Path, name: &str, nu: usize, nv: usize) -> PathBuf {
    textured_mtl(dir);
    let mut text = String::from("mtllib model.mtl\n");
    text.push_str("v 0 0 1\n");
    for j in 1..nv {
        let t = std::f64::consts::PI * j as f64 / nv as f64;
        for i in 0..nu {
            let p = std::f64::consts::TAU * i as f64 / nu as f64;
            writeln!(text, "v {:.6} {:.6} {:.6}", t.sin() * p.cos(), t.sin() * p.sin(), t.cos()).unwrap();
        }
    }
    text.push_str("v 0 0 -1\n");
    let vertex_count = 2 + (nv - 1) * nu;
    for j in 0..=nv {
        for i in 0..=nu {
            writeln!(text, "vt {:.6} {:.6}", i as f64 / nu as f64, 1.0 - j as f64 / nv as f64).unwrap();
        }
    }
    text.push_str("usemtl skin\n");
    let v = |i: usize, j: usize| match j {
        0 => 1,
        j if j == nv => vertex_count,
        j => 2 + (j - 1) * nu + i % nu,
    };
    let t = |i: usize, j: usize| 1 + j * (nu + 1) + i;
    for j in 0..nv {
        for i in 0..nu {
            let [a, b, c, d] = [(i, j), (i, j + 1), (i + 1, j + 1), (i + 1, j)].map(|(i, j)| format!("{}/{}", v(i, j), t(i, j)));
            if j != 0 {
                writeln!(text, "f {a} {b} {d}").unwrap();
            }
            if j != nv - 1 {
                writeln!(text, "f {d} {b} {c}").unwrap();
            }
        }
    }
    put(dir, name, text)
}

/// A wavy open grid: its outline is a boundary that must not move.
fn grid_obj(dir: &Path, name: &str, n: usize, two_materials: bool) -> PathBuf {
    textured_mtl(dir);
    if two_materials {
        put(dir, "model.mtl", "newmtl left\nKd 1 0 0\nmap_Kd checker.png\nnewmtl right\nKd 0 0 1\n");
    }
    let mut text = String::from("mtllib model.mtl\n");
    for j in 0..=n {
        for i in 0..=n {
            let (x, y) = (i as f64 / n as f64, j as f64 / n as f64);
            let z = 0.15 * (x * std::f64::consts::TAU).sin() * (y * std::f64::consts::TAU).cos();
            writeln!(text, "v {:.6} {:.6} {:.6}\nvt {x:.6} {y:.6}", x * 2.0 - 1.0, y * 2.0 - 1.0, z).unwrap();
        }
    }
    let sides: &[(&str, std::ops::Range<usize>)] =
        if two_materials { &[("left", 0..n / 2), ("right", n / 2..n)] } else { &[("skin", 0..n)] };
    for (material, columns) in sides {
        writeln!(text, "usemtl {material}").unwrap();
        for j in 0..n {
            for i in columns.clone() {
                let a = j * (n + 1) + i + 1;
                let (b, c, d) = (a + 1, a + n + 2, a + n + 1);
                writeln!(text, "f {a}/{a} {b}/{b} {c}/{c}\nf {a}/{a} {c}/{c} {d}/{d}").unwrap();
            }
        }
    }
    put(dir, name, text)
}

fn run(source: &Path, ratio: f64, levels: i64) -> Chain {
    run_with(source, Settings::new(ratio, levels, None))
}

fn run_with(source: &Path, settings: Settings) -> Chain {
    match job::run(source, &settings, &AtomicBool::new(false), &mut |_| {}).unwrap() {
        Outcome::Done(chain) => chain,
        Outcome::Cancelled => panic!("cancelled"),
    }
}

fn level(chain: &Chain, stem: &str, n: usize) -> Mesh {
    load::load(&chain.folder.join(format!("{stem}_LOD{n}.obj"))).unwrap().mesh
}

fn names(folder: &Path) -> BTreeSet<String> {
    fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

/// Every face as its corner values, starting from the smallest corner so winding is kept.
fn faces(mesh: &Mesh) -> Vec<Vec<Vec<u64>>> {
    let mut all: Vec<Vec<Vec<u64>>> = mesh
        .triangles
        .iter()
        .map(|t| {
            let corners = t.corners.map(|c| {
                let mut key: Vec<u64> = mesh.positions[c.p as usize].map(bits).to_vec();
                if c.t != NONE {
                    key.extend(mesh.uvs[c.t as usize].map(bits));
                }
                if c.n != NONE {
                    key.extend(mesh.normals[c.n as usize].map(bits));
                }
                key
            });
            let first = (0..3).min_by_key(|&i| &corners[i]).unwrap();
            (0..3).map(|i| corners[(first + i) % 3].clone()).collect()
        })
        .collect();
    all.sort();
    all
}

fn assert_clean(mesh: &Mesh) {
    mesh.check().unwrap();
    assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
    assert!(mesh.normals.iter().flatten().all(|v| v.is_finite()));
    for uv in &mesh.uvs {
        assert!(uv.iter().all(|v| (0.0..=1.0).contains(v)), "UV out of range: {uv:?}");
    }
}

// ------------------------------------------------------------------------- the chain

#[test]
fn each_level_keeps_the_ratio_of_the_one_before() {
    for (ratio, levels) in [(0.5, 6), (0.3, 4), (0.95, 3)] {
        let tmp = tempfile::tempdir().unwrap();
        let source = sphere_obj(tmp.path(), "ball.obj", 48, 24);
        let chain = run(&source, ratio, levels);
        assert_eq!(chain.triangles.len(), levels as usize);
        assert_eq!(chain.triangles[0], 2208);
        for pair in chain.triangles.windows(2) {
            let target = pair[0] as f64 * ratio;
            let got = pair[1] as f64;
            assert!(got <= target + 2.0 && got >= target * 0.9 - 4.0, "ratio {ratio}: {:?}", chain.triangles);
        }
        assert_eq!(chain.warnings, vec![]);
        for n in 0..levels as usize {
            let mesh = level(&chain, "ball", n);
            assert_eq!(mesh.triangles.len(), chain.triangles[n]);
            assert!(!mesh.uvs.is_empty());
            assert!(mesh.triangles.iter().all(|t| t.corners.iter().all(|c| c.t != NONE)));
            assert_clean(&mesh);
        }
    }
}

#[test]
fn uvs_stay_where_they_belong_on_the_surface() {
    // In the grid, u and v are a function of the position: a vertex that was moved or merged
    // must still show the same place of the texture, and must still lie near the surface.
    let tmp = tempfile::tempdir().unwrap();
    let source = grid_obj(tmp.path(), "wave.obj", 32, false);
    let chain = run(&source, 0.5, 4);
    for n in 1..4 {
        let mesh = level(&chain, "wave", n);
        assert_clean(&mesh);
        for c in mesh.triangles.iter().flat_map(|t| t.corners) {
            let p = mesh.positions[c.p as usize];
            let uv = mesh.uvs[c.t as usize];
            let (u, v) = ((p[0] + 1.0) / 2.0, (p[1] + 1.0) / 2.0);
            assert!((uv[0] - u).abs() < 0.01 && (uv[1] - v).abs() < 0.01, "LOD{n}: uv {uv:?} at {p:?}");
            let z = 0.15 * (u * std::f64::consts::TAU).sin() * (v * std::f64::consts::TAU).cos();
            assert!((p[2] - z).abs() < 0.03, "LOD{n}: {p:?} is off the surface");
        }
    }
}

#[test]
fn the_open_boundary_does_not_move() {
    // As pymeshlab's preserveboundary: the 128 boundary edges stay, so the grid stops there.
    let tmp = tempfile::tempdir().unwrap();
    let source = grid_obj(tmp.path(), "wave.obj", 32, false);
    let chain = run(&source, 0.5, 6);
    assert_eq!(chain.triangles[..4], [2048, 1024, 512, 256]);
    let outline = |mesh: &Mesh| -> BTreeSet<[u64; 3]> {
        mesh.positions.iter().filter(|p| p[0].abs() > 0.999 || p[1].abs() > 0.999).map(|p| p.map(bits)).collect()
    };
    let input = outline(&level(&chain, "wave", 0));
    assert_eq!(input.len(), 128);
    for n in 1..6 {
        assert_eq!(outline(&level(&chain, "wave", n)), input, "LOD{n}");
    }
    // It could not go below the outline: every level is still written, and the user is told.
    assert!(*chain.triangles.last().unwrap() >= 126);
    assert!(matches!(chain.warnings[..], [Warning::Stalled { level: 4 | 5, .. }]), "{:?}", chain.warnings);
}

#[test]
fn materials_stay_on_their_side() {
    let tmp = tempfile::tempdir().unwrap();
    let source = grid_obj(tmp.path(), "two.obj", 32, true);
    let chain = run(&source, 0.5, 4);
    for n in 0..4 {
        let mesh = level(&chain, "two", n);
        assert_eq!(mesh.material_names, ["left", "right"]);
        for t in &mesh.triangles {
            let name = &mesh.material_names[t.material as usize];
            for c in t.corners {
                let x = mesh.positions[c.p as usize][0];
                assert!(if name == "left" { x <= 1e-9 } else { x >= -1e-9 }, "LOD{n}: {name} face at x={x}");
            }
        }
        assert_clean(&mesh);
    }
}

#[test]
fn lod0_is_the_input() {
    let tmp = tempfile::tempdir().unwrap();
    for source in [sphere_obj(tmp.path(), "ball.obj", 24, 12), grid_obj(tmp.path(), "wave.obj", 8, true)] {
        let stem = source.file_stem().unwrap().to_str().unwrap().to_string();
        let input = load::load(&source).unwrap().mesh;
        let chain = run(&source, 0.5, 2);
        let lod0 = level(&chain, &stem, 0);
        assert_eq!(lod0.triangles.len(), input.triangles.len());
        assert_eq!(faces(&lod0), faces(&input));
        assert_eq!(lod0.material_names, input.material_names);
    }
}

#[test]
fn lod0_keeps_normals_and_precision() {
    let tmp = tempfile::tempdir().unwrap();
    // Far from the origin: more digits than a 32-bit float holds.
    let source = put(
        tmp.path(),
        "far.obj",
        "v 500000.125 4000000.0625 1\nv 500001.1234567 4000000 1\nv 500000 4000001 1\nvn 0 0 1\nf -3//1 -2//1 -1//1\n",
    );
    let chain = run(&source, 0.5, 1);
    let text = fs::read_to_string(chain.folder.join("far_LOD0.obj")).unwrap();
    assert!(text.contains("v 500000.125 4000000.0625 1\n"), "{text}");
    assert!(text.contains("v 500001.1234567 4000000 1\n"), "{text}");
    assert!(text.contains("f 1//1 2//1 3//1"), "{text}");
    assert!(!text.contains("mtllib"));
}

#[test]
fn names_folders_and_never_overwrites() {
    let tmp = tempfile::tempdir().unwrap();
    let source = sphere_obj(tmp.path(), "ball.v2.obj", 12, 6);
    let first = run(&source, 0.5, 3);
    assert_eq!(first.folder, tmp.path().join("ball.v2_lod"));
    let expected = ["ball.v2.mtl", "ball.v2_LOD0.obj", "ball.v2_LOD1.obj", "ball.v2_LOD2.obj", "checker.png"];
    assert_eq!(names(&first.folder), expected.map(String::from).into());
    let second = run(&source, 0.5, 3);
    assert_eq!(second.folder, tmp.path().join("ball.v2_lod_01"));
    assert_eq!(run(&source, 0.5, 1).folder, tmp.path().join("ball.v2_lod_02"));

    let elsewhere = tmp.path().join("out/here");
    let third = run_with(&source, Settings::new(0.5, 2, Some(elsewhere.clone())));
    assert_eq!(third.folder, elsewhere.join("ball.v2_lod"));
}

#[test]
fn settings_are_clamped_to_the_python_ranges() {
    let s = Settings::new(2.0, 99, None);
    assert_eq!((s.ratio, s.levels), (0.95, 10));
    let s = Settings::new(0.0, -3, None);
    assert_eq!((s.ratio, s.levels), (0.05, 1));
    assert_eq!(Settings::new(f64::NAN, 6, None).ratio, 0.5);
}

// ------------------------------------------------------------------------- materials

/// Every `mtllib` of every level and every texture path in the MTL must exist in the folder.
fn assert_references_resolve(folder: &Path) -> Vec<String> {
    let mut textures = Vec::new();
    for name in names(folder) {
        if name.ends_with(".obj") {
            let text = fs::read_to_string(folder.join(&name)).unwrap();
            let library = text.lines().find_map(|l| l.strip_prefix("mtllib ")).expect("no mtllib");
            assert!(folder.join(library).is_file(), "{name} -> {library}");
        } else if name.ends_with(".mtl") {
            for line in fs::read_to_string(folder.join(&name)).unwrap().lines() {
                if let Some(rest) = line.trim().strip_prefix("map_") {
                    textures.push(rest.rsplit_once(' ').unwrap().1.to_string());
                }
            }
        }
    }
    for texture in &textures {
        assert!(folder.join(texture).is_file(), "{texture} is not in {folder:?}");
    }
    textures
}

#[test]
fn textures_are_copied_and_paths_rewritten() {
    let tmp = tempfile::tempdir().unwrap();
    let model_dir = tmp.path().join("model");
    put(&model_dir, "maps/skin.png", PNG);
    put(&model_dir, "bump.png", [PNG, b"bump"].concat());
    put(tmp.path(), "shared/skin.png", [PNG, b"other"].concat());
    let absolute = tmp.path().join("shared/skin.png").to_string_lossy().into_owned();
    put(
        &model_dir,
        "my model.mtl",
        format!(
            "# materials\nnewmtl a\nKd 0.5 0.5 0.5\nNs 20\nmap_Kd maps/skin.png\nmap_Bump -bm 0.5 bump.png\n\
             newmtl b\nmap_Kd {absolute}\nmap_Ks ../shared/skin.png\nbump bump.png\n"
        ),
    );
    let source = put(
        &model_dir,
        "my model.obj",
        "mtllib my model.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
         usemtl a\nf 1/1 2/2 3/3\nusemtl b\nf 1/1 3/3 4/4\n",
    );
    let chain = run(&source, 0.5, 2);
    assert_eq!(chain.warnings.iter().filter(|w| !matches!(w, Warning::Stalled { .. })).count(), 0, "{:?}", chain.warnings);
    let mtl = fs::read_to_string(chain.folder.join("my_model.mtl")).unwrap();
    // Relative paths inside the model folder stay; others are brought in beside the LODs,
    // without clashing. Everything else in the MTL is untouched.
    assert!(mtl.starts_with("# materials\nnewmtl a\nKd 0.5 0.5 0.5\nNs 20\nmap_Kd maps/skin.png\nmap_Bump -bm 0.5 bump.png\n"), "{mtl}");
    assert!(mtl.contains("newmtl b\nmap_Kd skin.png\nmap_Ks skin.png\nbump bump.png\n"), "{mtl}");
    assert_references_resolve(&chain.folder);
    assert_eq!(fs::read(chain.folder.join("maps/skin.png")).unwrap(), PNG);
    assert_eq!(fs::read(chain.folder.join("skin.png")).unwrap(), [PNG, b"other"].concat());
    let obj = fs::read_to_string(chain.folder.join("my model_LOD0.obj")).unwrap();
    assert!(obj.contains("mtllib my_model.mtl\n") && obj.contains("usemtl a\n") && obj.contains("usemtl b\n"));
}

#[test]
fn missing_files_are_warnings_and_the_materials_survive() {
    let tmp = tempfile::tempdir().unwrap();
    put(tmp.path(), "m.mtl", "newmtl a\nmap_Kd nowhere.png\n");
    let quad = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nusemtl a\nf 1 2 3 4\n";
    let source = put(tmp.path(), "q.obj", format!("mtllib m.mtl\n{quad}"));
    let chain = run(&source, 0.5, 2);
    assert!(chain.warnings.contains(&Warning::MissingTexture { name: "nowhere.png".into() }));
    assert!(fs::read_to_string(chain.folder.join("q.mtl")).unwrap().contains("map_Kd nowhere.png"));

    let source = put(tmp.path(), "lost.obj", format!("mtllib gone.mtl\n{quad}"));
    let chain = run(&source, 0.5, 2);
    assert!(chain.warnings.contains(&Warning::MissingMtl { name: "gone.mtl".into() }));
    let obj = fs::read_to_string(chain.folder.join("lost_LOD0.obj")).unwrap();
    assert!(obj.contains("usemtl a\n") && !obj.contains("mtllib"), "{obj}");
}

// ------------------------------------------------------------------------- difficult meshes

#[test]
fn a_tiny_mesh_writes_every_level() {
    // The Python version died with "bad allocation" on a cube.
    let tmp = tempfile::tempdir().unwrap();
    let mut text = String::new();
    for x in [-1, 1] {
        for y in [-1, 1] {
            for z in [-1, 1] {
                writeln!(text, "v {x} {y} {z}").unwrap();
            }
        }
    }
    text.push_str("f 1 2 4 3\nf 5 7 8 6\nf 1 5 6 2\nf 3 4 8 7\nf 1 3 7 5\nf 2 6 8 4\n");
    let source = put(tmp.path(), "cube.obj", text);
    let chain = run(&source, 0.05, 10);
    assert_eq!(chain.triangles.len(), 10);
    assert_eq!(chain.triangles[0], 12);
    assert!(chain.triangles.iter().all(|&n| n >= 4), "{:?}", chain.triangles);
}

#[test]
fn flat_shaded_normals_do_not_pin_the_mesh() {
    let tmp = tempfile::tempdir().unwrap();
    let smooth = load::load(&sphere_obj(tmp.path(), "ball.obj", 32, 16)).unwrap().mesh;
    let mut text = String::new();
    for p in &smooth.positions {
        writeln!(text, "v {} {} {}", p[0], p[1], p[2]).unwrap();
    }
    for (i, t) in smooth.triangles.iter().enumerate() {
        let p = t.corners.map(|c| smooth.positions[c.p as usize]);
        let a: [f64; 3] = std::array::from_fn(|k| p[1][k] - p[0][k]);
        let b: [f64; 3] = std::array::from_fn(|k| p[2][k] - p[0][k]);
        let n = crate::simplify::unit([a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]).unwrap();
        let [x, y, z] = t.corners.map(|c| c.p + 1);
        let k = i + 1;
        writeln!(text, "vn {} {} {}\nf {x}//{k} {y}//{k} {z}//{k}", n[0], n[1], n[2]).unwrap();
    }
    let source = put(tmp.path(), "flat.obj", text);
    let chain = run(&source, 0.25, 3);
    assert_eq!(chain.warnings, vec![], "{:?}", chain.triangles);
    let last = level(&chain, "flat", 2);
    assert_clean(&last);
    // Still flat shaded, with the new faces' own normals pointing outwards.
    for t in &last.triangles {
        assert!(t.corners.iter().all(|c| c.n == t.corners[0].n && c.n != NONE));
        let n = last.normals[t.corners[0].n as usize];
        let p = last.positions[t.corners[0].p as usize];
        assert!(n[0] * p[0] + n[1] * p[1] + n[2] * p[2] > 0.0);
    }
}

#[test]
fn a_flat_shaded_part_is_reduced_along_with_the_smooth_ones() {
    // Five equal balls in one model, four smooth and one flat shaded. Judged as a whole the
    // model is "mostly smooth", which once pinned every vertex of the flat ball: the smooth
    // balls alone could meet the target, so they took the whole reduction.
    let tmp = tempfile::tempdir().unwrap();
    let ball = load::load(&sphere_obj(tmp.path(), "ball.obj", 32, 16)).unwrap().mesh;
    let count = ball.positions.len() as u32;
    let mut text = String::new();
    for k in 0..5 {
        for p in &ball.positions {
            writeln!(text, "v {} {} {}", p[0] + f64::from(k) * 3.0, p[1], p[2]).unwrap();
        }
    }
    // Smooth normals: on a unit sphere, the position itself.
    for p in &ball.positions {
        writeln!(text, "vn {} {} {}", p[0], p[1], p[2]).unwrap();
    }
    for k in 0..4 {
        for t in &ball.triangles {
            let [a, b, c] = t.corners.map(|c| (c.p + 1 + k * count, c.p + 1));
            writeln!(text, "f {}//{} {}//{} {}//{}", a.0, a.1, b.0, b.1, c.0, c.1).unwrap();
        }
    }
    for (i, t) in ball.triangles.iter().enumerate() {
        let p = t.corners.map(|c| ball.positions[c.p as usize]);
        let a: [f64; 3] = std::array::from_fn(|k| p[1][k] - p[0][k]);
        let b: [f64; 3] = std::array::from_fn(|k| p[2][k] - p[0][k]);
        let n = crate::simplify::unit([a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]).unwrap();
        let [x, y, z] = t.corners.map(|c| c.p + 1 + 4 * count);
        let k = count as usize + i + 1;
        writeln!(text, "vn {} {} {}\nf {x}//{k} {y}//{k} {z}//{k}", n[0], n[1], n[2]).unwrap();
    }
    let source = put(tmp.path(), "row.obj", text);
    let chain = run(&source, 0.5, 3);
    for n in 1..3 {
        let mesh = level(&chain, "row", n);
        let flat = mesh.triangles.iter().filter(|t| mesh.positions[t.corners[0].p as usize][0] > 10.5).count();
        let share = mesh.triangles.len() / 5;
        assert!(flat > share / 2 && flat < share * 3 / 2, "LOD{n}: flat ball has {flat}, a fifth is {share}");
    }
}

#[test]
fn vertex_colours_survive() {
    let tmp = tempfile::tempdir().unwrap();
    let ball = load::load(&sphere_obj(tmp.path(), "ball.obj", 32, 16)).unwrap().mesh;
    let mut ply = format!(
        "ply\nformat ascii 1.0\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\n\
         property uchar red\nproperty uchar green\nproperty uchar blue\nelement face {}\n\
         property list uchar int vertex_indices\nend_header\n",
        ball.positions.len(),
        ball.triangles.len()
    );
    for p in &ball.positions {
        writeln!(ply, "{} {} {} {} 128 0", p[0], p[1], p[2], if p[2] > 0.0 { 255 } else { 0 }).unwrap();
    }
    for t in &ball.triangles {
        let [a, b, c] = t.corners.map(|c| c.p);
        writeln!(ply, "3 {a} {b} {c}").unwrap();
    }
    let source = put(tmp.path(), "painted.ply", ply);
    let chain = run(&source, 0.5, 4);
    assert!(!names(&chain.folder).iter().any(|n| n.ends_with(".mtl")));
    let last = level(&chain, "painted", 3);
    assert_eq!(last.colors.len(), last.positions.len());
    for (p, c) in last.positions.iter().zip(&last.colors) {
        // Red above the equator, black below; merged vertices blend only near it.
        if p[2].abs() > 0.4 {
            assert!((c[0] - if p[2] > 0.0 { 1.0 } else { 0.0 }).abs() < 0.02, "{c:?} at {p:?}");
        }
        assert!((0.0..=1.0).contains(&c[0]));
        assert!((c[1] - 128.0 / 255.0).abs() < 1e-3 && c[2].abs() < 1e-3, "{c:?}");
    }
}

// ------------------------------------------------------------------------- cancel and batch

#[test]
fn cancelling_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let source = sphere_obj(tmp.path(), "ball.obj", 24, 12);
    let cancel = AtomicBool::new(false);
    let before = names(tmp.path());
    let mut calls = 0;
    let outcome = job::run(&source, &Settings::new(0.5, 6, None), &cancel, &mut |_| {
        calls += 1;
        if calls == 3 {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    })
    .unwrap();
    assert!(matches!(outcome, Outcome::Cancelled));
    assert_eq!(names(tmp.path()), before);

    let files = [source.to_string_lossy().into_owned()];
    let summary = batch::run(&files, &Settings::new(0.5, 2, None), &cancel, &mut |_| panic!("nothing should start"));
    assert!(summary.cancelled && summary.done == 0);
}

#[test]
fn a_bad_file_does_not_stop_the_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let bad = put(tmp.path(), "bad.obj", "v 0 0 0\nf 1 2 3\n");
    let good = sphere_obj(tmp.path(), "ball.obj", 12, 6);
    let files = [bad, good].map(|p| p.to_string_lossy().into_owned());
    let mut events = Vec::new();
    let mut overall = Vec::new();
    let summary = batch::run(&files, &Settings::new(0.5, 3, None), &AtomicBool::new(false), &mut |event| match event {
        Event::Started { index, .. } => events.push(format!("start {index}")),
        Event::Failed { .. } => events.push("failed".into()),
        Event::Done { triangles, .. } => events.push(format!("done {}", triangles.len())),
        Event::Progress { overall: o, .. } => overall.push(o),
        Event::Cancelled { .. } => events.push("cancelled".into()),
    });
    assert_eq!((summary.done, summary.failed, summary.total), (1, 1, 2));
    assert_eq!(events, ["start 0", "failed", "start 1", "done 3"]);
    assert!(overall.windows(2).all(|w| w[0] <= w[1]) && (overall.last().unwrap() - 1.0).abs() < 1e-9, "{overall:?}");
    assert!(!tmp.path().join("bad_lod").exists());
}

#[test]
fn only_existing_models_enter_the_list_once() {
    let tmp = tempfile::tempdir().unwrap();
    let a = put(tmp.path(), "A.OBJ", "x");
    let b = put(tmp.path(), "b.glb", "x");
    let other = put(tmp.path(), "c.txt", "x");
    let again = tmp.path().join("a.obj");
    let list = batch::entries([a, again, other, b, tmp.path().join("missing.obj"), tmp.path().to_path_buf()]);
    assert_eq!(list.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["A.OBJ", "b.glb"]);
}

// ------------------------------------------------------------------------- readers

fn quad_checks(mesh: &Mesh) {
    mesh.check().unwrap();
    assert_eq!(mesh.triangles.len(), 2);
    assert_eq!(mesh.positions.len(), 4);
}

#[test]
fn reads_obj_with_quads_negative_indices_and_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let source = put(
        tmp.path(),
        "q.obj",
        "\u{feff}# quad\nv 0 0 0\r\nv 1 0 0 \r\nv 1 1 0\r\nv 0 1 0\r\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\ng side\n  usemtl x\nf -4/-4 -3/-3 \\\n -2/-2 -1/-1\n",
    );
    let model = load::load(&source).unwrap();
    quad_checks(&model.mesh);
    assert_eq!(model.mesh.uvs.len(), 4);
    assert_eq!(model.mesh.material_names, ["x"]);
    assert!(model.mesh.triangles.iter().all(|t| t.material == 0));
}

#[test]
fn reads_tab_separated_and_empty_usemtl_lines() {
    let tmp = tempfile::tempdir().unwrap();
    let source = put(tmp.path(), "t.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\nv 1 1 0\nusemtl\nf 1 2 3\nusemtl\tred paint\nf 2 4 3\n");
    let mesh = load::load(&source).unwrap().mesh;
    assert_eq!(mesh.material_names, ["red paint"]);
    assert_eq!(mesh.triangles.iter().map(|t| t.material).collect::<Vec<_>>(), [NONE, 0]);
}

#[test]
fn works_in_folders_with_korean_names() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("한글 폴더");
    let obj = sphere_obj(&dir, "테스트 공.obj", 12, 6);
    let fbx = put(&dir, "사각형.fbx", FBX);
    for source in [obj, fbx] {
        let chain = run(&source, 0.5, 2);
        assert_references_resolve(&chain.folder);
        assert_eq!(chain.warnings.iter().filter(|w| !matches!(w, Warning::Stalled { .. })).count(), 0, "{:?}", chain.warnings);
    }
    assert!(dir.join("테스트 공_lod/테스트 공_LOD1.obj").is_file());
}

#[test]
fn reads_korean_names_in_the_windows_code_page() {
    let tmp = tempfile::tempdir().unwrap();
    // "재질" (material) in CP949.
    let name: &[u8] = &[0xC0, 0xE7, 0xC1, 0xFA];
    let mtl = [b"newmtl ".as_slice(), name, b"\nmap_Kd ", name, b".png\n"].concat();
    put(tmp.path(), "k.mtl", mtl);
    put(tmp.path(), "재질.png", PNG);
    let obj = [b"mtllib k.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl ".as_slice(), name, b"\nf 1 2 3\n"].concat();
    let source = put(tmp.path(), "k.obj", obj);
    let model = load::load(&source).unwrap();
    assert_eq!(model.mesh.material_names, ["재질"]);
    assert_eq!(model.warnings, vec![]);
    let chain = run(&source, 0.5, 1);
    assert_eq!(assert_references_resolve(&chain.folder), ["재질.png"]);
}

#[test]
fn reads_ascii_and_binary_ply() {
    let tmp = tempfile::tempdir().unwrap();
    put(tmp.path(), "skin.png", PNG);
    // MeshLab style: per-face UVs and a texture comment.
    let ascii = put(
        tmp.path(),
        "a.ply",
        "ply\nformat ascii 1.0\ncomment TextureFile skin.png\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
         element face 1\nproperty list uchar int vertex_indices\nproperty list uchar float texcoord\nend_header\n\
         0 0 0\n1 0 0\n1 1 0\n0 1 0\n4 0 1 2 3 8 0 0 1 0 1 1 0 1\n",
    );
    let model = load::load(&ascii).unwrap();
    quad_checks(&model.mesh);
    assert_eq!(model.mesh.uvs.len(), 4);
    let chain = run(&ascii, 0.5, 2);
    assert_eq!(assert_references_resolve(&chain.folder), ["skin.png"]);

    let mut data = b"ply\nformat binary_little_endian 1.0\nelement vertex 4\nproperty float x\nproperty float y\nproperty float z\n\
        property float s\nproperty float t\nproperty float nx\nproperty float ny\nproperty float nz\n\
        element face 2\nproperty list uchar uint vertex_index\nend_header\n"
        .to_vec();
    for (x, y) in [(0f32, 0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        for v in [x, y, 0.0, x, y, 0.0, 0.0, 1.0] {
            data.extend(v.to_le_bytes());
        }
    }
    for face in [[0u32, 1, 2], [0, 2, 3]] {
        data.push(3);
        for v in face {
            data.extend(v.to_le_bytes());
        }
    }
    let model = load::load(&put(tmp.path(), "b.ply", &data)).unwrap();
    quad_checks(&model.mesh);
    assert_eq!((model.mesh.uvs.len(), model.mesh.normals.len()), (4, 1));
    assert!(model.materials.is_empty());
}

#[test]
fn reads_ascii_and_binary_stl() {
    let tmp = tempfile::tempdir().unwrap();
    let triangles = [[[0f32, 0., 0.], [1., 0., 0.], [1., 1., 0.]], [[0., 0., 0.], [1., 1., 0.], [0., 1., 0.]]];
    let mut ascii = String::from("solid quad\n");
    let mut binary = vec![0u8; 80];
    binary.extend(2u32.to_le_bytes());
    for t in triangles {
        ascii.push_str("facet normal 0 0 1\nouter loop\n");
        for v in [0f32, 0., 1.] {
            binary.extend(v.to_le_bytes());
        }
        for p in t {
            writeln!(ascii, "vertex {} {} {}", p[0], p[1], p[2]).unwrap();
            for v in p {
                binary.extend(v.to_le_bytes());
            }
        }
        ascii.push_str("endloop\nendfacet\n");
        binary.extend([0, 0]);
    }
    ascii.push_str("endsolid quad\n");
    for source in [put(tmp.path(), "a.stl", ascii), put(tmp.path(), "b.stl", binary)] {
        let mesh = load::load(&source).unwrap().mesh;
        quad_checks(&mesh);
        assert!(mesh.normals.is_empty() && mesh.uvs.is_empty());
    }
}

#[test]
fn reads_off_and_coff() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = put(tmp.path(), "a.off", "# quad\nOFF\n4 1 0\n0 0 0\n1 0 0 # corner\n1 1 0\n0 1 0\n4 0 1 2 3\n");
    quad_checks(&load::load(&plain).unwrap().mesh);
    let colored = put(tmp.path(), "b.off", "COFF 4 2 0\n0 0 0 255 0 0 255\n1 0 0 255 0 0 255\n1 1 0 0 0 255 255\n0 1 0 0 0 255 255\n3 0 1 2 9 9 9\n3 0 2 3\n");
    let mesh = load::load(&colored).unwrap().mesh;
    quad_checks(&mesh);
    assert_eq!(mesh.colors.len(), 4);
    assert!(mesh.colors.contains(&[1.0, 0.0, 0.0]) && mesh.colors.contains(&[0.0, 0.0, 1.0]));
}

/// The binary data of a quad (positions, UVs, indices) followed by a PNG.
fn quad_buffer() -> (Vec<u8>, String) {
    let mut data = Vec::new();
    for v in [0f32, 0., 0., 1., 0., 0., 1., 1., 0., 0., 1., 0.] {
        data.extend(v.to_le_bytes());
    }
    // glTF UVs start top-left.
    for v in [0f32, 1., 1., 1., 1., 0., 0., 0.] {
        data.extend(v.to_le_bytes());
    }
    for i in [0u16, 1, 2, 0, 2, 3] {
        data.extend(i.to_le_bytes());
    }
    let image = data.len();
    data.extend(PNG);
    let views = format!(
        r#""bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":32}},{{"buffer":0,"byteOffset":80,"byteLength":12}},{{"buffer":0,"byteOffset":{image},"byteLength":{}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":2,"componentType":5123,"count":6,"type":"SCALAR"}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
        "materials":[{{"name":"skin","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"baseColorFactor":[1,0.5,0.25,1]}}}}],
        "textures":[{{"source":0}}]"#,
        PNG.len()
    );
    (data, views)
}

#[test]
fn reads_gltf_with_node_transforms_and_embedded_images() {
    use base64::Engine;
    let base64 = &base64::engine::general_purpose::STANDARD;
    let tmp = tempfile::tempdir().unwrap();
    let (data, body) = quad_buffer();
    // A parent translation and a child mirrored in x and scaled by 2.
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"translation":[10,0,0],"children":[1]}},{{"scale":[-2,2,2],"mesh":0}}],
        "buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{}"}}],
        "images":[{{"mimeType":"image/png","name":"skin","bufferView":3}}], {body}}}"#,
        data.len(),
        base64.encode(&data)
    );
    let source = put(tmp.path(), "q.gltf", json);
    let model = load::load(&source).unwrap();
    quad_checks(&model.mesh);
    let mesh = &model.mesh;
    assert!(mesh.positions.contains(&[8.0, 2.0, 0.0]) && mesh.positions.contains(&[10.0, 0.0, 0.0]), "{:?}", mesh.positions);
    // Mirroring keeps the front face: the normal still points to -z after flipping in x.
    for t in &mesh.triangles {
        let p = t.corners.map(|c| mesh.positions[c.p as usize]);
        let cross = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
        assert!(cross > 0.0, "winding flipped");
    }
    // The corner at glTF's (0,1) is OBJ's (0,0).
    for c in mesh.triangles.iter().flat_map(|t| t.corners) {
        if mesh.positions[c.p as usize] == [10.0, 0.0, 0.0] {
            assert_eq!(mesh.uvs[c.t as usize], [0.0, 0.0]);
        }
    }
    let chain = run(&source, 0.5, 2);
    assert_eq!(assert_references_resolve(&chain.folder), ["skin.png"]);
    assert_eq!(fs::read(chain.folder.join("skin.png")).unwrap(), PNG);
    let mtl = fs::read_to_string(chain.folder.join("q.mtl")).unwrap();
    assert!(mtl.contains("newmtl skin\nKd 1 0.5 0.25\nmap_Kd skin.png"), "{mtl}");
}

#[test]
fn a_skinned_gltf_mesh_ignores_its_node_transform() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, body) = quad_buffer();
    put(tmp.path(), "s.bin", &data);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],
        "nodes":[{{"mesh":0,"skin":0,"translation":[100,0,0]}},{{}}],"skins":[{{"joints":[1]}}],
        "buffers":[{{"byteLength":{},"uri":"s.bin"}}],"images":[{{"mimeType":"image/png","bufferView":3}}], {body}}}"#,
        data.len()
    );
    let mesh = load::load(&put(tmp.path(), "s.gltf", json)).unwrap().mesh;
    assert!(mesh.positions.iter().all(|p| p[0] <= 1.0), "{:?}", mesh.positions);
}

#[test]
fn reads_glb_and_gltf_with_external_files() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, body) = quad_buffer();
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "buffers":[{{"byteLength":{}}}],"images":[{{"mimeType":"image/png","bufferView":3}}], {body}}}"#,
        data.len()
    )
    .into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let mut bin = data.clone();
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let mut glb = Vec::new();
    glb.extend(b"glTF");
    for v in [2u32, (12 + 8 + json.len() + 8 + bin.len()) as u32, json.len() as u32] {
        glb.extend(v.to_le_bytes());
    }
    glb.extend(b"JSON");
    glb.extend(&json);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(&bin);
    let source = put(tmp.path(), "q.glb", glb);
    quad_checks(&load::load(&source).unwrap().mesh);
    let chain = run(&source, 0.5, 2);
    assert_eq!(assert_references_resolve(&chain.folder), ["q_tex0.png"]);

    // Buffer and image next to the .gltf, in a folder with a space (percent-encoded URI).
    put(tmp.path(), "my data/quad.bin", &data);
    put(tmp.path(), "my data/skin.png", PNG);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "buffers":[{{"byteLength":{},"uri":"my%20data/quad.bin"}}],"images":[{{"uri":"my%20data/skin.png"}}], {body}}}"#,
        data.len()
    );
    let source = put(tmp.path(), "e.gltf", json);
    let chain = run(&source, 0.5, 2);
    assert_eq!(chain.warnings.iter().filter(|w| !matches!(w, Warning::Stalled { .. })).count(), 0);
    let mtl = fs::read_to_string(chain.folder.join("e.mtl")).unwrap();
    assert!(mtl.contains("map_Kd my data/skin.png"), "{mtl}");
    assert!(chain.folder.join("my data/skin.png").is_file());
}

const FBX: &str = r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {
	FBXHeaderVersion: 1003
	FBXVersion: 7400
}
Objects:  {
	Geometry: 1000, "Geometry::quad", "Mesh" {
		Vertices: *12 {
			a: -1,-1,0,1,-1,0,1,1,0,-1,1,0
		}
		PolygonVertexIndex: *4 {
			a: 0,1,2,-4
		}
		LayerElementUV: 0 {
			Version: 101
			Name: "map1"
			MappingInformationType: "ByPolygonVertex"
			ReferenceInformationType: "IndexToDirect"
			UV: *8 {
				a: 0,0,1,0,1,1,0,1
			}
			UVIndex: *4 {
				a: 0,1,2,3
			}
		}
		LayerElementMaterial: 0 {
			Version: 101
			Name: ""
			MappingInformationType: "AllSame"
			ReferenceInformationType: "IndexToDirect"
			Materials: *1 {
				a: 0
			}
		}
		Layer: 0 {
			Version: 100
			LayerElement:  {
				Type: "LayerElementUV"
				TypedIndex: 0
			}
			LayerElement:  {
				Type: "LayerElementMaterial"
				TypedIndex: 0
			}
		}
	}
	Model: 2000, "Model::quad", "Mesh" {
		Version: 232
		Properties70:  {
			P: "Lcl Translation", "Lcl Translation", "", "A",5,0,0
		}
	}
	Material: 3000, "Material::skin", "" {
		Version: 102
		ShadingModel: "phong"
		Properties70:  {
			P: "DiffuseColor", "Color", "", "A",1,0.5,0.25
		}
	}
	Texture: 4000, "Texture::checker", "" {
		Type: "TextureVideoClip"
		FileName: "checker.png"
		RelativeFilename: "checker.png"
	}
}
Connections:  {
	C: "OO",2000,0
	C: "OO",1000,2000
	C: "OO",3000,2000
	C: "OP",4000,3000, "DiffuseColor"
}
"#;

#[test]
fn reads_fbx_with_its_transform_and_texture() {
    let tmp = tempfile::tempdir().unwrap();
    put(tmp.path(), "checker.png", PNG);
    let source = put(tmp.path(), "q.fbx", FBX);
    let model = load::load(&source).unwrap();
    quad_checks(&model.mesh);
    assert_eq!(model.mesh.uvs.len(), 4);
    assert!(model.mesh.positions.contains(&[4.0, -1.0, 0.0]), "{:?}", model.mesh.positions);
    assert_eq!(model.mesh.material_names, ["skin"]);
    let chain = run(&source, 0.5, 2);
    assert_eq!(assert_references_resolve(&chain.folder), ["checker.png"]);
}

#[test]
fn broken_files_are_errors_not_crashes() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, body) = quad_buffer();
    // Accessors reaching past a truncated buffer.
    let short = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "buffers":[{{"byteLength":4,"uri":"s.bin"}}],"images":[{{"mimeType":"image/png","bufferView":3}}], {body}}}"#
    );
    put(tmp.path(), "s.bin", &data[..4]);
    let mut binary_stl = vec![0u8; 80];
    binary_stl.extend(1_000_000u32.to_le_bytes());
    binary_stl.extend([1u8; 30]);
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("a.obj", b"v 0 0\nf 1 2 3\n".to_vec()),
        ("b.obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 0 1 9\n".to_vec()),
        ("c.obj", b"v nan 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec()),
        ("d.obj", vec![0xff, 0x00, 0xfe, 0x13, 0x37]),
        ("e.obj", b"".to_vec()),
        ("f.ply", b"ply\nformat ascii 1.0\nelement vertex 3\n".to_vec()),
        ("g.ply", b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n3 0 1 2\n".to_vec()),
        ("h.ply", b"ply\nformat binary_little_endian 1.0\nelement vertex 9\nproperty float x\nproperty float y\nproperty float z\nend_header\n\x01".to_vec()),
        ("i.stl", b"solid x\nfacet normal a b c\n".to_vec()),
        ("j.stl", binary_stl),
        ("k.off", b"OFF\n3 1 0\n0 0 0\n1 0 0\n".to_vec()),
        ("l.off", b"OFF\n3 1 0\n0 0 0\n1 0 0\n0 1 0\n3 0 1 7\n".to_vec()),
        ("m.off", b"PLY".to_vec()),
        ("n.gltf", b"{\"asset\":".to_vec()),
        ("o.gltf", short.into_bytes()),
        ("p.glb", b"glTF\x02\0\0\0\xff\xff\xff\xff".to_vec()),
        ("q.fbx", b"Kaydara FBX Binary  \0\x1a\0 garbage".to_vec()),
        ("r.fbx", b"not an fbx".to_vec()),
        ("s.xyz", b"0 0 0".to_vec()),
    ];
    for (name, data) in files {
        let source = put(tmp.path(), name, data);
        assert!(load::load(&source).is_err(), "{name} was accepted");
    }
    assert!(load::load(&tmp.path().join("missing.obj")).is_err());
}

#[test]
fn the_last_run_is_remembered_and_a_bad_file_falls_back() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    assert_eq!(crate::LastRun::load(&dir), crate::LastRun::default());
    let last = crate::LastRun { ratio: Some(0.3), levels: Some(4), output_dir: "D:\\out".into() };
    last.save(&dir).unwrap();
    assert_eq!(crate::LastRun::load(&dir), last);
    std::fs::write(dir.join("settings.json"), "{ not json").unwrap();
    assert_eq!(crate::LastRun::load(&dir), crate::LastRun::default());
}
