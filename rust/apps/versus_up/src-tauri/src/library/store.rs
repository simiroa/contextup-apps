//! The library on disk, and the only code that reads or writes it: validation, unit conversion
//! and atomic writes happen here. Nothing is cached, so changes made by another window or tool
//! are seen on the next read.
//!
//! ```text
//! <data>/library/<id>.json        one product each
//! <data>/library/images/          their pictures
//! <data>/templates/<id>.json      the user's templates
//! <data>/comparisons/<id>.json
//! <data>/trash/                   what was deleted
//! ```

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::{Error, Result};
use super::model::{Comparison, Product, Remark, Source, SpecType, SpecValue, Template, MAX_COMPARED, MY_USAGE, SCHEMA};
use super::templates::{self, safe_id};
use super::units::{self, Currency, Money};

const MAX_NAME: usize = 120;
const MAX_REMARK: usize = 300;
const MAX_NOTES: usize = 4000;
const MAX_IMAGE: u64 = 12 * 1024 * 1024;
const MAX_EXPORT: usize = 80 * 1024 * 1024;
const IMAGE_TYPES: &[(&str, &str)] = &[("png", "image/png"), ("jpg", "image/jpeg"), ("jpeg", "image/jpeg"), ("webp", "image/webp"), ("gif", "image/gif"), ("bmp", "image/bmp")];

