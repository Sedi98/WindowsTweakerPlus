//! Interface language: embedded string tables, localized catalog text and the saved choice.
//!
//! English (en-US) is the default and the fallback for any missing key or catalog entry.
//! UI strings live in `assets/lang/<code>/ui.json`; translated tweak / app / category text lives in
//! `assets/lang/<code>/data.json`, keyed by the ids of `assets/data/*.json` (the English source).

use crate::core::catalog::{AppEntry, Category, Group, GroupOption, Preset, Tweak};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    EnUs,
    AzAz,
    RuRu,
    TrTr,
}

impl Lang {
    pub const ALL: [Lang; 4] = [Lang::EnUs, Lang::AzAz, Lang::RuRu, Lang::TrTr];

    pub fn code(self) -> &'static str {
        match self {
            Lang::EnUs => "en-US",
            Lang::AzAz => "az-AZ",
            Lang::RuRu => "ru-RU",
            Lang::TrTr => "tr-TR",
        }
    }

    /// The language's name in that language, as shown in the language picker.
    pub fn native_name(self) -> &'static str {
        match self {
            Lang::EnUs => "English",
            Lang::AzAz => "Azərbaycan dili",
            Lang::RuRu => "Русский",
            Lang::TrTr => "Türkçe",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL
            .into_iter()
            .find(|l| l.code().eq_ignore_ascii_case(code.trim()))
    }

    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Default, Deserialize)]
struct TweakText {
    label: Option<String>,
    undo_label: Option<String>,
    tooltip: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct GroupText {
    label: Option<String>,
    #[serde(default)]
    options: HashMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
struct AppText {
    name: Option<String>,
    desc: Option<String>,
}

/// Translated catalog text of one language (empty for English: the catalog itself is English).
#[derive(Debug, Default, Deserialize)]
struct Data {
    #[serde(default)]
    categories: HashMap<String, String>,
    #[serde(default)]
    tweaks: HashMap<String, TweakText>,
    #[serde(default)]
    groups: HashMap<String, GroupText>,
    #[serde(default)]
    apps: HashMap<String, AppText>,
    #[serde(default)]
    presets: HashMap<String, PresetText>,
}

#[derive(Debug, Default, Deserialize)]
struct PresetText {
    label: Option<String>,
    tooltip: Option<String>,
}

struct Bundle {
    ui: HashMap<String, String>,
    data: Data,
}

fn parse<T: for<'de> Deserialize<'de>>(name: &str, text: &str) -> T {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn bundles() -> &'static [Bundle; 4] {
    static B: OnceLock<[Bundle; 4]> = OnceLock::new();
    B.get_or_init(|| {
        [
            Bundle {
                ui: parse(
                    "en-US/ui.json",
                    include_str!("../assets/lang/en-US/ui.json"),
                ),
                data: Data::default(),
            },
            Bundle {
                ui: parse(
                    "az-AZ/ui.json",
                    include_str!("../assets/lang/az-AZ/ui.json"),
                ),
                data: parse(
                    "az-AZ/data.json",
                    include_str!("../assets/lang/az-AZ/data.json"),
                ),
            },
            Bundle {
                ui: parse(
                    "ru-RU/ui.json",
                    include_str!("../assets/lang/ru-RU/ui.json"),
                ),
                data: parse(
                    "ru-RU/data.json",
                    include_str!("../assets/lang/ru-RU/data.json"),
                ),
            },
            Bundle {
                ui: parse(
                    "tr-TR/ui.json",
                    include_str!("../assets/lang/tr-TR/ui.json"),
                ),
                data: parse(
                    "tr-TR/data.json",
                    include_str!("../assets/lang/tr-TR/data.json"),
                ),
            },
        ]
    })
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

pub fn lang() -> Lang {
    Lang::ALL[CURRENT.load(Ordering::Relaxed) as usize % Lang::ALL.len()]
}

pub fn set_lang(lang: Lang) {
    CURRENT.store(lang.index() as u8, Ordering::Relaxed);
}

fn bundle() -> &'static Bundle {
    &bundles()[lang().index()]
}

/// Looks `key` up in the current language, then in English.
fn lookup(key: &str) -> Option<&'static str> {
    bundle()
        .ui
        .get(key)
        .or_else(|| bundles()[0].ui.get(key))
        .map(String::as_str)
}

/// UI string for `key`; an unknown key is returned as is (and caught by the key test).
pub fn t(key: &'static str) -> &'static str {
    lookup(key).unwrap_or(key)
}

/// `t` with `{name}` placeholders replaced.
pub fn tf(key: &'static str, args: &[(&str, &str)]) -> String {
    fill(t(key), args)
}

/// Plural-aware `tf`: picks `key.one` / `key.few` / `key.many` / `key.other` for `n`.
pub fn tn(key: &'static str, n: usize, args: &[(&str, &str)]) -> String {
    let form = plural_form(lang(), n);
    let template = [
        format!("{key}.{form}"),
        format!("{key}.other"),
        key.to_string(),
    ]
    .iter()
    .find_map(|k| lookup(k))
    .unwrap_or(key);
    fill(template, args)
}

fn plural_form(lang: Lang, n: usize) -> &'static str {
    match lang {
        Lang::EnUs => {
            if n == 1 {
                "one"
            } else {
                "other"
            }
        }
        Lang::RuRu => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                "one"
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                "few"
            } else {
                "many"
            }
        }
        // Azerbaijani and Turkish keep the noun singular after a number.
        Lang::AzAz | Lang::TrTr => "other",
    }
}

