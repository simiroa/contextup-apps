//! Category templates: five built in, more as JSON files in the data folder.

use std::collections::HashSet;
use std::path::Path;

use super::error::{Error, Result};
use super::model::{SpecType, Template, MY_USAGE};

const BUILTIN: &[(&str, &str)] = &[
    ("laptop", include_str!("../../templates/laptop.json")),
    ("camera", include_str!("../../templates/camera.json")),
    ("phone", include_str!("../../templates/phone.json")),
    ("monitor", include_str!("../../templates/monitor.json")),
    ("headphones", include_str!("../../templates/headphones.json")),
];

/// An id safe to use as a file name.
pub fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn parse(text: &str) -> Result<Template> {
    let template: Template = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
    validate(&template)?;
    Ok(template)
}

pub fn validate(t: &Template) -> Result<()> {
    let bad = |detail: String| Err(Error::new("bad_template", detail));
    if !safe_id(&t.id) {
        return bad(format!("id {:?} must use letters, digits, - or _", t.id));
    }
    if t.name.is_empty() {
        return bad("name is empty".into());
    }
    if t.specs.is_empty() {
        return bad("no specs".into());
    }
    let groups: HashSet<&str> = t.groups.iter().map(|g| g.id.as_str()).collect();
    let mut seen = HashSet::new();
    for s in &t.specs {
        if !safe_id(&s.id) || !seen.insert(s.id.as_str()) {
            return bad(format!("spec id {:?} is empty, repeated or has other characters", s.id));
        }
        if !groups.contains(s.group.as_str()) {
            return bad(format!("spec {}: unknown group {:?}", s.id, s.group));
        }
        match s.kind {
            SpecType::Number => match s.scale {
                Some([worst, best]) if worst.is_finite() && best.is_finite() && worst != best => {}
                _ => return bad(format!("spec {}: a number needs scale [worst, best] with two different numbers", s.id)),
            },
            SpecType::Choice => {
                let values: HashSet<&str> = s.options.iter().map(|o| o.value()).collect();
                if s.options.len() < 2 || values.len() != s.options.len() {
                    return bad(format!("spec {}: a choice needs two or more different options", s.id));
                }
            }
            SpecType::Bool | SpecType::Text => {}
        }
    }
    let scored = |id: &str| t.spec(id).is_some_and(|s| s.kind != SpecType::Text);
    let mut usages = HashSet::new();
    for u in &t.usages {
        if !safe_id(&u.id) || u.id == MY_USAGE || !usages.insert(u.id.as_str()) {
            return bad(format!("usage id {:?} is empty, repeated or reserved", u.id));
        }
        if u.weights.is_empty() {
            return bad(format!("usage {}: no weights", u.id));
        }
        for (spec, weight) in &u.weights {
            if !scored(spec) || !weight.is_finite() || *weight <= 0.0 {
                return bad(format!("usage {}: {spec} must be a scored spec with a weight above 0", u.id));
            }
        }
    }
    if let Some(price) = &t.price_spec {
        if t.spec(price).map(|s| s.kind) != Some(SpecType::Number) {
            return bad(format!("price_spec {price:?} is not a number spec"));
        }
    }
    if let Some(spec) = t.my_specs.iter().find(|id| !scored(id)) {
        return bad(format!("my_specs: {spec:?} is not a scored spec"));
    }
    Ok(())
}

pub fn builtins() -> Vec<Template> {
    BUILTIN
        .iter()
        .map(|(id, text)| {
            let mut t = parse(text).unwrap_or_else(|e| panic!("built-in template {id}: {e}"));
            t.builtin = true;
            t
        })
        .collect()
}

/// The built-ins followed by the user's templates, and one message per file that was skipped.
pub fn load_all(dir: &Path) -> (Vec<Template>, Vec<String>) {
    let mut all = builtins();
    let mut problems = Vec::new();
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")))
        .collect();
    files.sort();
    for path in files {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match std::fs::read_to_string(&path).map_err(Error::from).and_then(|t| parse(&t)) {
            Ok(t) if all.iter().any(|other| other.id == t.id) => {
                problems.push(format!("{name}: the id {:?} is already taken", t.id));
            }
            Ok(t) => all.push(t),
            Err(e) => problems.push(format!("{name}: {}", e.detail)),
        }
    }
    (all, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_five_builtins_load_and_have_labels_in_both_languages() {
        let all = builtins();
        let ids: Vec<&str> = all.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["laptop", "camera", "phone", "monitor", "headphones"]);
        for t in &all {
            assert!(t.builtin);
            assert!((3..=5).contains(&t.usages.len()), "{}: {} usages", t.id, t.usages.len());
            assert!(t.price_spec.is_some(), "{}", t.id);
            let labels = std::iter::once(&t.name)
                .chain(t.groups.iter().map(|g| &g.label))
                .chain(t.specs.iter().map(|s| &s.label))
                .chain(t.usages.iter().map(|u| &u.label));
            for label in labels {
                match label {
                    super::super::model::Label::Localized { en, ko } => {
                        assert!(!en.is_empty() && !ko.is_empty(), "{}: {en}", t.id)
                    }
                    other => panic!("{}: {other:?} has no Korean label", t.id),
                }
            }
        }
    }

    #[test]
    fn user_templates_are_loaded_and_bad_ones_are_reported() {
        let dir = crate::library::testing::temp_dir("templates");
        let good = r#"{"id":"kettle","name":"Kettle","groups":[{"id":"g","label":"Main"}],
            "specs":[{"id":"volume","group":"g","label":"Volume","type":"number","unit":"L","scale":[0.5,2]}],
            "usages":[{"id":"family","label":"Family","weights":{"volume":1}}]}"#;
        std::fs::write(dir.join("kettle.json"), format!("\u{feff}{good}")).unwrap();
        std::fs::write(dir.join("again.json"), good.replace("kettle", "laptop")).unwrap();
        std::fs::write(dir.join("flat.json"), good.replace("[0.5,2]", "[1,1]").replace("kettle", "flat")).unwrap();
        std::fs::write(dir.join("broken.json"), "{").unwrap();

        let (all, problems) = load_all(&dir);
        assert_eq!(all.len(), 6);
        let kettle = all.iter().find(|t| t.id == "kettle").unwrap();
        assert!(!kettle.builtin);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems.iter().any(|p| p.starts_with("again.json") && p.contains("already taken")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
