//! Scores. A spec's score comes only from the template's absolute scale, never from the other
//! products, so adding a product to a comparison cannot change anyone else's score. Relative
//! standing appears only as winners.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::model::{Product, Spec, SpecType, Template};

/// A spec score at or above this is a pro, at or below [`CON_AT`] a con.
pub const PRO_AT: f64 = 7.5;
pub const CON_AT: f64 = 3.5;
/// How many automatic pros or cons a product shows.
pub const AUTO_REMARKS: usize = 5;
/// Two usage scores closer than this are the same score on screen.
const TIE: f64 = 0.05;

/// Where a value sits between worst (0) and best (1), not clamped: winners are judged on this,
/// so two values beyond the end of the scale still differ.
pub fn position(spec: &Spec, value: &Value) -> Option<f64> {
    match spec.kind {
        SpecType::Number => {
            let [worst, best] = spec.scale?;
            let p = (value.as_f64()? - worst) / (best - worst);
            p.is_finite().then_some(p)
        }
        SpecType::Bool => {
            let yes = value.as_bool()?;
            Some(if yes == spec.better.unwrap_or(true) { 1.0 } else { 0.0 })
        }
        SpecType::Choice => {
            let text = value.as_str()?;
            let index = spec.options.iter().position(|o| o.value() == text)?;
            Some(index as f64 / (spec.options.len() - 1).max(1) as f64)
        }
        SpecType::Text => None,
    }
}

/// 0–10 on the spec's absolute scale.
pub fn spec_score(spec: &Spec, value: &Value) -> Option<f64> {
    position(spec, value).map(|p| p.clamp(0.0, 1.0) * 10.0)
}

/// The product's stored value, if the spec has one that can be read.
pub fn value_of<'a>(product: &'a Product, spec_id: &str) -> Option<&'a Value> {
    product.specs.get(spec_id).and_then(|v| v.value.as_ref()).filter(|v| !v.is_null())
}

