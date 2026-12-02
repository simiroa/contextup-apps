use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use ag_psd::psd::BooleanOperation;
use image::{Rgba, RgbaImage};

use crate::error::Code;
use crate::export::{self, Options, Outcome, Request, Warning};
use crate::fixtures::*;
use crate::psd::{self, Kind};
use crate::trace::{self, Preset, TraceSettings};
use crate::{rig, shapes, svg};

fn ring(size: u32) -> RgbaImage {
    // An opaque ring with a transparent hole and a transparent outside.
    let c = f64::from(size) / 2.0;
    RgbaImage::from_fn(size, size, |x, y| {
        let d = ((f64::from(x) + 0.5 - c).powi(2) + (f64::from(y) + 0.5 - c).powi(2)).sqrt();
        if d <= c * 0.8 && d >= c * 0.4 {
            Rgba(RED)
        } else {
            Rgba([0, 0, 0, 0])
        }
    })
}

fn rendered(image: &RgbaImage, settings: &TraceSettings) -> RgbaImage {
    let paths = trace::trace(image, settings).unwrap();
    render(&svg::plain(image.width(), image.height(), 1.0, &paths))
}

// ------------------------------------------------------------------------ tracing

#[test]
fn transparent_holes_and_surroundings_stay_empty() {
    for preset in [Preset::Logo, Preset::Photo, Preset::Pixel] {
        let image = ring(80);
        let out = rendered(&image, &TraceSettings::preset(preset));
        assert_eq!(out.get_pixel(40, 40)[3], 0, "{preset:?}: the hole stays empty");
        assert_eq!(out.get_pixel(1, 1)[3], 0, "{preset:?}: outside stays empty");
        assert!(coverage_mismatch(&image, &out) < 0.03, "{preset:?}: {}", coverage_mismatch(&image, &out));
        assert!(colour_difference(&image, &out) < 8.0, "{preset:?}: {}", colour_difference(&image, &out));
    }
}

/// Transparency in only a few rows: vtracer alone would paint it, the border makes it key it out.
#[test]
fn a_small_transparent_patch_is_not_filled_in() {
    let mut image = RgbaImage::from_pixel(60, 60, Rgba(BLUE));
    for y in 8..14 {
        for x in 8..14 {
            image.put_pixel(x, y, Rgba([0, 0, 0, 0]));
        }
    }
    let out = rendered(&image, &TraceSettings::default());
    assert_eq!(out.get_pixel(11, 11)[3], 0);
    assert_eq!(out.get_pixel(30, 30).0, BLUE);
    assert!(coverage_mismatch(&image, &out) < 0.01);
}

#[test]
fn an_opaque_picture_gives_exactly_what_vtracer_gives() {
    let image = RgbaImage::from_fn(64, 48, |x, y| match ((x / 16) + (y / 16)) % 3 {
        0 => Rgba(RED),
        1 => Rgba(BLUE),
        _ => Rgba(GREEN),
    });
    let ours = trace::trace(&image, &TraceSettings::default()).unwrap();
    let config = vtracer::Config { path_precision: Some(3), ..vtracer::Config::default() };
    let theirs = vtracer::convert(
        vtracer::ColorImage { pixels: image.as_raw().clone(), width: 64, height: 48 },
        config,
    )
    .unwrap()
    .to_string();
    assert!(ours.len() > 3);
    for path in &ours {
        let line = format!("d=\"{}\" fill=\"{}\" transform=\"translate({},{})\"", path.d, svg::hex(path.fill), path.x, path.y);
        assert!(theirs.contains(&line), "{line}");
    }
    assert_eq!(theirs.matches("<path").count(), ours.len());
}

#[test]
fn pixel_art_keeps_its_pixels() {
    // A checkerboard of single pixels plus blocks, in three colours.
    let image = RgbaImage::from_fn(16, 16, |x, y| match (x < 8, y < 8) {
        (true, true) => {
            if (x + y) % 2 == 0 {
                Rgba(RED)
            } else {
                Rgba(BLUE)
            }
        }
        (false, true) => Rgba(GREEN),
        (true, false) => Rgba([0, 0, 0, 0]),
        (false, false) => Rgba(RED),
    });
    let out = rendered(&image, &TraceSettings::preset(Preset::Pixel));
    let mut wrong = 0;
    for (a, b) in image.pixels().zip(out.pixels()) {
        let same = if a.0[3] == 0 { b.0[3] == 0 } else { a.0 == b.0 };
        wrong += usize::from(!same);
    }
    assert_eq!(wrong, 0, "{wrong} of 256 pixels changed");
}