pub fn now() -> String {
    humantime::format_rfc3339_seconds(SystemTime::now()).to_string()
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A readable, file-safe id: the ascii part of the name plus random letters.
pub fn new_id(name: &str) -> String {
    let mut slug = slug(name);
    if slug.is_empty() {
        slug = "item".into();
    }
    let random = RandomState::new().hash_one((SystemTime::now(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    format!("{slug}-{:06x}", random & 0xff_ffff)
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

fn clean(text: &str, max: usize, what: &str) -> Result<String> {
    let text = text.trim();
    if text.chars().count() > max {
        return Err(Error::new("too_long", format!("{what}: {max}")));
    }
    Ok(text.to_string())
}

fn required_name(name: &str) -> Result<String> {
    let name = clean(name, MAX_NAME, "name")?;
    if name.is_empty() {
        return Err(Error::new("empty_name", ""));
    }
    Ok(name)
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemarkKind {
    Pro,
    Con,
}

/// The parts of a comparison the UI changes; the rest stays.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ComparisonPatch {
    pub name: Option<String>,
    pub products: Option<Vec<String>>,
    pub usage: Option<String>,
    pub my_weights: Option<BTreeMap<String, u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Where exported pages go; empty means the Downloads folder.
    pub output_dir: String,
    /// The currency prices are typed and shown in. None until the first start picks one from
    /// the hub's language.
    pub currency: Option<Currency>,
    /// Won per dollar, for prices typed in won: template price scales are in dollars.
    pub krw_per_usd: f64,
    /// The vision model last used to read a capture; the app writes it.
    pub capture_model: String,
    /// Where Ollama listens; empty means this computer's. Only edited in the file.
    pub ollama_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { output_dir: String::new(), currency: None, krw_per_usd: units::DEFAULT_KRW_PER_USD, capture_model: String::new(), ollama_url: String::new() }
    }
}

impl Settings {
    pub fn money(&self) -> Money {
        let rate = if units::KRW_PER_USD_RANGE.contains(&self.krw_per_usd) { self.krw_per_usd } else { units::DEFAULT_KRW_PER_USD };
        Money { currency: self.currency.unwrap_or(Currency::Usd), krw_per_usd: rate }
    }
}

/// A value read from a capture that the user accepted.
#[derive(Debug, Deserialize)]
pub struct Accepted {
    pub spec: String,
    /// The text for the unit converter ("2.84 lb").
    pub input: String,
    /// The words in the capture, kept as the original.
    pub quote: String,
    pub confidence: f64,
    /// What the user saw there when accepting; a value that changed since is not replaced.
    pub expected: Option<SpecValue>,
}

pub struct Library {
    root: PathBuf,
    lock: Mutex<()>,
    /// What this process last wrote at each path (None: removed it), so the folder watcher can
    /// tell its own changes from other people's. The one before is kept too: an event can be
    /// checked after the next write is recorded but before its rename has landed.
    own: Mutex<HashMap<PathBuf, [Option<Option<u64>>; 2]>>,
}

impl Library {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let library = Self { root: root.into(), lock: Mutex::new(()), own: Mutex::new(HashMap::new()) };
        for dir in [library.images_dir(), library.templates_dir(), library.comparisons_dir()] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(library)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn products_dir(&self) -> PathBuf {
        self.root.join("library")
    }
    pub fn images_dir(&self) -> PathBuf {
        self.root.join("library").join("images")
    }
    pub fn templates_dir(&self) -> PathBuf {
        self.root.join("templates")
    }
    pub fn comparisons_dir(&self) -> PathBuf {
        self.root.join("comparisons")
    }

    pub(super) fn guard(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ------------------------------------------------------------------ files

    /// Write through a temporary file and a rename, so a reader never sees half a file.
    pub(super) fn write_atomic(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let name = path.file_name().ok_or_else(|| Error::new("io", "no file name"))?.to_string_lossy().into_owned();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_file_name(format!(".{name}.{}-{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
        let written = std::fs::File::create(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|_| f.sync_all()));
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        self.remember(path, Some(hash_of(bytes)));
        let mut attempt = 0;
        loop {
            match std::fs::rename(&tmp, path) {
                Ok(()) => return Ok(()),
                // A virus scanner or indexer can hold the target for a moment.
                Err(_) if attempt < 8 => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(25 * attempt));
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e.into());
                }
            }
        }
    }

    pub(super) fn write_json(&self, path: &Path, value: &impl Serialize) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(value)?;
        bytes.push(b'\n');
        self.write_atomic(path, &bytes)
    }

    fn remember(&self, path: &Path, hash: Option<u64>) {
        let mut own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = own.entry(path.to_path_buf()).or_default();
        *recent = [Some(hash), recent[0]];
    }

    /// Whether the file at `path` is as this process left it.
    pub fn is_own_change(&self, path: &Path) -> bool {
        if path.extension().is_some_and(|x| x == "tmp") || path.is_dir() {
            return true;
        }
        let own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(recent) = own.get(path) else { return false };
        let found = match std::fs::read(path) {
            Ok(bytes) => Some(hash_of(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return false,
        };
        recent.contains(&Some(found))
    }

    /// Move a file to the trash folder instead of deleting it.
    fn trash(&self, path: &Path) -> Result<()> {
        if !path.exists() {
            return Ok(());
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let dir = self.root.join("trash");
        std::fs::create_dir_all(&dir)?;
        let stamp = now().replace(':', "");
        let target = unique_path(&dir, &format!("{stamp}-{name}"), "");
        self.remember(path, None);
        std::fs::rename(path, target)?;
        Ok(())
    }

    fn read_all<T: DeserializeOwned>(&self, dir: &Path, set_id: impl Fn(&mut T, String)) -> (Vec<T>, Vec<String>) {
        let mut items = Vec::new();
        let mut problems = Vec::new();
        let Ok(entries) = std::fs::read_dir(dir) else { return (items, problems) };
        for entry in entries.filter_map(|e| e.ok()) {
            let path = entry.path();
            if !path.is_file() || !path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
                continue;
            }
            let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let name = entry.file_name().to_string_lossy().into_owned();
            if !safe_id(&id) {
                problems.push(format!("{name}: the file name has characters an id cannot have"));
                continue;
            }
            match read_json::<T>(&path) {
                Ok(mut item) => {
                    set_id(&mut item, id);
                    items.push(item);
                }
                Err(e) => problems.push(format!("{name}: {}", e.detail)),
            }
        }
        (items, problems)
    }

    fn read_one<T: DeserializeOwned>(&self, dir: &Path, id: &str) -> Result<T> {
        if !safe_id(id) {
            return Err(Error::new("not_found", id));
        }
        let path = dir.join(format!("{id}.json"));
        if !path.is_file() {
            return Err(Error::new("not_found", id));
        }
        read_json(&path)
    }

    // ------------------------------------------------------------------ templates

    pub fn templates(&self) -> (Vec<Template>, Vec<String>) {
        templates::load_all(&self.templates_dir())
    }

    pub fn template(&self, id: &str) -> Result<Template> {
        self.templates().0.into_iter().find(|t| t.id == id).ok_or_else(|| Error::new("no_template", id))
    }

    /// Add a user template (the importer's). Never replaces one.
    pub fn add_template(&self, template: &Template) -> Result<()> {
        templates::validate(template)?;
        let path = self.templates_dir().join(format!("{}.json", template.id));
        if path.exists() || self.template(&template.id).is_ok() {
            return Err(Error::new("exists", &template.id));
        }
        let mut value = serde_json::to_value(template)?;
        if let Value::Object(map) = &mut value {
            map.remove("builtin");
        }
        self.write_json(&path, &value)
    }

    // ------------------------------------------------------------------ products

    pub fn products(&self) -> (Vec<Product>, Vec<String>) {
        let (mut items, problems) = self.read_all(&self.products_dir(), |p: &mut Product, id| p.id = id);
        let money = self.settings().money();
        for product in &mut items {
            units::reprice(product, &money);
        }
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.name.cmp(&b.name)));
        (items, problems)
    }

    pub fn product(&self, id: &str) -> Result<Product> {
        let mut product: Product = self.read_one(&self.products_dir(), id)?;
        product.id = id.to_string();
        units::reprice(&mut product, &self.settings().money());
        Ok(product)
    }

    fn product_path(&self, id: &str) -> PathBuf {
        self.products_dir().join(format!("{id}.json"))
    }

    pub fn create_product(&self, template_id: &str, name: &str) -> Result<Product> {
        let name = required_name(name)?;
        self.template(template_id)?;
        let _lock = self.guard();
        let product = Product {
            schema: SCHEMA,
            id: new_id(&name),
            name,
            template: template_id.to_string(),
            created_at: now(),
            updated_at: now(),
            ..Default::default()
        };
        self.write_json(&self.product_path(&product.id), &product)?;
        Ok(product)
    }

    /// Write a product the importer built.
    pub(super) fn insert_product(&self, product: &Product) -> Result<()> {
        if !safe_id(&product.id) || self.product_path(&product.id).exists() {
            return Err(Error::new("exists", &product.id));
        }
        self.write_json(&self.product_path(&product.id), product)
    }

    fn edit_product(&self, id: &str, change: impl FnOnce(&mut Product) -> Result<()>) -> Result<Product> {
        let _lock = self.guard();
        let mut product = self.product(id)?;
        change(&mut product)?;
        product.updated_at = now();
        self.write_json(&self.product_path(id), &product)?;
        Ok(product)
    }

    pub fn rename_product(&self, id: &str, name: &str) -> Result<Product> {
        let name = required_name(name)?;
        self.edit_product(id, |p| {
            p.name = name;
            Ok(())
        })
    }

    pub fn set_notes(&self, id: &str, notes: &str) -> Result<Product> {
        let notes = clean(notes, MAX_NOTES, "notes")?;
        self.edit_product(id, |p| {
            p.notes = notes;
            Ok(())
        })
    }

    /// An empty text goes back to the automatic verdict.
    pub fn set_verdict(&self, id: &str, text: &str, source: Source) -> Result<Product> {
        let text = clean(text, MAX_REMARK, "verdict")?;
        self.edit_product(id, |p| {
            p.verdict = (!text.is_empty()).then_some(Remark { text, source });
            Ok(())
        })
    }

    pub fn add_remark(&self, id: &str, kind: RemarkKind, text: &str, source: Source) -> Result<Product> {
        let text = clean(text, MAX_REMARK, "remark")?;
        if text.is_empty() {
            return Err(Error::new("empty_name", ""));
        }
        self.edit_product(id, |p| {
            let list = if kind == RemarkKind::Pro { &mut p.pros } else { &mut p.cons };
            list.push(Remark { text, source });
            Ok(())
        })
    }

    /// Remove the remark at `index`, if it still says `text` (the file may have changed).
    pub fn remove_remark(&self, id: &str, kind: RemarkKind, index: usize, text: &str) -> Result<Product> {
        self.edit_product(id, |p| {
            let list = if kind == RemarkKind::Pro { &mut p.pros } else { &mut p.cons };
            match list.get(index) {
                Some(r) if r.text == text => {
                    list.remove(index);
                    Ok(())
                }
                _ => Err(Error::new("changed_outside", "")),
            }
        })
    }

    /// Set a spec from typed text: converted to the spec's unit, the text kept. Empty clears it.
    /// A bare number in a price is in the settings' currency.
    pub fn set_spec(&self, id: &str, spec_id: &str, input: &str, source: Source, confidence: f64) -> Result<Product> {
        let template = self.template(&self.product(id)?.template)?;
        let spec = template.spec(spec_id).ok_or_else(|| Error::new("no_spec", spec_id))?;
        let input = input.trim().to_string();
        let value = if input.is_empty() { None } else { Some(units::parse_spec(spec, &input, &self.settings().money())?) };
        let confidence = if confidence.is_finite() { confidence.clamp(0.0, 1.0) } else { 0.0 };
        self.edit_product(id, |p| {
            match value {
                Some((value, amount)) => {
                    p.specs.insert(spec_id.to_string(), SpecValue { value: Some(value), source, confidence, original: input, amount });
                }
                None => {
                    p.specs.remove(spec_id);
                }
            }
            Ok(())
        })
    }

    /// Store accepted capture readings in one write: all of them, or none.
    pub fn apply_capture(&self, id: &str, accepted: &[Accepted]) -> Result<Product> {
        let template = self.template(&self.product(id)?.template)?;
        let money = self.settings().money();
        let mut values: BTreeMap<&str, (SpecValue, Option<&SpecValue>)> = BTreeMap::new();
        for row in accepted {
            let spec = template.spec(&row.spec).ok_or_else(|| Error::new("no_spec", &row.spec))?;
            let input = row.input.trim();
            let original = Some(row.quote.trim()).filter(|q| !q.is_empty()).unwrap_or(input);
            let confidence = if row.confidence.is_finite() { row.confidence.clamp(0.0, 1.0) } else { 0.0 };
            let (parsed, amount) = units::parse_spec(spec, input, &money)?;
            let value = SpecValue { value: Some(parsed), source: Source::Capture, confidence, original: original.chars().take(MAX_REMARK).collect(), amount };
            if values.insert(&row.spec, (value, row.expected.as_ref())).is_some() {
                return Err(Error::new("exists", &row.spec));
            }
        }
        self.edit_product(id, |p| {
            let same = |now: Option<&SpecValue>, seen: Option<&SpecValue>| match (now, seen) {
                (Some(a), Some(b)) => a.source == b.source && a.original == b.original && a.amount == b.amount && (a.amount.is_some() || a.value == b.value),
                (None, None) => true,
                _ => false,
            };
            if values.iter().any(|(spec, (_, seen))| !same(p.specs.get(*spec), *seen)) {
                return Err(Error::new("changed_outside", ""));
            }
            p.specs.extend(values.into_iter().map(|(spec, (value, _))| (spec.to_string(), value)));
            Ok(())
        })
    }

    pub fn delete_product(&self, id: &str) -> Result<()> {
        let product = self.product(id)?;
        let (comparisons, _) = self.comparisons();
        let _lock = self.guard();
        for mut comparison in comparisons.into_iter().filter(|c| c.products.iter().any(|p| p == id)) {
            comparison.products.retain(|p| p != id);
            comparison.updated_at = now();
            self.write_json(&self.comparison_path(&comparison.id), &comparison)?;
        }
        self.trash(&self.product_path(id))?;
        if let Some(path) = self.image_path(&product) {
            self.trash(&path)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------ pictures

    /// The picture file, if the product names a plain file that exists.
    pub fn image_path(&self, product: &Product) -> Option<PathBuf> {
        let name = product.image.as_deref()?;
        let plain = Path::new(name).file_name().is_some_and(|f| f == name);
        let path = self.images_dir().join(name);
        (plain && path.is_file()).then_some(path)
    }

    /// The picture as a data: URL, which the page and its export can both show.
    pub fn image_data_url(&self, product: &Product) -> Option<String> {
        let path = self.image_path(product)?;
        let mime = image_mime(&path)?;
        if std::fs::metadata(&path).ok()?.len() > MAX_IMAGE {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }

    /// Copy a picture into the library and point the product at it.
    pub(super) fn copy_image(&self, product_id: &str, source: &Path) -> Result<String> {
        let (bytes, _) = read_picture(source)?;
        let extension = source.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let name = format!("{}.{extension}", new_id(product_id));
        self.write_atomic(&self.images_dir().join(&name), &bytes)?;
        Ok(name)
    }

    pub fn set_image(&self, id: &str, source: &Path) -> Result<Product> {
        let old = self.product(id)?;
        let name = self.copy_image(id, source)?;
        let product = self.edit_product(id, |p| {
            p.image = Some(name);
            Ok(())
        })?;
        if let Some(path) = self.image_path(&old) {
            self.trash(&path)?;
        }
        Ok(product)
    }

    pub fn remove_image(&self, id: &str) -> Result<Product> {
        let old = self.product(id)?;
        let product = self.edit_product(id, |p| {
            p.image = None;
            Ok(())
        })?;
        if let Some(path) = self.image_path(&old) {
            self.trash(&path)?;
        }
        Ok(product)
    }

    // ------------------------------------------------------------------ comparisons

    pub fn comparisons(&self) -> (Vec<Comparison>, Vec<String>) {
        let (mut items, problems) = self.read_all(&self.comparisons_dir(), |c: &mut Comparison, id| c.id = id);
        items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.name.cmp(&b.name)));
        (items, problems)
    }

    pub fn comparison(&self, id: &str) -> Result<Comparison> {
        let mut comparison: Comparison = self.read_one(&self.comparisons_dir(), id)?;
        comparison.id = id.to_string();
        Ok(comparison)
    }

    fn comparison_path(&self, id: &str) -> PathBuf {
        self.comparisons_dir().join(format!("{id}.json"))
    }

    /// At most four different products of the comparison's template.
    fn check_products(&self, template: &str, ids: &[String]) -> Result<()> {
        if ids.len() > MAX_COMPARED {
            return Err(Error::new("too_many", MAX_COMPARED.to_string()));
        }
        for (i, id) in ids.iter().enumerate() {
            if ids[..i].contains(id) {
                return Err(Error::new("exists", id));
            }
            if self.product(id)?.template != template {
                return Err(Error::new("other_template", id));
            }
        }
        Ok(())
    }

    pub fn create_comparison(&self, template_id: &str, name: &str, products: &[String]) -> Result<Comparison> {
        let name = required_name(name)?;
        let template = self.template(template_id)?;
        self.check_products(template_id, products)?;
        let _lock = self.guard();
        let comparison = Comparison {
            schema: SCHEMA,
            id: new_id(&name),
            name,
            template: template_id.to_string(),
            products: products.to_vec(),
            usage: template.usages.first().map_or_else(|| MY_USAGE.to_string(), |u| u.id.clone()),
            my_weights: template.my_specs.iter().map(|s| (s.clone(), 3)).collect(),
            created_at: now(),
            updated_at: now(),
        };
        self.write_json(&self.comparison_path(&comparison.id), &comparison)?;
        Ok(comparison)
    }

    pub fn update_comparison(&self, id: &str, patch: ComparisonPatch) -> Result<Comparison> {
        let current = self.comparison(id)?;
        let name = patch.name.as_deref().map(required_name).transpose()?;
        if let Some(products) = &patch.products {
            // Products already there are not checked again: one may have been deleted outside.
            let added: Vec<String> = products.iter().filter(|p| !current.products.contains(p)).cloned().collect();
            self.check_products(&current.template, &added)?;
            let repeated = products.iter().enumerate().any(|(i, p)| products[..i].contains(p));
            if products.len() > MAX_COMPARED || repeated {
                return Err(Error::new("too_many", MAX_COMPARED.to_string()));
            }
        }
        if patch.usage.is_some() || patch.my_weights.is_some() {
            let template = self.template(&current.template)?;
            if let Some(usage) = &patch.usage {
                if usage != MY_USAGE && !template.usages.iter().any(|u| &u.id == usage) {
                    return Err(Error::new("no_usage", usage));
                }
            }
            if let Some(weights) = &patch.my_weights {
                let bad = weights.iter().find(|(spec, level)| **level > 5 || template.spec(spec).is_none_or(|s| s.kind == SpecType::Text));
                if let Some((spec, _)) = bad {
                    return Err(Error::new("no_spec", spec));
                }
            }
        }
        let _lock = self.guard();
        let mut comparison = self.comparison(id)?;
        if let Some(name) = name {
            comparison.name = name;
        }
        if let Some(products) = patch.products {
            comparison.products = products;
        }
        if let Some(usage) = patch.usage {
            comparison.usage = usage;
        }
        if let Some(weights) = patch.my_weights {
            comparison.my_weights = weights;
        }
        comparison.updated_at = now();
        self.write_json(&self.comparison_path(id), &comparison)?;
        Ok(comparison)
    }

    pub fn delete_comparison(&self, id: &str) -> Result<()> {
        self.comparison(id)?;
        let _lock = self.guard();
        self.trash(&self.comparison_path(id))
    }

    // ------------------------------------------------------------------ settings and pages

    pub fn settings(&self) -> Settings {
        read_json(&self.root.join("settings.json")).unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<()> {
        if !units::KRW_PER_USD_RANGE.contains(&settings.krw_per_usd) {
            return Err(Error::new("bad_rate", settings.krw_per_usd.to_string()));
        }
        let _lock = self.guard();
        // The screen saves its copy of the settings; the capture fields are not its to change.
        let kept = self.settings();
        let settings = Settings { capture_model: kept.capture_model, ollama_url: kept.ollama_url, ..settings.clone() };
        self.write_json(&self.root.join("settings.json"), &settings)
    }

    pub fn remember_capture_model(&self, model: &str) -> Result<()> {
        let _lock = self.guard();
        let settings = Settings { capture_model: model.to_string(), ..self.settings() };
        self.write_json(&self.root.join("settings.json"), &settings)
    }

    /// Save an exported page as a new file in `dir`, never over an existing one.
    pub fn export_page(&self, dir: &Path, name: &str, page: &Page) -> Result<PathBuf> {
        std::fs::create_dir_all(dir)?;
        let path = unique_path(dir, &file_name(name), ".html");
        self.write_atomic(&path, page.document()?.as_bytes())?;
        Ok(path)
    }

    /// The page "Open in browser" shows: kept in the data folder and rewritten each time.
    pub fn preview_page(&self, name: &str, page: &Page) -> Result<PathBuf> {
        let path = self.root.join("exports").join(format!("{}.html", file_name(name)));
        self.write_atomic(&path, page.document()?.as_bytes())?;
        Ok(path)
    }
}

/// A page the UI rendered, to be saved as one file.
#[derive(Debug, Deserialize)]
pub struct Page {
    pub title: String,
    pub lang: String,
    pub css: String,
    pub body: String,
}

impl Page {
    /// One self-contained document. It may run no script and load nothing from outside.
    pub fn document(&self) -> Result<String> {
        if self.css.len() + self.body.len() > MAX_EXPORT {
            return Err(Error::new("too_long", "page"));
        }
        let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
        Ok(format!(
            "<!doctype html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>{title}</title>\n<style>\n{css}\n</style>\n</head>\n<body>\n{body}\n</body>\n</html>\n",
            lang = escape(&self.lang),
            title = escape(&self.title),
            css = self.css.replace("</", "<\\/"),
            body = self.body,
        ))
    }
}

pub(super) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(text.trim_start_matches('\u{feff}'))?)
}

fn image_mime(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_string_lossy().to_lowercase();
    IMAGE_TYPES.iter().find(|(e, _)| *e == extension).map(|(_, mime)| *mime)
}

/// A picture file the user pointed at, with its type.
pub(super) fn read_picture(path: &Path) -> Result<(Vec<u8>, &'static str)> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let mime = image_mime(path).ok_or_else(|| Error::new("not_an_image", &extension))?;
    if std::fs::metadata(path)?.len() > MAX_IMAGE {
        return Err(Error::new("image_too_big", (MAX_IMAGE / 1024 / 1024).to_string()));
    }
    Ok((std::fs::read(path)?, mime))
}

/// A file name Windows accepts.
fn file_name(name: &str) -> String {
    let mut clean: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(100).collect();
    clean = clean.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').to_string();
    let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if clean.is_empty() {
        "VersusUp".into()
    } else if reserved {
        format!("_{clean}")
    } else {
        clean
    }
}

fn unique_path(dir: &Path, stem: &str, extension: &str) -> PathBuf {
    let first = dir.join(format!("{stem}{extension}"));
    if !first.exists() {
        return first;
    }
    (2..).map(|n| dir.join(format!("{stem} ({n}){extension}"))).find(|p| !p.exists()).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::testing::temp_dir;
    use serde_json::json;

    fn open(name: &str) -> (Library, PathBuf) {
        let dir = temp_dir(name);
        (Library::open(&dir).unwrap(), dir)
    }

    #[test]
    fn a_spec_is_converted_and_keeps_what_was_typed() {
        let (library, dir) = open("spec");
        let p = library.create_product("laptop", "Aero 14").unwrap();
        library.set_spec(&p.id, "weight", " 2.84 lb ", Source::You, 1.0).unwrap();
        let stored = library.product(&p.id).unwrap().specs["weight"].clone();
        assert_eq!(stored.value, Some(json!(1.288)));
        assert_eq!(stored.original, "2.84 lb");
        assert_eq!(stored.source, Source::You);

        // A value that cannot be read changes nothing.
        assert_eq!(library.set_spec(&p.id, "weight", "heavy", Source::You, 1.0).unwrap_err().code, "not_a_number");
        assert_eq!(library.product(&p.id).unwrap().specs["weight"].original, "2.84 lb");
        assert_eq!(library.set_spec(&p.id, "colour", "red", Source::You, 1.0).unwrap_err().code, "no_spec");

        library.set_spec(&p.id, "weight", "", Source::You, 1.0).unwrap();
        assert!(library.product(&p.id).unwrap().specs.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prices_typed_in_won_keep_the_amount_and_follow_the_rate() {
        let (library, dir) = open("won");
        let p = library.create_product("laptop", "Aero 14").unwrap();
        let won = Settings { currency: Some(Currency::Krw), krw_per_usd: 1400.0, ..Default::default() };
        library.save_settings(&won).unwrap();

        // A bare number is in the settings' currency.
        library.set_spec(&p.id, "price", "1,590,000", Source::You, 1.0).unwrap();
        let stored = library.product(&p.id).unwrap().specs["price"].clone();
        assert_eq!(stored.amount, Some(crate::library::model::Amount { value: 1_590_000.0, currency: "KRW".into() }));
        assert_eq!(stored.value, Some(json!(1135.71)));

        // A new rate moves the dollar value on the next read; the file is not rewritten.
        let file = std::fs::read(library.product_path(&p.id)).unwrap();
        library.save_settings(&Settings { krw_per_usd: 1500.0, ..won.clone() }).unwrap();
        assert_eq!(library.product(&p.id).unwrap().specs["price"].value, Some(json!(1060.0)));
        assert_eq!(library.products().0[0].specs["price"].value, Some(json!(1060.0)));
        assert_eq!(std::fs::read(library.product_path(&p.id)).unwrap(), file);

        // Dollars stay dollars, whatever the setting.
        library.set_spec(&p.id, "price", "$1,299", Source::You, 1.0).unwrap();
        let stored = library.product(&p.id).unwrap().specs["price"].clone();
        assert_eq!((stored.value, stored.amount), (Some(json!(1299.0)), None));

        // Other number specs ignore the currency.
        library.set_spec(&p.id, "weight", "1290", Source::You, 1.0).unwrap();
        assert_eq!(library.product(&p.id).unwrap().specs["weight"].value, Some(json!(1290.0)));

        for rate in [0.0, 14.0, 14_000.0, f64::NAN] {
            assert_eq!(library.save_settings(&Settings { krw_per_usd: rate, ..won.clone() }).unwrap_err().code, "bad_rate");
        }
        assert_eq!(library.settings().krw_per_usd, 1500.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_from_before_prices_had_a_currency_still_load() {
        let (library, dir) = open("old-settings");
        std::fs::write(dir.join("settings.json"), r#"{"output_dir":"D:\\out"}"#).unwrap();
        let settings = library.settings();
        assert_eq!(settings.output_dir, "D:\\out");
        assert_eq!(settings.currency, None);
        assert_eq!(settings.money(), Money::default());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn accepted_capture_values_are_stored_together_and_never_over_a_newer_one() {
        let (library, dir) = open("accept");
        let id = library.create_product("laptop", "A").unwrap().id;
        library.set_spec(&id, "memory", "8", Source::You, 1.0).unwrap();
        let seen = library.product(&id).unwrap().specs["memory"].clone();
        let row = |spec: &str, input: &str, quote: &str, expected: Option<&SpecValue>| Accepted {
            spec: spec.into(),
            input: input.into(),
            quote: quote.into(),
            confidence: 0.9,
            expected: expected.cloned(),
        };

        // One bad row, or one that no longer matches what was shown, and nothing is written.
        let bad = [row("weight", "2.84 lb", "", None), row("memory", "plenty", "", Some(&seen))];
        assert_eq!(library.apply_capture(&id, &bad).unwrap_err().code, "not_a_number");
        let unseen = [row("weight", "2.84 lb", "", None), row("memory", "16 GB", "16GB", None)];
        assert_eq!(library.apply_capture(&id, &unseen).unwrap_err().code, "changed_outside");
        let twice = [row("weight", "1 kg", "", None), row("weight", "2 kg", "", None)];
        assert_eq!(library.apply_capture(&id, &twice).unwrap_err().code, "exists");
        assert_eq!(library.product(&id).unwrap().specs.len(), 1);

        let good = [row("weight", "2.84 lb", "무게 2.84 lb", None), row("memory", "16 GB", "", Some(&seen))];
        let product = library.apply_capture(&id, &good).unwrap();
        let weight = &product.specs["weight"];
        assert_eq!((weight.value.clone(), weight.source, weight.original.as_str()), (Some(json!(1.288)), Source::Capture, "무게 2.84 lb"));
        assert_eq!(weight.confidence, 0.9);
        assert_eq!(product.specs["memory"].original, "16 GB");

        // A price in won keeps its amount, whatever currency the settings are in.
        let price = [row("price", "1590000원", "₩1,590,000", None)];
        let price = library.apply_capture(&id, &price).unwrap().specs["price"].clone();
        assert_eq!((price.value, price.amount.map(|a| a.value)), (Some(json!(1135.71)), Some(1_590_000.0)));

        // The screen saving its settings keeps what the capture side wrote.
        let seen_by_screen = library.settings();
        library.remember_capture_model("m").unwrap();
        library.save_settings(&Settings { output_dir: "d".into(), ..seen_by_screen }).unwrap();
        assert_eq!((library.settings().capture_model.as_str(), library.settings().output_dir.as_str()), ("m", "d"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn comparisons_hold_up_to_four_products_of_one_template() {
        let (library, dir) = open("comparison");
        let ids: Vec<String> = (0..5).map(|i| library.create_product("laptop", &format!("L{i}")).unwrap().id).collect();
        let phone = library.create_product("phone", "P").unwrap().id;
        assert_eq!(library.create_comparison("laptop", "x", &ids).unwrap_err().code, "too_many");
        assert_eq!(library.create_comparison("laptop", "x", std::slice::from_ref(&phone)).unwrap_err().code, "other_template");
        let c = library.create_comparison("laptop", "Travel", &ids[..4]).unwrap();
        assert_eq!(c.usage, "travel");
        assert_eq!(c.my_weights.len(), 5);

        let patch = ComparisonPatch { usage: Some("surfing".into()), ..Default::default() };
        assert_eq!(library.update_comparison(&c.id, patch).unwrap_err().code, "no_usage");
        let patch = ComparisonPatch { my_weights: Some([("weight".to_string(), 6)].into()), ..Default::default() };
        assert!(library.update_comparison(&c.id, patch).is_err());
        let patch = ComparisonPatch { usage: Some(MY_USAGE.into()), name: Some(" Mine ".into()), ..Default::default() };
        let updated = library.update_comparison(&c.id, patch).unwrap();
        assert_eq!((updated.name.as_str(), updated.usage.as_str(), updated.products.len()), ("Mine", MY_USAGE, 4));

        // Deleting a product takes it out of the comparisons and into the trash.
        library.delete_product(&ids[0]).unwrap();
        assert_eq!(library.comparison(&c.id).unwrap().products, ids[1..4].to_vec());
        assert_eq!(library.product(&ids[0]).unwrap_err().code, "not_found");
        assert_eq!(std::fs::read_dir(dir.join("trash")).unwrap().count(), 1);
        library.delete_comparison(&c.id).unwrap();
        assert!(library.comparisons().0.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ids_cannot_reach_outside_the_library_and_bad_files_are_reported() {
        let (library, dir) = open("paths");
        for id in ["..", "../settings", "a/b", "a\\b", ""] {
            assert_eq!(library.product(id).unwrap_err().code, "not_found", "{id:?}");
        }
        std::fs::write(dir.join("library").join("broken.json"), "nope").unwrap();
        let p = library.create_product("laptop", "한글 이름").unwrap();
        assert!(p.id.starts_with("item-"), "{}", p.id);
        let (products, problems) = library.products();
        assert_eq!(products.len(), 1);
        assert_eq!(problems.len(), 1);

        let mut product = library.product(&p.id).unwrap();
        product.image = Some("..\\..\\secret.png".into());
        assert_eq!(library.image_path(&product), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pictures_are_copied_in_and_the_original_stays() {
        let (library, dir) = open("image");
        let source = dir.join("photo.png");
        std::fs::write(&source, b"\x89PNG fake").unwrap();
        let p = library.create_product("laptop", "A").unwrap();
        let with = library.set_image(&p.id, &source).unwrap();
        assert!(source.is_file());
        assert!(library.image_data_url(&with).unwrap().starts_with("data:image/png;base64,"));
        let first = library.image_path(&with).unwrap();
        let again = library.set_image(&p.id, &source).unwrap();
        assert!(!first.exists(), "the replaced copy went to the trash");
        assert!(library.image_path(&again).is_some());
        assert!(library.remove_image(&p.id).unwrap().image.is_none());
        std::fs::write(dir.join("doc.svg"), "<svg/>").unwrap();
        assert_eq!(library.set_image(&p.id, &dir.join("doc.svg")).unwrap_err().code, "not_an_image");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn writes_leave_no_temporary_files_and_are_known_as_own() {
        let (library, dir) = open("atomic");
        let p = library.create_product("laptop", "A").unwrap();
        let path = dir.join("library").join(format!("{}.json", p.id));
        assert!(library.is_own_change(&path));
        let names: Vec<String> = std::fs::read_dir(dir.join("library")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");

        // An event for the write before the latest one is still ours.
        let before = std::fs::read(&path).unwrap();
        library.set_notes(&p.id, "next").unwrap();
        let after = std::fs::read(&path).unwrap();
        std::fs::write(&path, &before).unwrap();
        assert!(library.is_own_change(&path));
        std::fs::write(&path, after).unwrap();

        // Someone else edits the file: not ours, and the next read sees it.
        let text = std::fs::read_to_string(&path).unwrap().replace("\"A\"", "\"B\"");
        std::fs::write(&path, text).unwrap();
        assert!(!library.is_own_change(&path));
        assert_eq!(library.product(&p.id).unwrap().name, "B");

        library.delete_product(&p.id).unwrap();
        assert!(library.is_own_change(&path), "our own delete");
        assert!(!library.is_own_change(&dir.join("library").join("other.json")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exported_pages_are_new_self_contained_files() {
        let (library, dir) = open("export");
        let page = Page { title: "A <b> & c".into(), lang: "ko".into(), css: "p{}</style><script>".into(), body: "<p>hi</p>".into() };
        let out = dir.join("out");
        let first = library.export_page(&out, "Aero: 14/16?", &page).unwrap();
        let second = library.export_page(&out, "Aero: 14/16?", &page).unwrap();
        assert_eq!(first.file_name().unwrap(), "Aero 14 16.html");
        assert_eq!(second.file_name().unwrap(), "Aero 14 16 (2).html");
        let text = std::fs::read_to_string(first).unwrap();
        assert!(text.contains("<title>A &lt;b&gt; &amp; c</title>"));
        assert!(text.contains("default-src 'none'"));
        assert_eq!(text.matches("</style>").count(), 1);
        assert_eq!(file_name("con"), "_con");
        assert_eq!(file_name("  ... "), "VersusUp");
        let _ = std::fs::remove_dir_all(dir);
    }
}