pub fn score_of(template: &Template, product: &Product, spec_id: &str) -> Option<f64> {
    let spec = template.spec(spec_id)?;
    spec_score(spec, value_of(product, spec_id)?)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UsageResult {
    /// The weighted average of the spec scores that exist; none when there are none.
    pub score: Option<f64>,
    /// How many of the usage's specs have a value, out of how many it weighs.
    pub have: usize,
    pub count: usize,
    /// At least 70% of the usage's specs are known.
    pub complete: bool,
    /// The weighted specs without a value.
    pub missing: Vec<String>,
}

pub fn usage_score(template: &Template, product: &Product, weights: &BTreeMap<String, f64>) -> UsageResult {
    let (mut sum, mut total, mut have, mut count) = (0.0, 0.0, 0usize, 0usize);
    let mut missing = Vec::new();
    // Template order, so "missing" reads the way the spec table does.
    for spec in &template.specs {
        let weight = weights.get(&spec.id).copied().unwrap_or(0.0);
        if weight <= 0.0 || spec.kind == SpecType::Text {
            continue;
        }
        count += 1;
        match value_of(product, &spec.id).and_then(|v| spec_score(spec, v)) {
            Some(score) => {
                sum += weight * score;
                total += weight;
                have += 1;
            }
            None => missing.push(spec.id.clone()),
        }
    }
    UsageResult {
        score: (total > 0.0).then(|| sum / total),
        have,
        count,
        complete: count > 0 && have * 10 >= count * 7,
        missing,
    }
}

/// For each value, whether it is the best of the row. Nobody wins a row where fewer than two
/// products have a value or all are equal.
pub fn winners(spec: &Spec, values: &[Option<&Value>]) -> Vec<bool> {
    let positions: Vec<Option<f64>> = values.iter().map(|v| v.and_then(|v| position(spec, v))).collect();
    let known: Vec<f64> = positions.iter().flatten().copied().collect();
    let best = known.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let worst = known.iter().copied().fold(f64::INFINITY, f64::min);
    let contested = known.len() >= 2 && best - worst > 1e-9;
    positions.iter().map(|p| contested && p.is_some_and(|p| best - p <= 1e-9)).collect()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Scored {
    pub spec: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct AutoRemarks {
    pub pros: Vec<Scored>,
    pub cons: Vec<Scored>,
    /// Scored specs without a value; each is a con of its own ("unknown").
    pub unknown: Vec<String>,
}

pub fn auto_remarks(template: &Template, product: &Product) -> AutoRemarks {
    let mut scored = Vec::new();
    let mut unknown = Vec::new();
    for spec in template.specs.iter().filter(|s| s.kind != SpecType::Text) {
        match value_of(product, &spec.id).and_then(|v| spec_score(spec, v)) {
            Some(score) => scored.push(Scored { spec: spec.id.clone(), score }),
            None => unknown.push(spec.id.clone()),
        }
    }
    let mut pros: Vec<Scored> = scored.iter().filter(|s| s.score >= PRO_AT).cloned().collect();
    let mut cons: Vec<Scored> = scored.into_iter().filter(|s| s.score <= CON_AT).collect();
    pros.sort_by(|a, b| b.score.total_cmp(&a.score));
    cons.sort_by(|a, b| a.score.total_cmp(&b.score));
    pros.truncate(AUTO_REMARKS);
    cons.truncate(AUTO_REMARKS);
    AutoRemarks { pros, cons, unknown }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Ranked {
    pub product: String,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Incomplete {
    pub product: String,
    pub missing: Vec<String>,
}

/// The facts of the comparison's one-sentence verdict; the UI words them.
#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Verdict {
    /// Complete products, best first.
    pub ranking: Vec<Ranked>,
    /// How many share the top score.
    pub tied: usize,
    /// Up to two specs where the winner gains the most over the runner-up.
    pub edges: Vec<String>,
    /// Products that cannot be ranked yet, with what they miss.
    pub incomplete: Vec<Incomplete>,
}

pub fn verdict(template: &Template, products: &[&Product], weights: &BTreeMap<String, f64>) -> Verdict {
    let mut ranking = Vec::new();
    let mut incomplete = Vec::new();
    for product in products {
        let result = usage_score(template, product, weights);
        match result.score {
            Some(score) if result.complete => ranking.push(Ranked { product: product.id.clone(), score }),
            _ if result.count > 0 => incomplete.push(Incomplete { product: product.id.clone(), missing: result.missing }),
            _ => {}
        }
    }
    ranking.sort_by(|a, b| b.score.total_cmp(&a.score));
    let tied = ranking.first().map_or(0, |top| ranking.iter().filter(|r| top.score - r.score < TIE).count());
    let mut edges = Vec::new();
    if tied == 1 && ranking.len() > 1 {
        let find = |id: &str| products.iter().find(|p| p.id == id).copied();
        if let (Some(best), Some(second)) = (find(&ranking[0].product), find(&ranking[1].product)) {
            let mut gains: Vec<(f64, &str)> = template
                .specs
                .iter()
                .filter_map(|spec| {
                    let weight = weights.get(&spec.id).copied().filter(|w| *w > 0.0)?;
                    let gain = score_of(template, best, &spec.id)? - score_of(template, second, &spec.id)?;
                    (gain > 0.0).then_some((gain * weight, spec.id.as_str()))
                })
                .collect();
            gains.sort_by(|a, b| b.0.total_cmp(&a.0));
            edges = gains.into_iter().take(2).map(|(_, id)| id.to_string()).collect();
        }
    }
    Verdict { ranking, tied, edges, incomplete }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::SpecValue;
    use crate::library::templates::builtins;
    use serde_json::json;

    fn laptop() -> Template {
        builtins().into_iter().find(|t| t.id == "laptop").unwrap()
    }

    fn product(id: &str, values: &[(&str, Value)]) -> Product {
        Product {
            id: id.into(),
            name: id.into(),
            template: "laptop".into(),
            specs: values.iter().map(|(k, v)| (k.to_string(), SpecValue { value: Some(v.clone()), ..Default::default() })).collect(),
            ..Default::default()
        }
    }

    fn weights(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn spec_scores_follow_the_absolute_scale_in_both_directions() {
        let t = laptop();
        let score = |spec: &str, v: Value| spec_score(t.spec(spec).unwrap(), &v);
        assert!(close(score("battery", json!(12)).unwrap(), 5.0), "4..20 h");
        assert!(close(score("battery", json!(30)).unwrap(), 10.0), "clamped");
        assert!(close(score("weight", json!(0.9)).unwrap(), 10.0), "less is better");
        assert!(close(score("weight", json!(2.5)).unwrap(), 0.0));
        assert!(close(score("wifi", json!("Wi-Fi 6")).unwrap(), 10.0 / 3.0));
        assert!(close(score("tb", json!(true)).unwrap(), 10.0));
        assert!(close(score("tb", json!(false)).unwrap(), 0.0));
        assert_eq!(score("cpu", json!("M3")), None, "text is not scored");
        assert_eq!(score("wifi", json!("Wi-Fi 99")), None);
        assert_eq!(score("battery", json!("a lot")), None);
    }

    #[test]
    fn missing_values_are_left_out_and_counted() {
        let t = laptop();
        let p = product("a", &[("weight", json!(0.9)), ("battery", json!(12))]);
        let r = usage_score(&t, &p, &weights(&[("weight", 3.0), ("battery", 1.0), ("price", 2.0), ("cpu", 5.0)]));
        // (3 × 10 + 1 × 5) / 4; price is unknown, cpu is text and never counts.
        assert!(close(r.score.unwrap(), 8.75));
        assert_eq!((r.have, r.count), (2, 3));
        assert_eq!(r.missing, ["price"]);
        assert!(!r.complete, "2 of 3 is under 70%");
        assert_eq!(usage_score(&t, &product("empty", &[]), &weights(&[("price", 1.0)])).score, None);
    }

    #[test]
    fn seventy_percent_of_the_specs_is_complete() {
        let t = laptop();
        let ten = ["size", "res", "bright", "refresh", "memory", "storage", "battery", "weight", "ports", "price"];
        let w = weights(&ten.map(|s| (s, 1.0)));
        let values: Vec<(&str, Value)> = vec![
            ("size", json!(14)),
            ("res", json!("3K")),
            ("bright", json!(500)),
            ("refresh", json!(120)),
            ("memory", json!(16)),
            ("storage", json!(1024)),
            ("battery", json!(14)),
        ];
        assert!(usage_score(&t, &product("seven", &values), &w).complete);
        assert!(!usage_score(&t, &product("six", &values[..6]), &w).complete);
    }

    #[test]
    fn another_product_never_changes_a_score() {
        let t = laptop();
        let a = product("a", &[("battery", json!(14)), ("weight", json!(1.29)), ("price", json!(1299))]);
        let b = product("b", &[("battery", json!(25)), ("weight", json!(0.8)), ("price", json!(400))]);
        let w = weights(&[("battery", 5.0), ("weight", 5.0), ("price", 3.0)]);
        let alone = verdict(&t, &[&a], &w);
        let together = verdict(&t, &[&a, &b], &w);
        let of = |v: &Verdict| v.ranking.iter().find(|r| r.product == "a").unwrap().score;
        assert!(close(of(&alone), of(&together)));
        assert_eq!(together.ranking[0].product, "b");
    }

    #[test]
    fn winners_need_a_difference() {
        let t = laptop();
        let battery = t.spec("battery").unwrap();
        let (a, b, c) = (json!(21), json!(25), json!(25));
        assert_eq!(winners(battery, &[Some(&a), Some(&b), None]), [false, true, false], "beyond the scale still ranks");
        assert_eq!(winners(battery, &[Some(&b), Some(&c)]), [false, false]);
        assert_eq!(winners(battery, &[Some(&a), None]), [false, false]);
        let weight = t.spec("weight").unwrap();
        let (light, heavy) = (json!(1.0), json!(2.0));
        assert_eq!(winners(weight, &[Some(&heavy), Some(&light)]), [false, true]);
    }

    #[test]
    fn pros_and_cons_come_from_the_scores() {
        let t = laptop();
        let p = product("a", &[("weight", json!(1.0)), ("battery", json!(18)), ("price", json!(2400)), ("memory", json!(32)), ("cpu", json!("x"))]);
        let r = auto_remarks(&t, &p);
        assert_eq!(r.pros.iter().map(|s| s.spec.as_str()).collect::<Vec<_>>(), ["weight", "battery"]);
        assert_eq!(r.cons.iter().map(|s| s.spec.as_str()).collect::<Vec<_>>(), ["price"]);
        assert!(r.unknown.contains(&"ports".to_string()));
        assert!(!r.unknown.contains(&"cpu".to_string()) && !r.unknown.contains(&"gpu".to_string()));
    }

    #[test]
    fn the_verdict_names_the_winner_its_edges_and_who_cannot_be_ranked() {
        let t = laptop();
        let a = product("a", &[("weight", json!(1.2)), ("battery", json!(14)), ("price", json!(1299))]);
        let b = product("b", &[("weight", json!(2.1)), ("battery", json!(9)), ("price", json!(1200))]);
        let c = product("c", &[("weight", json!(1.0))]);
        let w = weights(&[("weight", 5.0), ("battery", 5.0), ("price", 3.0)]);
        let v = verdict(&t, &[&b, &a, &c], &w);
        assert_eq!(v.ranking.iter().map(|r| r.product.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(v.tied, 1);
        assert_eq!(v.edges, ["weight", "battery"]);
        assert_eq!(v.incomplete, [Incomplete { product: "c".into(), missing: vec!["battery".into(), "price".into()] }]);
        let twin = product("d", &[("weight", json!(1.2)), ("battery", json!(14)), ("price", json!(1299))]);
        assert_eq!(verdict(&t, &[&a, &twin], &w).tied, 2);
    }
}