#[test]
fn line_art_is_black_ink_only() {
    let mut image = RgbaImage::from_pixel(40, 40, Rgba([255, 255, 255, 255]));
    for x in 5..35 {
        for y in 18..22 {
            image.put_pixel(x, y, Rgba([60, 40, 40, 255]));
        }
    }
    let paths = trace::trace(&image, &TraceSettings::preset(Preset::Lineart)).unwrap();
    assert!(!paths.is_empty() && paths.iter().all(|p| p.fill == [0, 0, 0]));
    let out = render(&svg::plain(40, 40, 1.0, &paths));
    assert_eq!(out.get_pixel(20, 20).0, [0, 0, 0, 255]);
    assert_eq!(out.get_pixel(20, 5)[3], 0, "paper stays transparent");
}

/// Thin open arcs stay whole: vtracer's default splicing pinched some of them to a hairline.
#[test]
fn line_art_keeps_thin_arcs() {
    // Twelve 5 px arcs, each three quarters of a circle and starting 30 degrees further on.
    let image = RgbaImage::from_fn(700, 700, |x, y| {
        let (dx, dy) = (f64::from(x) - 350.0, f64::from(y) - 350.0);
        let (r, angle) = ((dx * dx + dy * dy).sqrt(), dy.atan2(dx).to_degrees().rem_euclid(360.0));
        let ink = (0..12).any(|i| {
            let radius = 290.0 - 20.0 * f64::from(i);
            r <= radius && r > radius - 5.0 && (angle - 30.0 * f64::from(i)).rem_euclid(360.0) <= 270.0
        });
        Rgba(if ink { [0, 0, 0, 255] } else { [255, 255, 255, 255] })
    });
    let paths = trace::trace(&image, &TraceSettings::preset(Preset::Lineart)).unwrap();
    let out = render(&svg::plain(700, 700, 1.0, &paths));
    // Ink with no traced ink within one pixel: edges may move by a pixel, strokes may not vanish.
    let covered = |x: u32, y: u32| {
        (x.saturating_sub(1)..=(x + 1).min(699)).any(|i| (y.saturating_sub(1)..=(y + 1).min(699)).any(|j| out.get_pixel(i, j)[3] >= 128))
    };
    let lost = image.enumerate_pixels().filter(|&(x, y, p)| p.0[0] == 0 && !covered(x, y)).count();
    assert!(lost == 0, "{lost} ink pixels have no line near them");
}

#[test]
fn tiny_and_empty_pictures_do_not_crash() {
    let sizes = [(1, 1), (1, 40), (40, 1), (2, 2), (3, 7)];
    for preset in [Preset::Logo, Preset::Photo, Preset::Lineart, Preset::Pixel] {
        let settings = TraceSettings::preset(preset);
        for (w, h) in sizes {
            for colour in [Rgba(RED), Rgba([0, 0, 0, 255]), Rgba([0, 0, 0, 0])] {
                let paths = trace::trace(&RgbaImage::from_pixel(w, h, colour), &settings).unwrap();
                assert!(colour[3] > 0 || paths.is_empty());
            }
            let mut half = RgbaImage::from_pixel(w, h, Rgba(BLUE));
            half.put_pixel(0, 0, Rgba([0, 0, 0, 0]));
            trace::trace(&half, &settings).unwrap();
        }
    }
}

// ------------------------------------------------------------------------ reading

fn names(doc: &psd::Document, ids: &[usize]) -> Vec<String> {
    ids.iter().map(|&id| doc.node(id).unwrap().name.clone()).collect()
}