/// Single-pass `{name}` substitution, so substituted values are never re-scanned.
fn fill(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => match args.iter().find(|(k, _)| *k == &after[..close]) {
                Some((_, v)) => {
                    out.push_str(v);
                    rest = &after[close + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---- Localized catalog text ------------------------------------------------------------------

pub fn category_name(c: &'static Category) -> &'static str {
    bundle()
        .data
        .categories
        .get(&c.id)
        .map_or(c.name.as_str(), String::as_str)
}

fn tweak_text(t: &Tweak) -> Option<&'static TweakText> {
    bundle().data.tweaks.get(&t.id)
}

pub fn tweak_label(t: &'static Tweak) -> &'static str {
    tweak_text(t)
        .and_then(|x| x.label.as_deref())
        .unwrap_or(&t.label)
}

pub fn tweak_undo_label(t: &'static Tweak) -> Option<&'static str> {
    tweak_text(t)
        .and_then(|x| x.undo_label.as_deref())
        .or(t.undo_label.as_deref())
}

pub fn tweak_tooltip(t: &'static Tweak) -> &'static str {
    tweak_text(t)
        .and_then(|x| x.tooltip.as_deref())
        .unwrap_or(&t.tooltip)
}

pub fn group_label(g: &'static Group) -> &'static str {
    bundle()
        .data
        .groups
        .get(&g.id)
        .and_then(|x| x.label.as_deref())
        .unwrap_or(&g.label)
}

pub fn option_label(g: &'static Group, o: &'static GroupOption) -> &'static str {
    bundle()
        .data
        .groups
        .get(&g.id)
        .and_then(|x| x.options.get(&o.tweak))
        .map_or(o.label.as_str(), String::as_str)
}

pub fn preset_label(p: &'static Preset) -> &'static str {
    bundle()
        .data
        .presets
        .get(&p.id)
        .and_then(|x| x.label.as_deref())
        .unwrap_or(&p.label)
}

pub fn preset_tooltip(p: &'static Preset) -> &'static str {
    bundle()
        .data
        .presets
        .get(&p.id)
        .and_then(|x| x.tooltip.as_deref())
        .unwrap_or(&p.tooltip)
}

fn app_text(a: &AppEntry) -> Option<&'static AppText> {
    bundle().data.apps.get(a.ids.first()?)
}

pub fn app_name(a: &'static AppEntry) -> &'static str {
    app_text(a)
        .and_then(|x| x.name.as_deref())
        .unwrap_or(&a.name)
}

pub fn app_desc(a: &'static AppEntry) -> &'static str {
    app_text(a)
        .and_then(|x| x.desc.as_deref())
        .unwrap_or(&a.desc)
}

// ---- Saved choice ------------------------------------------------------------------------------

fn saved_lang() -> Option<Lang> {
    Lang::from_code(&crate::settings::get("language")?)
}

/// Picks the startup language: `--lang=<code>` (not saved), then the saved choice, then English.
pub fn init() {
    let flag = std::env::args().find_map(|a| Lang::from_code(a.strip_prefix("--lang=")?));
    set_lang(flag.or_else(saved_lang).unwrap_or(Lang::EnUs));
}

/// Switches the language and remembers it for the next launch.
pub fn choose(lang: Lang) {
    set_lang(lang);
    crate::settings::set("language", lang.code());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::catalog::{apps, catalog};
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    const FORMS: [&str; 4] = [".one", ".few", ".many", ".other"];

    fn base(key: &str) -> &str {
        FORMS
            .iter()
            .find_map(|f| key.strip_suffix(f))
            .unwrap_or(key)
    }

    fn placeholders(s: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            let Some(j) = rest[i..].find('}') else { break };
            out.insert(rest[i + 1..i + j].to_string());
            rest = &rest[i + j + 1..];
        }
        out
    }

    #[test]
    fn every_language_has_the_same_keys_and_placeholders() {
        let en = &bundles()[0].ui;
        let en_bases: BTreeSet<&str> = en.keys().map(|k| base(k)).collect();
        for lang in Lang::ALL {
            let ui = &bundles()[lang.index()].ui;
            let bases: BTreeSet<&str> = ui.keys().map(|k| base(k)).collect();
            assert_eq!(
                bases,
                en_bases,
                "{}: key set differs from en-US",
                lang.code()
            );
            for (key, text) in ui {
                // Plural forms are compared with en-US's `.other`, plain keys with themselves.
                let reference = en
                    .get(key)
                    .or_else(|| en.get(&format!("{}.other", base(key))))
                    .expect(key);
                assert_eq!(
                    placeholders(text),
                    placeholders(reference),
                    "{}: {key}",
                    lang.code()
                );
                assert!(!text.trim().is_empty(), "{}: {key} is empty", lang.code());
            }
            // Every plural family needs the form its language actually selects.
            for key in ui.keys().filter(|k| k.ends_with(".other")) {
                for form in ["one", "other"] {
                    assert!(
                        ui.contains_key(&format!("{}.{form}", base(key))),
                        "{}: {key}",
                        lang.code()
                    );
                }
            }
        }
    }

    #[test]
    fn plural_forms_follow_each_language() {
        assert_eq!([1, 2].map(|n| plural_form(Lang::EnUs, n)), ["one", "other"]);
        assert_eq!(
            [1, 2, 5, 11, 12, 21, 22, 25].map(|n| plural_form(Lang::RuRu, n)),
            ["one", "few", "many", "many", "many", "one", "few", "many"]
        );
        assert_eq!(plural_form(Lang::AzAz, 1), "other");
    }

    #[test]
    fn placeholders_are_filled_once() {
        assert_eq!(
            fill("{a} and {b} {c}", &[("a", "{b}"), ("b", "x")]),
            "{b} and x {c}"
        );
        assert_eq!(fill("no braces } {", &[]), "no braces } {");
    }

    /// Scans the sources for `t("key")` / `tf("key"` / `tn("key"` calls and checks the key exists.
    #[test]
    fn every_key_used_in_source_exists() {
        fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut files,
        );
        let en = &bundles()[0].ui;
        let mut checked = 0;
        for file in files.into_iter().filter(|f| !f.ends_with("i18n.rs")) {
            let text = std::fs::read_to_string(&file).unwrap();
            for call in ["t(\"", "tf(\"", "tn(\""] {
                for (i, _) in text.match_indices(call) {
                    let before = text[..i].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let key = &text[i + call.len()..];
                    let key = &key[..key.find('"').unwrap()];
                    let ok = en.contains_key(key) || en.contains_key(&format!("{key}.other"));
                    assert!(ok, "{}: unknown i18n key {key:?}", file.display());
                    checked += 1;
                }
            }
        }
        assert!(checked > 40, "key scan found only {checked} calls");
    }

    #[test]
    fn translated_catalog_text_matches_real_ids() {
        let cat = catalog();
        for lang in [Lang::AzAz, Lang::RuRu, Lang::TrTr] {
            let data = &bundles()[lang.index()].data;
            let name = lang.code();
            for c in &cat.categories {
                assert!(
                    data.categories.contains_key(&c.id),
                    "{name}: category {}",
                    c.id
                );
            }
            for t in &cat.all_tweaks {
                let x = data
                    .tweaks
                    .get(&t.id)
                    .unwrap_or_else(|| panic!("{name}: tweak {}", t.id));
                assert!(x.label.is_some(), "{name}: {} label", t.id);
                assert_eq!(
                    x.undo_label.is_some(),
                    t.undo_label.is_some(),
                    "{name}: {} undo",
                    t.id
                );
                assert_eq!(
                    x.tooltip.is_some(),
                    !t.tooltip.is_empty(),
                    "{name}: {} tooltip",
                    t.id
                );
            }
            for g in &cat.groups {
                let x = data
                    .groups
                    .get(&g.id)
                    .unwrap_or_else(|| panic!("{name}: group {}", g.id));
                assert!(x.label.is_some());
                for o in &g.options {
                    assert!(
                        x.options.contains_key(&o.tweak),
                        "{name}: {} / {}",
                        g.id,
                        o.tweak
                    );
                }
            }
            for p in &cat.presets {
                let x = data
                    .presets
                    .get(&p.id)
                    .unwrap_or_else(|| panic!("{name}: preset {}", p.id));
                assert!(x.label.is_some() && x.tooltip.is_some(), "{name}: {}", p.id);
            }
            for a in apps() {
                let x = data
                    .apps
                    .get(&a.ids[0])
                    .unwrap_or_else(|| panic!("{name}: app {}", a.ids[0]));
                assert!(x.name.is_some() && x.desc.is_some(), "{name}: {}", a.ids[0]);
            }
            let known = |id: &str| cat.all_tweaks.iter().any(|t| t.id == id);
            assert!(
                data.tweaks.keys().all(|k| known(k)),
                "{name}: unknown tweak id"
            );
            assert!(
                data.apps
                    .keys()
                    .all(|k| apps().iter().any(|a| a.ids[0] == *k)),
                "{name}: unknown app id"
            );
        }
    }
}
