//! The one-time import of VersusUp 2 projects (`%APPDATA%\Contexthub\VersusUp\projects`).
//! The old files are only ever read.
//!
//! Each project becomes a user template (its criteria), library products and a comparison. The
//! old app had no absolute scales, so each number's scale is taken from the range of its values.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::error::{Error, Result};
use super::model::{
    Comparison, Group, Label, Product, Source, Spec, SpecType, SpecValue, Template, Usage, MAX_COMPARED, MY_USAGE, SCHEMA,
};
use super::store::{self, new_id, read_json, slug, Library};
use super::units;

const EXTENSION: &str = ".versusup.json";
const GROUP: &str = "imported";
const USAGE: &str = "imported";

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// Set once projects have been imported; the offer never comes back.
    done: bool,
    dismissed: bool,
    files: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub projects: usize,
    pub products: usize,
    /// "<file>: <why>" for each project that could not be read.
    pub failed: Vec<String>,
}

pub fn legacy_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Contexthub").join("VersusUp").join("projects"))
}

fn legacy_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().ends_with(EXTENSION)))
        .collect();
    files.sort();
    files
}

fn state_path(library: &Library) -> PathBuf {
    library.root().join("import.json")
}

fn state(library: &Library) -> State {
    read_json(&state_path(library)).unwrap_or_default()
}

/// How many old projects to offer; none once imported or declined.
pub fn pending(library: &Library, dir: &Path) -> usize {
    let state = state(library);
    if state.done || state.dismissed {
        return 0;
    }
    legacy_files(dir).len()
}

pub fn dismiss(library: &Library) -> Result<()> {
    let mut state = state(library);
    state.dismissed = true;
    library.write_json(&state_path(library), &state)
}

pub fn run(library: &Library, dir: &Path) -> Result<Report> {
    let mut state = state(library);
    if state.done {
        return Ok(Report::default());
    }
    let mut report = Report::default();
    for path in legacy_files(dir) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if state.files.contains(&name) {
            continue;
        }
        match import_project(library, &path) {
            Ok(products) => {
                report.projects += 1;
                report.products += products;
                state.files.push(name);
            }
            Err(e) => {
                log::warn!("could not import {name}: {e}");
                report.failed.push(format!("{name}: {}", e.detail));
            }
        }
    }
    // When nothing could be read, keep offering so it can be tried again.
    state.done = report.projects > 0 || report.failed.is_empty();
    library.write_json(&state_path(library), &state)?;
    Ok(report)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("").trim()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A cell as text, whether the old file stored it as a string or a number.