#[test]
fn reads_the_tree_and_chooses_what_shows() {
    let bytes = psd(
        40,
        30,
        vec![
            solid("Background", rect(0, 0, 40, 30), GREEN),
            hidden(solid("Draft", rect(0, 0, 10, 10), RED)),
            hidden(group("Old", vec![solid("Inside old", rect(0, 0, 5, 5), RED)])),
            group("캐릭터", vec![solid("몸", rect(5, 5, 25, 25), BLUE), clipped(solid("Shade", rect(5, 15, 30, 28), RED))]),
            hidden(solid("Hidden base", rect(0, 0, 8, 8), RED)),
            clipped(solid("On hidden", rect(0, 0, 8, 8), BLUE)),
        ],
    );
    let doc = psd::parse(&bytes).unwrap();
    assert_eq!((doc.width, doc.height, doc.flat.is_none()), (40, 30, true));
    let tree: Vec<(&str, Kind)> = (0..doc.len()).map(|id| doc.node(id).unwrap()).map(|n| (n.name.as_str(), n.kind)).collect();
    assert_eq!(
        tree,
        [
            ("Background", Kind::Pixels),
            ("Draft", Kind::Pixels),
            ("Old", Kind::Group),
            ("Inside old", Kind::Pixels),
            ("캐릭터", Kind::Group),
            ("몸", Kind::Pixels),
            ("Shade", Kind::Pixels),
            ("Hidden base", Kind::Pixels),
            ("On hidden", Kind::Pixels),
        ]
    );
    assert_eq!(names(&doc, &doc.default_selection()), ["Background", "몸", "Shade"]);
    assert_eq!(doc.node(4).unwrap().rect, rect(5, 5, 30, 28), "a group covers its children");
}

/// 1.0.3 composited a clipped layer on its own, which came out fully transparent.
#[test]
fn a_clipped_layer_is_cut_to_the_layer_below() {
    let bytes = psd(
        40,
        40,
        vec![solid("Base", rect(10, 10, 30, 30), BLUE), clipped(solid("Shade", rect(0, 20, 40, 40), RED))],
    );
    let doc = psd::parse(&bytes).unwrap();
    let shade = doc.render(1).unwrap().unwrap();
    assert_eq!(shade.rect, rect(0, 20, 40, 40));
    // Opaque only where it overlaps the base: x 10..30, y 20..30 of the canvas.
    let opaque: Vec<(u32, u32)> = shade.image.enumerate_pixels().filter(|p| p.2[3] > 0).map(|p| (p.0, p.1)).collect();
    assert_eq!(opaque.len(), 20 * 10);
    assert!(opaque.iter().all(|&(x, y)| (10..30).contains(&x) && y < 10));
}

#[test]
fn masks_apply_with_their_default_colour_and_group_masks_reach_children() {
    // A 10x10 mask: left half white, right half black; outside the mask rectangle black.
    let layer = masked(solid("A", rect(0, 0, 20, 20), RED), rect(0, 0, 10, 10), 0, |x, _| if x < 5 { 255 } else { 0 });
    // A group mask that keeps only rows 0..4 (default black outside).
    let mut cut = group("G", vec![layer]);
    cut = masked(cut, rect(0, 0, 20, 4), 0, |_, _| 255);
    let doc = psd::parse(&psd(20, 20, vec![cut])).unwrap();
    let image = doc.render(1).unwrap().unwrap().image;
    let alpha = |x, y| image.get_pixel(x, y)[3];
    assert_eq!((alpha(2, 2), alpha(7, 2), alpha(15, 2), alpha(2, 7)), (255, 0, 0, 0));

    // The default colour white: outside the mask stays visible.
    let layer = masked(solid("B", rect(0, 0, 20, 20), RED), rect(0, 0, 10, 10), 255, |_, _| 128);
    let doc = psd::parse(&psd(20, 20, vec![layer])).unwrap();
    let image = doc.render(0).unwrap().unwrap().image;
    assert_eq!((image.get_pixel(5, 5)[3], image.get_pixel(15, 15)[3]), (128, 255));
}

