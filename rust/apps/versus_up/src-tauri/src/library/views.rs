//! What each page needs, computed once here so the screen and the export agree.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use super::error::Result;
use super::model::{Comparison, Label, Product, Source, SpecType, SpecValue, Template, MY_USAGE};
use super::scoring::{self, AutoRemarks, UsageResult, Verdict};
use super::store::Library;

#[derive(Debug, Serialize)]
pub struct ProductCard {
    pub id: String,
    pub name: String,
    pub template: String,
    pub image: Option<String>,
    pub specs: BTreeMap<String, SpecValue>,
    /// Specs shown in the library row: the price, then what its first usage weighs most.
    pub keys: Vec<String>,
    pub known: usize,
    pub total: usize,
    pub sources: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Serialize)]
pub struct Leader {
    pub product: String,
    pub score: f64,
}

#[derive(Debug, Serialize)]
pub struct ComparisonCard {
    pub id: String,
    pub name: String,
    pub template: String,
    pub updated_at: String,
    pub products: Vec<String>,
    /// The best complete product for the comparison's usage.
    pub leader: Option<Leader>,
    pub usage: Option<Label>,
}

#[derive(Debug, Serialize)]
pub struct Home {
    pub templates: Vec<Template>,
    pub products: Vec<ProductCard>,
    pub comparisons: Vec<ComparisonCard>,
    /// Files that could not be read.
    pub problems: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct UsageCard {
    pub id: String,
    pub label: Label,
    #[serde(flatten)]
    pub result: UsageResult,
}

#[derive(Debug, Serialize)]
pub struct ProductPage {
    pub product: Product,
    pub template: Template,
    pub image: Option<String>,
    /// Spec id to 0–10, for the specs that have a readable value.
    pub scores: BTreeMap<String, f64>,
    pub usages: Vec<UsageCard>,
    pub remarks: AutoRemarks,
}

#[derive(Debug, Serialize)]
pub struct Column {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    pub specs: BTreeMap<String, SpecValue>,
    pub result: UsageResult,
    /// 1 for the best complete product; none while it cannot be ranked.
    pub rank: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct Cell {
    pub score: Option<f64>,
    pub win: bool,
}

#[derive(Debug, Serialize)]
pub struct Row {
    pub spec: String,
    pub cells: Vec<Cell>,
    /// Every product has the same value (or none has one).
    pub same: bool,
    /// The current usage weighs this spec.
    pub counted: bool,
}

#[derive(Debug, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct ComparisonPage {
    pub comparison: Comparison,
    pub template: Template,
    /// The usage the page is scored for, after checking it still exists.
    pub usage: String,
    pub weights: BTreeMap<String, f64>,
    /// The specs that have a "My criteria" slider.
    pub my_specs: Vec<String>,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub verdict: Verdict,
    /// Library products of the same template that are not compared yet.
    pub addable: Vec<Choice>,
}

fn template_of<'a>(templates: &'a [Template], id: &str) -> Option<&'a Template> {
    templates.iter().find(|t| t.id == id)
}

fn my_specs(template: &Template) -> Vec<String> {
    if !template.my_specs.is_empty() {
        return template.my_specs.clone();
    }
    let mut totals: Vec<(f64, &str)> = template
        .specs
        .iter()
        .filter(|s| s.kind != SpecType::Text)
        .map(|s| (template.usages.iter().filter_map(|u| u.weights.get(&s.id)).sum::<f64>(), s.id.as_str()))
        .collect();
    totals.sort_by(|a, b| b.0.total_cmp(&a.0));
    totals.into_iter().take(5).map(|(_, id)| id.to_string()).collect()
}

/// The usage a comparison shows and its weights; a usage that no longer exists falls back.
fn usage_of(template: &Template, comparison: &Comparison) -> (String, BTreeMap<String, f64>) {
    if comparison.usage != MY_USAGE {
        if let Some(u) = template.usages.iter().find(|u| u.id == comparison.usage).or_else(|| template.usages.first()) {
            return (u.id.clone(), u.weights.clone());
        }
    }
    let weights = my_specs(template)
        .into_iter()
        .map(|spec| {
            let level = comparison.my_weights.get(&spec).copied().unwrap_or(3);
            (spec, f64::from(level))
        })
        .collect();
    (MY_USAGE.into(), weights)
}