fn cell_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn unique(base: &str, taken: &mut HashSet<String>) -> String {
    let mut id = base.to_string();
    let mut n = 2;
    while !taken.insert(id.clone()) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// `[worst, best]` from the values a criterion had. With one value (or all equal) the range runs
/// from zero to twice that value, so it scores in the middle.
fn derive_scale(values: &[f64], lower_is_better: bool) -> [f64; 2] {
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (low, high) = if values.is_empty() {
        (0.0, 100.0)
    } else if high > low {
        (low, high)
    } else if low > 0.0 {
        (0.0, low * 2.0)
    } else if low < 0.0 {
        (low * 2.0, 0.0)
    } else {
        (0.0, 1.0)
    };
    if lower_is_better {
        [high, low]
    } else {
        [low, high]
    }
}

struct Criterion {
    old_id: String,
    spec: Spec,
    weight: f64,
    lower_is_better: bool,
}

fn import_project(library: &Library, path: &Path) -> Result<usize> {
    let payload: Value = read_json(path)?;
    if payload.get("criteria").and_then(Value::as_array).is_none() && payload.get("products").and_then(Value::as_array).is_none() {
        return Err(Error::new("bad_json", "not a VersusUp project"));
    }
    let project = payload.get("project").cloned().unwrap_or(Value::Null);
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    let mut name: String = text(&project, "name").chars().take(100).collect();
    if name.is_empty() {
        name = file.trim_end_matches(EXTENSION).to_string();
    }
    let created = Some(text(&project, "created_at")).filter(|s| !s.is_empty()).map_or_else(store::now, String::from);
    let updated = Some(text(&project, "updated_at")).filter(|s| !s.is_empty()).map_or_else(store::now, String::from);

    let cells: HashMap<(String, String), String> = list(&payload, "cells")
        .iter()
        .map(|c| ((text(c, "product_id").to_string(), text(c, "criterion_id").to_string()), c.get("value").map(cell_text).unwrap_or_default()))
        .filter(|(_, v)| !v.is_empty())
        .collect();

    let mut spec_ids = HashSet::new();
    let mut criteria = Vec::new();
    for (n, c) in list(&payload, "criteria").iter().enumerate() {
        let old_id = text(c, "id").to_string();
        let mut label: String = text(c, "label").chars().take(60).collect();
        if label.is_empty() {
            label = format!("Criterion {}", n + 1);
        }
        let base = Some(slug(&label)).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("c{}", n + 1));
        let number = text(c, "type") != "text";
        let unit = units::canonical_unit(text(c, "unit"));
        let lower_is_better = text(c, "direction") == "low";
        let values: Vec<f64> = cells
            .iter()
            .filter(|((_, criterion), _)| *criterion == old_id)
            .filter_map(|(_, v)| units::parse_number(v, &unit).ok())
            .collect();
        let included = c.get("include_in_score").and_then(Value::as_bool).unwrap_or(number);
        let weight = c.get("weight").and_then(Value::as_f64).unwrap_or(1.0);
        criteria.push(Criterion {
            old_id,
            weight: if number && included && weight.is_finite() && weight > 0.0 { weight } else { 0.0 },
            lower_is_better,
            spec: Spec {
                id: unique(&base, &mut spec_ids),
                group: GROUP.into(),
                label: Label::both(&label),
                kind: if number { SpecType::Number } else { SpecType::Text },
                unit: if number { unit } else { String::new() },
                scale: number.then(|| derive_scale(&values, lower_is_better)),
                options: Vec::new(),
                better: None,
            },
        });
    }
    if criteria.is_empty() {
        return Err(Error::new("bad_json", "the project has no criteria"));
    }

    let weights: BTreeMap<String, f64> = criteria.iter().filter(|c| c.weight > 0.0).map(|c| (c.spec.id.clone(), c.weight)).collect();
    let mut by_weight: Vec<&Criterion> = criteria.iter().filter(|c| c.weight > 0.0).collect();
    by_weight.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let my_specs: Vec<String> = by_weight.iter().take(5).map(|c| c.spec.id.clone()).collect();
    let price_spec = criteria
        .iter()
        .find(|c| c.spec.unit == "USD" && c.lower_is_better && matches!(c.spec.label.en().to_lowercase().as_str(), "price" | "가격"))
        .map(|c| c.spec.id.clone());

    let taken: HashSet<String> = library.templates().0.into_iter().map(|t| t.id).collect();
    let mut taken = taken;
    // Also skip ids whose file exists but did not load.
    if let Ok(entries) = std::fs::read_dir(library.templates_dir()) {
        taken.extend(entries.filter_map(|e| e.ok()).filter_map(|e| e.path().file_stem().map(|s| s.to_string_lossy().into_owned())));
    }
    let base = Some(slug(&name)).filter(|s| !s.is_empty()).map_or_else(|| "imported".to_string(), |s| format!("imported-{s}"));
    let template = Template {
        schema: SCHEMA,
        id: unique(&base, &mut taken),
        name: Label::both(&name),
        icon: "imported".into(),
        price_spec,
        my_specs: my_specs.clone(),
        groups: vec![Group { id: GROUP.into(), label: Label::Localized { en: "Imported criteria".into(), ko: "가져온 항목".into() } }],
        specs: criteria.iter().map(|c| c.spec.clone()).collect(),
        usages: if weights.is_empty() {
            Vec::new()
        } else {
            vec![Usage { id: USAGE.into(), label: Label::Localized { en: "Imported weights".into(), ko: "가져온 가중치".into() }, weights }]
        },
        builtin: false,
    };
    library.add_template(&template)?;

    let mut product_ids = Vec::new();
    for (n, old) in list(&payload, "products").iter().enumerate() {
        let old_id = text(old, "id");
        let mut product_name: String = text(old, "name").chars().take(100).collect();
        if product_name.is_empty() {
            product_name = format!("Product {}", n + 1);
        }
        let mut specs = BTreeMap::new();
        for c in &criteria {
            let Some(original) = cells.get(&(old_id.to_string(), c.old_id.clone())) else { continue };
            let value = match c.spec.kind {
                // Unreadable numbers stay as text only: shown, counted as missing.
                SpecType::Number => units::parse_number(original, &c.spec.unit).ok().map(|v| json!(v)),
                _ => Some(json!(original)),
            };
            specs.insert(c.spec.id.clone(), SpecValue { value, source: Source::You, confidence: 1.0, original: original.clone(), amount: None });
        }
        let mut notes: Vec<String> = [text(old, "notes"), text(old, "vision_summary")].iter().filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
        let id = new_id(&product_name);
        let mut paths: Vec<&str> = vec![text(old, "image_path")];
        paths.extend(list(old, "image_paths").iter().filter_map(Value::as_str));
        paths.retain(|p| !p.is_empty());
        let mut image = None;
        if let Some(found) = paths.iter().map(Path::new).find(|p| p.is_file()) {
            match library.copy_image(&id, found) {
                Ok(copied) => image = Some(copied),
                Err(e) => notes.push(format!("Image not imported ({}): {}", e.code, found.display())),
            }
        } else if let Some(first) = paths.first() {
            notes.push(format!("Image not found: {first}"));
        }
        library.insert_product(&Product {
            schema: SCHEMA,
            id: id.clone(),
            name: product_name,
            template: template.id.clone(),
            image,
            specs,
            notes: notes.join("\n"),
            created_at: created.clone(),
            updated_at: updated.clone(),
            ..Default::default()
        })?;
        product_ids.push(id);
    }

    let top = by_weight.first().map_or(1.0, |c| c.weight);
    let comparison = Comparison {
        schema: SCHEMA,
        id: new_id(&name),
        name,
        template: template.id.clone(),
        products: product_ids.iter().take(MAX_COMPARED).cloned().collect(),
        usage: if template.usages.is_empty() { MY_USAGE.into() } else { USAGE.into() },
        my_weights: by_weight
            .iter()
            .take(5)
            .map(|c| (c.spec.id.clone(), (c.weight / top * 5.0).round().clamp(1.0, 5.0) as u8))
            .collect(),
        created_at: created,
        updated_at: updated,
    };
    library.write_json(&library.comparisons_dir().join(format!("{}.json", comparison.id)), &comparison)?;
    Ok(product_ids.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::scoring;
    use crate::library::testing::temp_dir;

    const SAMPLE: &str = include_str!("../../tests/fixtures/old_laptops.versusup.json");

    /// The fixture in its own folder, with its picture path made real.
    fn old_projects(dir: &Path) -> (PathBuf, PathBuf) {
        let old = dir.join("old");
        std::fs::create_dir_all(&old).unwrap();
        let picture = dir.join("aero.png");
        std::fs::write(&picture, b"\x89PNG fake").unwrap();
        let sample = SAMPLE.replace("__PICTURE__", &picture.to_string_lossy().replace('\\', "/"));
        std::fs::write(old.join("old_laptops.versusup.json"), sample).unwrap();
        (old, picture)
    }

    #[test]
    fn an_old_project_becomes_a_template_products_and_a_comparison() {
        let dir = temp_dir("import");
        let (old, picture) = old_projects(&dir);
        let source = old.join("old_laptops.versusup.json");
        let before = std::fs::read(&source).unwrap();
        let library = Library::open(dir.join("data")).unwrap();
        assert_eq!(pending(&library, &old), 1);

        let report = run(&library, &old).unwrap();
        assert_eq!((report.projects, report.products, report.failed.len()), (1, 5, 0), "{:?}", report.failed);
        assert_eq!(std::fs::read(&source).unwrap(), before, "the original is untouched");
        assert!(picture.is_file());

        let comparison = library.comparisons().0.remove(0);
        assert_eq!(comparison.name, "Laptop Compare");
        assert_eq!(comparison.products.len(), 4, "four of the five are compared");
        let template = library.template(&comparison.template).unwrap();
        assert_eq!(template.id, "imported-laptop-compare");
        assert_eq!(template.price_spec.as_deref(), Some("price"));
        // Scales come from the data; "low" turns them around.
        assert_eq!(template.spec("price").unwrap().scale, Some([1849.0, 999.0]));
        assert_eq!(template.spec("battery").unwrap().scale, Some([9.0, 14.0]));
        assert_eq!(template.spec("ports").unwrap().scale, Some([0.0, 6.0]), "one value: zero to twice it");
        assert_eq!(template.spec("empty").unwrap().scale, Some([0.0, 100.0]), "no value at all");
        assert_eq!(template.spec("display").unwrap().kind, SpecType::Text);
        let usage = &template.usages[0];
        assert_eq!(usage.weights.len(), 5, "text and excluded criteria carry no weight");
        assert!((usage.weights["price"] - 1.4).abs() < 1e-9);

        let products = library.products().0;
        let named = |n: &str| products.iter().find(|p| p.name == n).unwrap();
        let aero = named("Aero");
        assert!(library.image_path(aero).is_some(), "the picture was copied");
        assert_eq!(aero.specs["weight"].value, Some(json!(1.29)));
        assert_eq!(aero.specs["weight"].original, "1.29");
        assert_eq!(aero.specs["price"].original, "$1,299");
        assert_eq!(aero.specs["price"].value, Some(json!(1299.0)));
        assert_eq!(aero.specs["display"].value, Some(json!("OLED 3K")));
        assert!(aero.notes.contains("Light and bright"));

        // Junk in a number criterion is kept as written but counts as missing.
        let junk = named("Junk");
        assert_eq!(junk.specs["price"].value, None);
        assert_eq!(junk.specs["price"].original, "dddd");
        assert!(junk.notes.contains("Image not found"));
        assert_eq!(scoring::score_of(&template, junk, "price"), None);
        assert_eq!(named("Product 4").specs.len(), 0);

        // Once only.
        assert_eq!(pending(&library, &old), 0);
        assert_eq!(run(&library, &old).unwrap().projects, 0);
        assert_eq!(library.comparisons().0.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn two_projects_of_one_name_get_two_templates_and_a_broken_file_is_reported() {
        let dir = temp_dir("import-twice");
        let (old, _) = old_projects(&dir);
        std::fs::copy(old.join("old_laptops.versusup.json"), old.join("old_laptops_2.versusup.json")).unwrap();
        std::fs::write(old.join("broken.versusup.json"), "{").unwrap();
        let library = Library::open(dir.join("data")).unwrap();
        let report = run(&library, &old).unwrap();
        assert_eq!(report.projects, 2);
        assert_eq!(report.failed.len(), 1);
        let mut ids: Vec<String> = library.templates().0.into_iter().filter(|t| !t.builtin).map(|t| t.id).collect();
        ids.sort();
        assert_eq!(ids, ["imported-laptop-compare", "imported-laptop-compare-2"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn declining_stops_the_offer_and_a_missing_folder_offers_nothing() {
        let dir = temp_dir("import-none");
        let library = Library::open(dir.join("data")).unwrap();
        assert_eq!(pending(&library, &dir.join("nowhere")), 0);
        let (old, _) = old_projects(&dir);
        dismiss(&library).unwrap();
        assert_eq!(pending(&library, &old), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn scales_survive_every_shape_of_data() {
        assert_eq!(derive_scale(&[3.0, 9.0, 5.0], false), [3.0, 9.0]);
        assert_eq!(derive_scale(&[3.0, 9.0], true), [9.0, 3.0]);
        assert_eq!(derive_scale(&[4.0, 4.0], false), [0.0, 8.0]);
        assert_eq!(derive_scale(&[0.0], true), [1.0, 0.0]);
        assert_eq!(derive_scale(&[-2.0], false), [-4.0, 0.0]);
        assert_eq!(derive_scale(&[], false), [0.0, 100.0]);
    }

    /// Run against a real old folder: `VERSUSUP_LEGACY=<folder> cargo test -p versus_up -- --ignored`.
    /// The folder is only read.
    #[test]
    #[ignore]
    fn imports_a_real_old_folder() {
        let old = PathBuf::from(std::env::var("VERSUSUP_LEGACY").expect("VERSUSUP_LEGACY"));
        let before: Vec<(PathBuf, Vec<u8>)> = legacy_files(&old).into_iter().map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect();
        let dir = temp_dir("import-real");
        let library = Library::open(&dir).unwrap();
        let report = run(&library, &old).unwrap();
        println!("{report:?}");
        for c in library.comparisons().0 {
            let t = library.template(&c.template).unwrap();
            println!("{} [{}]: {} specs, {} products", c.name, t.id, t.specs.len(), c.products.len());
        }
        for (path, bytes) in before {
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{}", path.display());
        }
        assert!(report.failed.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