/// The vendored ag-psd keeps vector masks (0.3.0 dropped every one of them).
#[test]
fn vector_masks_survive_reading_and_solid_shapes_become_their_own_path() {
    let (w, h) = (100, 80);
    let area = rect(20, 10, 80, 70);
    // Photoshop stores the shape's pixels too; draw them with the same circle.
    let pixels = RgbaImage::from_fn(60, 60, |x, y| {
        let d = ((f64::from(x) + 0.5 - 30.0).powi(2) + (f64::from(y) + 0.5 - 30.0).powi(2)).sqrt();
        Rgba([10, 120, 240, if d <= 30.0 { 255 } else { 0 }])
    });
    let bytes = psd(w, h, vec![shape("Circle", area, &pixels, [10, 120, 240], vec![circle(50.0, 40.0, 30.0, w, h)])]);
    let doc = psd::parse(&bytes).unwrap();
    let node = doc.node(0).unwrap();
    assert_eq!(node.kind, Kind::Shape);
    assert_eq!(node.layer.additional_info.vector_mask.as_ref().unwrap().paths[0].knots.len(), 4);

    let paths = shapes::direct(&doc, node).expect("a plain solid shape");
    assert_eq!((paths.len(), paths[0].fill, paths[0].even_odd), (1, [10, 120, 240], true));
    let out = render(&svg::plain(60, 60, 1.0, &paths));
    assert!(coverage_mismatch(&pixels, &out) < 0.01, "{}", coverage_mismatch(&pixels, &out));
}

#[test]
fn shapes_that_cannot_be_written_as_one_path_are_traced() {
    let (w, h) = (40, 40);
    let area = rect(0, 0, 40, 40);
    let image = RgbaImage::from_pixel(40, 40, Rgba(RED));
    let square = |op| polygon(&[(5.0, 5.0), (35.0, 5.0), (35.0, 35.0), (5.0, 35.0)], w, h, op);
    let layer = shape("Two", area, &image, [1, 2, 3], vec![square(Some(BooleanOperation::Combine)), square(Some(BooleanOperation::Subtract))]);
    let doc = psd::parse(&psd(w, h, vec![layer])).unwrap();
    assert!(shapes::direct(&doc, doc.node(0).unwrap()).is_none());
    // The same shape with a hand-drawn mask on top is traced too.
    let layer = shape("Masked", area, &image, [1, 2, 3], vec![square(None)]);
    let layer = masked(layer, area, 255, |_, _| 255);
    let doc = psd::parse(&psd(w, h, vec![layer])).unwrap();
    assert!(shapes::direct(&doc, doc.node(0).unwrap()).is_none());
}

#[test]
fn psb_and_16_bit_files_read_like_8_bit_psd() {
    let layers = || vec![solid("Background", rect(0, 0, 30, 20), GREEN), group("G", vec![solid("A", rect(4, 4, 14, 14), BLUE)])];
    let plain = psd::parse(&psd(30, 20, layers())).unwrap();
    for (depth, psb) in [(8, true), (16, false), (16, true)] {
        let bytes = encode(30, 20, layers(), depth, psb);
        assert_eq!(bytes[5], if psb { 2 } else { 1 });
        let doc = psd::parse(&bytes).unwrap();
        assert_eq!(doc.len(), plain.len(), "{depth} {psb}");
        for id in [0, 2] {
            let (a, b) = (plain.render(id).unwrap().unwrap(), doc.render(id).unwrap().unwrap());
            assert_eq!((a.rect, a.image.into_raw()), (b.rect, b.image.into_raw()), "{depth} {psb} {id}");
        }
    }
}

#[test]
fn an_embedded_profile_is_converted_to_srgb() {
    let icc = moxcms::ColorProfile::new_adobe_rgb().encode().unwrap();
    let bytes = psd(8, 8, vec![solid("A", rect(0, 0, 8, 8), [100, 200, 50, 255])]);
    let tagged = with_icc(&bytes, &icc);
    let doc = psd::parse(&tagged).unwrap();
    assert!(doc.icc.is_active());
    let pixel = doc.render(0).unwrap().unwrap().image.get_pixel(0, 0).0;
    // Adobe RGB (100, 200, 50) is a more saturated, yellower green in sRGB numbers.
    assert!(pixel[0] < 90 && pixel[1] > 200 && pixel[3] == 255, "{pixel:?}");
    let untouched = psd::parse(&bytes).unwrap().render(0).unwrap().unwrap().image.get_pixel(0, 0).0;
    assert_eq!(untouched, [100, 200, 50, 255]);
}