fn key_specs(template: &Template) -> Vec<String> {
    let mut keys: Vec<String> = template.price_spec.iter().cloned().collect();
    let mut weighted: Vec<(&String, &f64)> = template.usages.first().map(|u| u.weights.iter().collect()).unwrap_or_default();
    weighted.sort_by(|a, b| b.1.total_cmp(a.1));
    for (spec, _) in weighted {
        if keys.len() < 3 && !keys.contains(spec) {
            keys.push(spec.clone());
        }
    }
    for spec in &template.specs {
        if keys.len() < 3 && !keys.contains(&spec.id) {
            keys.push(spec.id.clone());
        }
    }
    keys
}

fn source_name(source: Source) -> &'static str {
    match source {
        Source::You => "you",
        Source::Capture => "capture",
        Source::Ai => "ai",
    }
}

pub fn home(library: &Library) -> Home {
    let (templates, mut problems) = library.templates();
    let (products, product_problems) = library.products();
    let (comparisons, comparison_problems) = library.comparisons();
    problems.extend(product_problems);
    problems.extend(comparison_problems);

    let cards = products
        .iter()
        .map(|p| {
            let template = template_of(&templates, &p.template);
            let known = template.map_or(0, |t| t.specs.iter().filter(|s| scoring::value_of(p, &s.id).is_some()).count());
            let mut sources = BTreeMap::new();
            for value in p.specs.values().filter(|v| v.value.is_some()) {
                *sources.entry(source_name(value.source)).or_insert(0) += 1;
            }
            ProductCard {
                id: p.id.clone(),
                name: p.name.clone(),
                template: p.template.clone(),
                image: library.image_data_url(p),
                specs: p.specs.clone(),
                keys: template.map(key_specs).unwrap_or_default(),
                known,
                total: template.map_or(0, |t| t.specs.len()),
                sources,
            }
        })
        .collect();

    let comparisons = comparisons
        .into_iter()
        .map(|c| {
            let template = template_of(&templates, &c.template);
            let compared: Vec<&Product> = c.products.iter().filter_map(|id| products.iter().find(|p| &p.id == id)).collect();
            let mut leader = None;
            let mut usage = None;
            if let Some(t) = template {
                let (id, weights) = usage_of(t, &c);
                usage = t.usages.iter().find(|u| u.id == id).map(|u| u.label.clone());
                leader = scoring::verdict(t, &compared, &weights).ranking.into_iter().next().map(|r| Leader { product: r.product, score: r.score });
            }
            ComparisonCard {
                id: c.id,
                name: c.name,
                template: c.template,
                updated_at: c.updated_at,
                products: compared.iter().map(|p| p.id.clone()).collect(),
                leader,
                usage,
            }
        })
        .collect();

    Home { templates, products: cards, comparisons, problems }
}

pub fn product_page(library: &Library, id: &str) -> Result<ProductPage> {
    let product = library.product(id)?;
    let template = library.template(&product.template)?;
    let scores = template.specs.iter().filter_map(|s| Some((s.id.clone(), scoring::score_of(&template, &product, &s.id)?))).collect();
    let usages = template
        .usages
        .iter()
        .map(|u| UsageCard { id: u.id.clone(), label: u.label.clone(), result: scoring::usage_score(&template, &product, &u.weights) })
        .collect();
    let remarks = scoring::auto_remarks(&template, &product);
    let image = library.image_data_url(&product);
    Ok(ProductPage { product, template, image, scores, usages, remarks })
}

