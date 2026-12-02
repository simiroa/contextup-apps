//! Checks against real PSD/PSB files, which are not in the repository. Files are only read.
//!
//! `VECTORIZER_FILES=<list.txt>` (one path per line) selects them:
//!
//! - `real_layers_read` parses and renders every layer; with `VECTORIZER_DUMP=<folder>` it also
//!   writes each layer as raw RGBA plus an index for comparing with another reader.
//! - `real_files_cut_short_are_errors` reads cut-off copies in memory. Run it with `--release`,
//!   the profile the app ships in.

use std::fmt::Write as _;
use std::panic;
use std::path::PathBuf;

use crate::fixtures::{coverage_mismatch, render};
use crate::{psd, shapes, svg};

fn files() -> Vec<PathBuf> {
    let list = std::env::var("VECTORIZER_FILES").expect("VECTORIZER_FILES=<list of PSD paths>");
    std::fs::read_to_string(list)
        .unwrap()
        .lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[test]
#[ignore]
fn real_layers_read() {
    let dump = std::env::var_os("VECTORIZER_DUMP").map(PathBuf::from);
    let (mut files_ok, mut layers, mut shapes_direct, mut worst) = (0, 0, 0, 0.0f64);
    let mut refused: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for (number, path) in files().iter().enumerate() {
        let result = panic::catch_unwind(|| -> Result<(usize, usize, f64, String), crate::error::Error> {
            let doc = psd::open(path)?;
            let mut index = String::new();
            let (mut count, mut direct, mut mismatch) = (0, 0, 0.0f64);
            for id in 0..doc.len() {
                let node = doc.node(id).unwrap();
                let Some(layer) = doc.render(id)? else { continue };
                count += 1;
                if let Some(paths) = shapes::direct(&doc, node) {
                    // The drawn path against the pixels Photoshop stored for the shape.
                    direct += 1;
                    let drawn = render(&svg::plain(layer.rect.width(), layer.rect.height(), 1.0, &paths));
                    mismatch = mismatch.max(coverage_mismatch(&layer.image, &drawn));
                }
                if let Some(dir) = &dump {
                    let r = layer.rect;
                    let name = format!("{number}_{id}.rgba");
                    std::fs::write(dir.join(&name), layer.image.as_raw()).map_err(crate::error::Error::write)?;
                    let _ = writeln!(index, "{number}\t{id}\t{}\t{}\t{}\t{}\t{name}", r.left, r.top, r.width(), r.height());
                }
            }
            Ok((count, direct, mismatch, index))
        });
        match result {
            Ok(Ok((count, direct, mismatch, index))) => {
                files_ok += 1;
                layers += count;
                shapes_direct += direct;
                worst = worst.max(mismatch);
                if mismatch > 0.02 {
                    println!("shape mismatch {mismatch:.4}: {}", path.display());
                }
                if let Some(dir) = &dump {
                    let mut all = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("index.tsv")).unwrap();
                    std::io::Write::write_all(&mut all, index.as_bytes()).unwrap();
                }
            }
            Ok(Err(e)) => refused.push(format!("{:?}: {}", e.code, path.display())),
            Err(_) => failures.push(path.display().to_string()),
        }
    }
    println!("read {files_ok} files, {layers} layers; {shapes_direct} shapes written as paths (worst coverage mismatch {worst:.4})");
    println!("refused {}:", refused.len());
    for line in &refused {
        println!("  {line}");
    }
    assert!(failures.is_empty(), "panicked on: {failures:?}");
}

#[test]
#[ignore]
fn real_files_cut_short_are_errors() {
    let mut panics = Vec::new();
    let mut tried = 0;
    for path in files() {
        let bytes = std::fs::read(&path).unwrap();
        let read = |data: &[u8]| {
            if let Ok(doc) = psd::parse(data) {
                for id in 0..doc.len() {
                    let _ = doc.render(id);
                }
            }
        };
        let mut cases: Vec<(String, Vec<u8>)> = Vec::new();
        for part in 1..24 {
            let end = bytes.len() * part / 24;
            cases.push((format!("cut at {end}"), bytes[..end].to_vec()));
        }
        // Damaged bytes in the layer records near the start and elsewhere.
        for part in 1..40 {
            let at = 26 + (bytes.len().min(200_000) - 26) * part / 40;
            let mut copy = bytes.clone();
            copy[at..(at + 4).min(bytes.len())].fill(if part % 2 == 0 { 0xff } else { 0x7f });
            cases.push((format!("damaged at {at}"), copy));
        }
        for (label, data) in cases {
            tried += 1;
            if panic::catch_unwind(|| read(&data)).is_err() {
                panics.push(format!("{} ({label})", path.display()));
            }
        }
    }
    println!("tried {tried} damaged copies");
    assert!(panics.is_empty(), "panicked: {panics:#?}");
}