#[test]
fn colour_modes_that_cannot_be_converted_are_refused() {
    let bytes = psd(4, 4, vec![solid("A", rect(0, 0, 4, 4), RED)]);
    let patched = |at: usize, value: u16| {
        let mut copy = bytes.clone();
        copy[at..at + 2].copy_from_slice(&value.to_be_bytes());
        psd::parse(&copy).err().expect("refused").code
    };
    assert_eq!(patched(24, 4), Code::Cmyk);
    assert_eq!(patched(24, 8), Code::Duotone);
    assert_eq!(patched(24, 9), Code::ColorMode);
    assert_eq!(patched(22, 32), Code::Depth32);
    assert_eq!(psd::parse(b"not a psd").err().unwrap().code, Code::Read);
}

/// Cut-off and damaged files must be errors: the release build aborts on a panic.
#[test]
fn damaged_files_are_errors_not_panics() {
    let (w, h) = (60, 40);
    let image = RgbaImage::from_pixel(20, 20, Rgba(RED));
    let layers = vec![
        solid("Background", rect(0, 0, 60, 40), GREEN),
        group("G", vec![masked(solid("A", rect(4, 4, 24, 24), BLUE), rect(0, 0, 30, 30), 0, |_, _| 200)]),
        shape("S", rect(10, 10, 30, 30), &image, [9, 9, 9], vec![circle(20.0, 20.0, 10.0, w, h)]),
    ];
    let bytes = psd(w, h, layers);
    let read = |data: &[u8]| {
        if let Ok(doc) = psd::parse(data) {
            for id in 0..doc.len() {
                let _ = doc.render(id);
            }
        }
    };
    for end in (0..bytes.len()).step_by(7) {
        read(&bytes[..end]);
    }
    // Flip bytes throughout the layer records.
    for at in (26..bytes.len()).step_by(11) {
        for value in [0x00, 0x7f, 0xff] {
            let mut copy = bytes.clone();
            copy[at] = value;
            read(&copy);
        }
    }
}

// ------------------------------------------------------------------------ export

fn run(path: &Path, options: &Options, selected: Option<Vec<usize>>, out: Option<&Path>) -> crate::error::Result<export::Written> {
    let request = Request { path: path.into(), selected };
    match export::run(&request, options, out, &export::RIG_KO, &AtomicBool::new(false), &mut |_, _| {})? {
        Outcome::Done(written) => Ok(written),
        Outcome::Cancelled => panic!("cancelled"),
    }
}

fn character() -> Vec<u8> {
    let arm = solid("L_Forearm", rect(2, 20, 12, 44), [180, 140, 100, 255]);
    let mut shadow = solid("Shadow \"soft\" & <x>", rect(10, 40, 50, 48), [40, 40, 40, 255]);
    shadow.opacity = Some(0.5);
    shadow.blend_mode = Some(ag_psd::psd::BlendMode::LinearBurn);
    psd(
        60,
        50,
        vec![
            shadow,
            group("Body parts", vec![solid("body", rect(15, 20, 45, 45), BLUE), arm]),
            solid("head", rect(20, 2, 40, 20), RED),
            hidden(solid("guide", rect(0, 0, 60, 50), GREEN)),
        ],
    )
}