pub fn comparison_page(library: &Library, id: &str) -> Result<ComparisonPage> {
    let comparison = library.comparison(id)?;
    let template = library.template(&comparison.template)?;
    let (all, _) = library.products();
    let products: Vec<&Product> = comparison.products.iter().filter_map(|id| all.iter().find(|p| &p.id == id)).collect();
    let (usage, weights) = usage_of(&template, &comparison);
    let verdict = scoring::verdict(&template, &products, &weights);

    let columns = products
        .iter()
        .map(|p| Column {
            id: p.id.clone(),
            name: p.name.clone(),
            image: library.image_data_url(p),
            specs: p.specs.clone(),
            result: scoring::usage_score(&template, p, &weights),
            rank: verdict.ranking.iter().position(|r| r.product == p.id).map(|i| i + 1),
        })
        .collect();

    let rows = template
        .specs
        .iter()
        .map(|spec| {
            let values: Vec<_> = products.iter().map(|p| scoring::value_of(p, &spec.id)).collect();
            let wins = scoring::winners(spec, &values);
            // Unreadable text still counts as a difference from nothing.
            let shown: HashSet<String> = products
                .iter()
                .map(|p| match scoring::value_of(p, &spec.id) {
                    Some(v) => v.to_string(),
                    None => p.specs.get(&spec.id).map_or(String::new(), |v| format!("?{}", v.original)),
                })
                .collect();
            Row {
                spec: spec.id.clone(),
                cells: values.iter().zip(wins).map(|(v, win)| Cell { score: v.and_then(|v| scoring::spec_score(spec, v)), win }).collect(),
                same: shown.len() <= 1,
                counted: weights.get(&spec.id).is_some_and(|w| *w > 0.0),
            }
        })
        .collect();

    let addable = all
        .iter()
        .filter(|p| p.template == comparison.template && !comparison.products.contains(&p.id))
        .map(|p| Choice { id: p.id.clone(), name: p.name.clone() })
        .collect();

    let my_specs = my_specs(&template);
    Ok(ComparisonPage { comparison, template, usage, weights, my_specs, columns, rows, verdict, addable })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::store::ComparisonPatch;
    use crate::library::testing::temp_dir;

    #[test]
    fn pages_score_the_chosen_usage_and_follow_outside_deletes() {
        let dir = temp_dir("views");
        let library = Library::open(&dir).unwrap();
        let a = library.create_product("laptop", "A").unwrap().id;
        let b = library.create_product("laptop", "B").unwrap().id;
        for (id, weight, battery, price) in [(&a, "1.2", "14", "1299"), (&b, "2.1", "9", "1299")] {
            for (spec, text) in [("weight", weight), ("battery", battery), ("price", price), ("bright", "500"), ("wifi", "wifi 7")] {
                library.set_spec(id, spec, text, Source::You, 1.0).unwrap();
            }
        }
        let c = library.create_comparison("laptop", "Travel", &[a.clone(), b.clone()]).unwrap();

        let page = comparison_page(&library, &c.id).unwrap();
        assert_eq!(page.usage, "travel");
        assert_eq!(page.columns[0].rank, Some(1));
        assert_eq!(page.columns[1].rank, Some(2));
        assert_eq!(page.verdict.edges, ["weight", "battery"]);
        let row = |id: &str| page.rows.iter().find(|r| r.spec == id).unwrap();
        assert!(row("weight").cells[0].win && !row("weight").cells[1].win);
        assert!(row("price").same && !row("price").cells[0].win);
        assert!(row("size").same && !row("size").counted);

        let card = &home(&library).comparisons[0];
        assert_eq!(card.leader.as_ref().unwrap().product, a);

        // My criteria: only the sliders count.
        let patch = ComparisonPatch { usage: Some(MY_USAGE.into()), my_weights: Some([("weight".to_string(), 5), ("price".to_string(), 0)].into()), ..Default::default() };
        library.update_comparison(&c.id, patch).unwrap();
        let mine = comparison_page(&library, &c.id).unwrap();
        assert_eq!(mine.usage, MY_USAGE);
        assert!(mine.rows.iter().find(|r| r.spec == "weight").unwrap().counted);
        assert!(!mine.rows.iter().find(|r| r.spec == "price").unwrap().counted);

        // A product file removed outside the app simply leaves the page.
        std::fs::remove_file(dir.join("library").join(format!("{b}.json"))).unwrap();
        assert_eq!(comparison_page(&library, &c.id).unwrap().columns.len(), 1);

        let product = product_page(&library, &a).unwrap();
        assert_eq!(product.usages.len(), 4);
        assert!(product.scores["wifi"] > 9.9);
        assert!(product.remarks.unknown.contains(&"memory".to_string()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
