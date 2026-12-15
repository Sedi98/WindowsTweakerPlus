//! Preferences shared by the Tweaks / Debloat footers and the Settings page, so both show the same values.
use crate::core::apps::AppScope;
use crate::core::target::{self, Target};
use gpui_kit::component::IndexPath;
use gpui_kit::*;

pub struct Prefs {
    pub restart_explorer: bool,
    pub restore_point: bool,
    pub target: Target,
    pub targets: Vec<Target>,
    pub scope: AppScope,
    pub scopes: Vec<AppScope>,
}

impl Prefs {
    pub fn new() -> Self {
        let others = || {
            target::profiles()
                .into_iter()
                .map(|p| p.name)
                .filter(|n| !n.eq_ignore_ascii_case(&target::current_user()))
        };
        let mut targets = vec![Target::CurrentUser, Target::DefaultProfile];
        targets.extend(others().map(Target::User));
        let mut scopes = vec![AppScope::AllUsers, AppScope::CurrentUser];
        scopes.extend(others().map(AppScope::User));
        Self {
            restart_explorer: true,
            restore_point: true,
            target: Target::CurrentUser,
            targets,
            scope: AppScope::AllUsers,
            scopes,
        }
    }
}

/// Position of `value` in `list` as a picker index (first row when absent).
pub fn index_of<T: PartialEq>(list: &[T], value: &T) -> IndexPath {
    IndexPath::default().row(list.iter().position(|v| v == value).unwrap_or(0))
}

pub fn labels<T>(list: &[T], label: impl Fn(&T) -> String) -> Vec<SharedString> {
    list.iter().map(|v| SharedString::from(label(v))).collect()
}