fn read(folder: &Path, file: &str) -> String {
    fs::read_to_string(folder.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

#[test]
fn a_layered_psd_writes_layers_the_tree_and_the_rig() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("hero 캐릭터.psd");
    fs::write(&source, character()).unwrap();
    let options = Options { rig: true, ..Options::default() };
    let written = run(&source, &options, None, None).unwrap();
    let folder = written.folder.clone();
    assert_eq!(folder, dir.path().join("hero 캐릭터_vector"));
    assert_eq!(written.layers, 4);
    assert_eq!(written.warnings, [Warning::BlendModes { count: 1 }]);

    let mut files: Vec<String> = fs::read_dir(folder.join("png")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["000_Shadow _soft_ & _x_.png", "001_body.png", "002_L_Forearm.png", "003_head.png"]);
    // The PNG is the layer at its own size, with its opacity.
    let shadow = image::open(folder.join("png/000_Shadow _soft_ & _x_.png")).unwrap().into_rgba8();
    assert_eq!((shadow.dimensions(), shadow.get_pixel(0, 0)[3]), ((40, 8), 128));

    let manifest: serde_json::Value = serde_json::from_str(&read(&folder, "layers.json")).unwrap();
    assert_eq!((manifest["CanvasWidth"].as_u64(), manifest["CanvasHeight"].as_u64()), (Some(60), Some(50)));
    let arm = &manifest["Layers"][2];
    assert_eq!(arm["Name"], "L_Forearm");
    assert_eq!(arm["RelativePath"], "png/002_L_Forearm.png");
    assert_eq!(arm["Svg"], "svg/002_L_Forearm.svg");
    assert_eq!((arm["X"].as_i64(), arm["Y"].as_i64(), arm["Width"].as_u64(), arm["Height"].as_u64()), (Some(2), Some(20), Some(10), Some(24)));
    assert_eq!(arm["Group"], serde_json::json!(["Body parts"]));
    assert_eq!(arm["DuikName"], "L Forearm");
    assert_eq!(arm["Anchor"], serde_json::json!({ "X": 7.0, "Y": 22.4 }));

    let layer = render(&read(&folder, "svg/002_L_Forearm.svg"));
    assert_eq!(layer.dimensions(), (10, 24));
    assert_eq!(layer.get_pixel(5, 12).0, [180, 140, 100, 255]);

    let combined = read(&folder, "hero 캐릭터.svg");
    assert!(combined.contains("<g id=\"g001_Body_parts\" data-name=\"Body parts\">"), "{combined}");
    assert!(combined.contains("data-name=\"Shadow &quot;soft&quot; &amp; &lt;x&gt;\""));
    assert!(combined.contains("data-duik=\"Head\""));
    assert!(!combined.contains("guide"), "hidden layers are not exported unless chosen");
    let picture = render(&combined);
    assert_eq!(picture.dimensions(), (60, 50));
    assert_eq!(picture.get_pixel(30, 10).0, RED);
    assert_eq!(picture.get_pixel(30, 30).0, BLUE);
    assert_eq!(picture.get_pixel(7, 30).0, [180, 140, 100, 255]);
    assert_eq!(picture.get_pixel(48, 47)[3], 128, "the shadow keeps its opacity");
    assert_eq!(picture.get_pixel(55, 5)[3], 0);

    let script = read(&folder, "hero 캐릭터_rig.jsx");
    assert!(script.is_ascii(), "ExtendScript must not depend on the code page");
    assert!(script.contains("\\uce90\\ub9ad\\ud130"), "the Korean comp name is escaped");
    assert!(script.contains("\"name\":\"L_Forearm\""));
    assert!(script.contains("comp.layers.addShape()"));
    assert!(script.contains(", 60, 50, 1, 10, 24)"));

    // A second run never overwrites the first.
    assert_eq!(run(&source, &options, None, None).unwrap().folder, dir.path().join("hero 캐릭터_vector_01"));
}

#[test]
fn only_the_chosen_outputs_and_layers_are_written() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.psb");
    fs::write(&source, encode(60, 50, vec![solid("one", rect(0, 0, 10, 10), RED), solid("two", rect(10, 10, 20, 20), BLUE)], 8, true)).unwrap();
    let out = dir.path().join("elsewhere");
    let png_only = Options { svg_layers: false, combined_svg: false, ..Options::default() };
    let written = run(&source, &png_only, Some(vec![1]), Some(&out)).unwrap();
    assert_eq!(written.folder, out.join("a_vector"));
    let mut entries: Vec<String> = fs::read_dir(&written.folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    entries.sort();
    assert_eq!(entries, ["layers.json", "png"]);
    assert_eq!(fs::read_dir(written.folder.join("png")).unwrap().count(), 1);

    let combined_only = Options { png_layers: false, svg_layers: false, ..Options::default() };
    let written = run(&source, &combined_only, None, Some(&out)).unwrap();
    let entries: Vec<String> = fs::read_dir(&written.folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    assert_eq!(entries, ["a.svg"]);

    let nothing = Options { png_layers: false, svg_layers: false, combined_svg: false, ..Options::default() };
    assert_eq!(run(&source, &nothing, None, Some(&out)).err().unwrap().code, Code::NoOutputs);
    assert_eq!(run(&source, &Options::default(), Some(vec![]), Some(&out)).err().unwrap().code, Code::Empty);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2, "failed runs leave nothing behind");
}

#[test]
fn pictures_give_one_svg_and_can_drop_a_solid_background() {
    let dir = tempfile::tempdir().unwrap();
    let mut image = RgbaImage::from_pixel(50, 50, Rgba([255, 255, 255, 255]));
    for y in 10..40 {
        for x in 10..40 {
            image.put_pixel(x, y, Rgba(BLUE));
        }
    }
    for name in ["logo.png", "logo.bmp", "logo.tiff", "logo.gif", "logo.webp"] {
        let source = dir.path().join(name);
        image.save(&source).unwrap();
        let written = run(&source, &Options::default(), None, None).unwrap();
        let svg = render(&read(&written.folder, "logo.svg"));
        assert_eq!(svg.get_pixel(25, 25).0, BLUE, "{name}");
        assert_eq!(svg.get_pixel(2, 2)[3], 255, "{name}: the background is kept");
        fs::remove_dir_all(written.folder).unwrap();
    }

    let source = dir.path().join("logo.jpg");
    image::DynamicImage::ImageRgba8(image.clone()).into_rgb8().save(&source).unwrap();
    let options = Options { remove_background: true, ..Options::default() };
    let written = run(&source, &options, None, None).unwrap();
    let svg = render(&read(&written.folder, "logo.svg"));
    assert_eq!(svg.get_pixel(2, 2)[3], 0);
    assert_eq!(svg.get_pixel(25, 25)[3], 255);
    assert!(written.warnings.is_empty());

    let broken = dir.path().join("broken.png");
    fs::write(&broken, b"nope").unwrap();
    assert_eq!(run(&broken, &Options::default(), None, None).err().unwrap().code, Code::Read);
    assert!(!dir.path().join("broken_vector").exists());
}

#[test]
fn a_psd_without_layers_is_treated_as_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    let image = RgbaImage::from_fn(20, 10, |x, _| Rgba(if x < 10 { RED } else { BLUE }));
    let document = ag_psd::psd::Psd {
        width: 20.0,
        height: 10.0,
        image_data: Some(ag_psd::psd::PixelData { width: 20, height: 10, data: image.into_raw() }),
        ..Default::default()
    };
    let source = dir.path().join("flat.psd");
    fs::write(&source, ag_psd::write_psd(&document, &Default::default())).unwrap();
    assert!(psd::open(&source).unwrap().flat.is_some());
    let written = run(&source, &Options::default(), None, None).unwrap();
    assert_eq!(written.layers, 0);
    let svg = render(&read(&written.folder, "flat.svg"));
    assert_eq!((svg.get_pixel(2, 2).0, svg.get_pixel(17, 5).0), (RED, BLUE));
}

