//! Static catalog of tweaks and removable apps, loaded from the embedded JSON files.
use include_dir::{include_dir, Dir};
use serde::Deserialize;
use std::sync::OnceLock;

static REGS: Dir = include_dir!("$CARGO_MANIFEST_DIR/assets/reg");

#[derive(Debug, Clone, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    /// Shown on the Network page instead of the Tweaks page.
    #[serde(default)]
    pub network: bool,
}

/// Which page a tweak belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    General,
    Network,
}

/// A one-click selection on the Network page: the toggles to check (all others are unchecked)
/// and the option to pick in each listed group.
#[derive(Debug, Clone, Deserialize)]
pub struct Preset {
    pub id: String,
    pub label: String,
    pub tooltip: String,
    pub tweaks: Vec<String>,
    #[serde(default)]
    pub groups: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tweak {
    pub id: String,
    pub label: String,
    pub undo_label: Option<String>,
    pub tooltip: String,
    pub category: String,
    pub reg: Option<String>,
    pub undo_reg: Option<String>,
    pub min_build: Option<u32>,
    pub reboot: bool,
    pub recommended: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GroupOption {
    pub tweak: String,
    pub label: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Group {
    pub id: String,
    pub category: String,
    pub label: String,
    pub options: Vec<GroupOption>,
}

#[derive(Debug, Deserialize)]
pub struct Catalog {
    pub categories: Vec<Category>,
    /// Tweaks that are plain toggles (not part of a multiple-choice group).
    pub tweaks: Vec<Tweak>,
    pub all_tweaks: Vec<Tweak>,
    pub groups: Vec<Group>,
    #[serde(default)]
    pub presets: Vec<Preset>,
}

impl Catalog {
    pub fn scope_of_category(&self, id: &str) -> Scope {
        if self.categories.iter().any(|c| c.id == id && c.network) {
            Scope::Network
        } else {
            Scope::General
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Recommendation {
    Safe,
    Optional,
    Unsafe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum RemovalMethod {
    Appx,
    WinGet,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AppEntry {
    pub ids: Vec<String>,
    pub name: String,
    pub desc: String,
    pub rec: Recommendation,
    pub default: bool,
    pub method: RemovalMethod,
}

pub fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        let mut c: Catalog = serde_json::from_str(include_str!("../../assets/data/tweaks.json"))
            .expect("tweaks.json");
        c.categories.sort_by_key(|c| c.name.to_lowercase());
        c
    })
}

pub fn apps() -> &'static [AppEntry] {
    static A: OnceLock<Vec<AppEntry>> = OnceLock::new();
    A.get_or_init(|| {
        let mut v: Vec<AppEntry> =
            serde_json::from_str(include_str!("../../assets/data/apps.json")).expect("apps.json");
        v.sort_by_key(|a| a.name.to_lowercase());
        v
    })
}

pub fn tweak(id: &str) -> Option<&'static Tweak> {
    catalog().all_tweaks.iter().find(|t| t.id == id)
}

/// Embedded `.reg` text; `undo` selects the reverting file.
pub fn reg_text(file: &str, undo: bool) -> Option<&'static str> {
    let path = if undo {
        format!("undo/{file}")
    } else {
        file.to_string()
    };
    REGS.get_file(path)?.contents_utf8()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_referenced_reg_file_is_embedded() {
        for t in &catalog().all_tweaks {
            if let Some(f) = &t.reg {
                assert!(reg_text(f, false).is_some(), "missing apply file {f}");
            }
            if let Some(f) = &t.undo_reg {
                assert!(reg_text(f, true).is_some(), "missing undo file {f}");
            }
        }
        assert!(apps().len() > 100);
    }

    #[test]
    fn presets_reference_real_ids() {
        let cat = catalog();
        for p in &cat.presets {
            for id in &p.tweaks {
                let t = tweak(id).unwrap_or_else(|| panic!("{}: {id}", p.id));
                assert_eq!(cat.scope_of_category(&t.category), Scope::Network);
            }
            for (g, opt) in &p.groups {
                let group = cat.groups.iter().find(|x| &x.id == g).expect("group");
                assert!(group.options.iter().any(|o| &o.tweak == opt), "{}", p.id);
            }
        }
    }

    #[test]
    fn network_special_tweaks_exist() {
        for t in &catalog().all_tweaks {
            if super::super::network::is_special(&t.id) {
                assert_eq!(
                    catalog().scope_of_category(&t.category),
                    Scope::Network,
                    "{}",
                    t.id
                );
            }
        }
    }

    #[test]
    fn group_options_resolve() {
        for g in &catalog().groups {
            for o in &g.options {
                assert!(tweak(&o.tweak).is_some(), "{}", o.tweak);
            }
        }
    }
}