#[test]
fn cancelling_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("a.psd");
    fs::write(&source, character()).unwrap();
    let cancel = AtomicBool::new(false);
    let request = Request { path: source, selected: None };
    let mut seen = 0;
    let outcome = export::run(&request, &Options::default(), None, &export::RIG_EN, &cancel, &mut |_, _| {
        seen += 1;
        if seen == 2 {
            cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    })
    .unwrap();
    assert!(matches!(outcome, Outcome::Cancelled));
    assert!(!dir.path().join("a_vector").exists());
}

/// A noisy picture takes vtracer seconds, and cancelling must not wait for it.
#[test]
fn cancel_does_not_wait_for_the_tracer() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("noise.png");
    let mut seed = 7u32;
    RgbaImage::from_fn(500, 500, |_, _| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let [_, r, g, b] = seed.to_be_bytes();
        Rgba([r, g, b, 255])
    })
    .save(&source)
    .unwrap();
    let cancel = AtomicBool::new(false);
    let request = Request { path: source, selected: None };
    let mut asked = std::time::Instant::now();
    let outcome = export::run(&request, &Options::default(), None, &export::RIG_EN, &cancel, &mut |_, _| {
        // The first progress report comes just before tracing starts.
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        asked = std::time::Instant::now();
    })
    .unwrap();
    assert!(matches!(outcome, Outcome::Cancelled));
    assert!(asked.elapsed() < std::time::Duration::from_secs(2), "{:?}", asked.elapsed());
    assert!(!dir.path().join("noise_vector").exists());
}

// ------------------------------------------------------------------------ rigging

#[test]
fn anchors_follow_the_longest_body_part_name_and_the_side() {
    let at = |name: &str| rig::anchor(name, rect(10, 100, 30, 200));
    let duik = |name: &str| at(name).duik;
    assert_eq!(duik("head").as_deref(), Some("Head"));
    assert_eq!((at("Head").x, at("Head").y), (20.0, 180.0));
    // 1.0.3 read these as "arm" or "leg" and gave them no Duik name.
    assert_eq!(duik("forearm_L").as_deref(), Some("L Forearm"));
    assert_eq!(duik("Upper Leg R").as_deref(), Some("R Thigh"));
    assert_eq!(duik("upper-arm left").as_deref(), Some("L Arm"));
    assert_eq!(duik("handR").as_deref(), Some("R Hand"));
    // 1.0.3 gave a side to any name ending in l or r.
    assert_eq!(duik("shoulder").as_deref(), Some("Shoulder"));
    assert_eq!(at("tail").duik, None);
    assert_eq!(duik("L_foot").as_deref(), Some("L Foot"));
    assert_eq!((at("background").x, at("background").y), (20.0, 150.0));
}

#[test]
fn path_data_becomes_after_effects_vertices_and_tangents() {
    let paths = rig::ae_paths("M0 0 C1 0 2 1 2 2 L0 2 Z M5 5 L6 5 L6 6 Z ", 10.0, 20.0).unwrap();
    assert_eq!(paths.len(), 2);
    assert_eq!(paths[0].vertices, [[10.0, 20.0], [12.0, 22.0], [10.0, 22.0]]);
    assert_eq!(paths[0].out_tangents[0], [1.0, 0.0]);
    assert_eq!(paths[0].in_tangents[1], [0.0, -1.0]);
    assert!(paths[0].closed && paths[1].closed);
    // A curve back to the start is merged into the first vertex.
    let loop_back = rig::ae_paths("M0 0 C4 0 4 4 0 4 C-4 4 -4 0 0 0 Z", 0.0, 0.0).unwrap();
    assert_eq!(loop_back[0].vertices.len(), 2);
    assert_eq!(loop_back[0].in_tangents[0], [-4.0, 0.0]);
    assert!(rig::ae_paths("M0 0 Q1 1 2 2", 0.0, 0.0).is_err());
}

/// Every path vtracer writes, in every mode, parses for After Effects.
#[test]
fn traced_paths_parse_for_after_effects() {
    let image = RgbaImage::from_fn(64, 64, |x, y| {
        let wave = ((f64::from(x) / 7.0).sin() * 10.0 + 32.0) as u32;
        if y > wave {
            Rgba([(x * 4) as u8, 80, (y * 4) as u8, 255])
        } else if (x as i32 - 20).pow(2) + (y as i32 - 12).pow(2) < 64 {
            Rgba(RED)
        } else {
            Rgba([0, 0, 0, 0])
        }
    });
    for preset in [Preset::Logo, Preset::Photo, Preset::Lineart, Preset::Pixel] {
        for curve in [trace::Curve::Spline, trace::Curve::Polygon, trace::Curve::Pixel] {
            let settings = TraceSettings { curve, ..TraceSettings::preset(preset) };
            for path in trace::trace(&image, &settings).unwrap() {
                let parsed = rig::ae_paths(&path.d, path.x, path.y).unwrap_or_else(|e| panic!("{preset:?} {curve:?}: {e} in {}", path.d));
                assert!(parsed.iter().all(|p| p.closed && p.vertices.len() >= 2), "{}", path.d);
            }
        }
    }
}
