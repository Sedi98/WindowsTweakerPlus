//! Who a tweak is applied to: the current user, another local profile, or the Default profile (Sysprep / new users).
use super::ps;
use crate::i18n::{t, tf};
use std::sync::Mutex;
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    CurrentUser,
    User(String),
    /// The Default profile template: affects every account created afterwards (Sysprep scenario).
    DefaultProfile,
}

#[derive(Debug, Clone)]
pub struct Profile {
    pub name: String,
    pub sid: String,
    pub path: String,
}

impl Target {
    pub fn label(&self) -> String {
        match self {
            Target::CurrentUser => tf("target.current", &[("name", &current_user())]),
            Target::User(name) => tf("target.user", &[("name", name)]),
            Target::DefaultProfile => t("target.default").into(),
        }
    }
}

pub fn current_user() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())
}

pub fn default_profile_path() -> String {
    format!("{}\\Users\\Default", system_drive())
}

/// Local user profiles that have a registry hive (system service accounts are skipped).
pub fn profiles() -> Vec<Profile> {
    let Ok(list) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\ProfileList")
    else {
        return Vec::new();
    };
    let mut out: Vec<Profile> = list
        .enum_keys()
        .flatten()
        .filter(|sid| sid.starts_with("S-1-5-21-") || sid.starts_with("S-1-12-1-"))
        .filter_map(|sid| {
            let path: String = list
                .open_subkey(&sid)
                .ok()?
                .get_value("ProfileImagePath")
                .ok()?;
            let name = path.rsplit('\\').next()?.to_string();
            std::path::Path::new(&path)
                .join("NTUSER.DAT")
                .exists()
                .then_some(Profile { name, sid, path })
        })
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

pub fn profile(name: &str) -> Option<Profile> {
    profiles()
        .into_iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))
}

/// Normalises `User(name)` naming the running user to `CurrentUser`.
pub fn normalize(target: &Target) -> Target {
    match target {
        Target::User(n) if n.eq_ignore_ascii_case(&current_user()) => Target::CurrentUser,
        other => other.clone(),
    }
}

/// Profile directories whose per-user files a target touches.
pub fn profile_dirs(target: &Target) -> Vec<String> {
    match normalize(target) {
        Target::CurrentUser => std::env::var("USERPROFILE").into_iter().collect(),
        Target::User(n) => profile(&n).map(|p| p.path).into_iter().collect(),
        Target::DefaultProfile => {
            let mut v: Vec<String> = profiles().into_iter().map(|p| p.path).collect();
            v.push(default_profile_path());
            v
        }
    }
}

static HIVE_LOCK: Mutex<()> = Mutex::new(());

struct LoadedHive {
    mount: String,
    unload: bool,
}

impl Drop for LoadedHive {
    fn drop(&mut self) {
        if !self.unload {
            return;
        }
        for _ in 0..10 {
            if ps::run_program("reg.exe", &["unload", &format!("HKU\\{}", self.mount)]).ok {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}

fn load(mount: &str, dat: &str) -> Result<LoadedHive, String> {
    let o = ps::run_program("reg.exe", &["load", &format!("HKU\\{mount}"), dat]);
    if o.ok {
        Ok(LoadedHive {
            mount: mount.into(),
            unload: true,
        })
    } else {
        Err(format!("cannot load {dat}: {}", o.text))
    }
}

/// Runs `f` with the registry root that stands in for `HKEY_CURRENT_USER` of the target.
/// `None` means the real `HKEY_CURRENT_USER`; `Some("<mount>")` is a subkey of `HKEY_USERS`.
/// Offline hives are loaded for the duration of the call and unloaded afterwards.
pub fn with_hkcu<R>(target: &Target, f: impl FnOnce(Option<&str>) -> R) -> Result<R, String> {
    let _guard = HIVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    match normalize(target) {
        Target::CurrentUser => Ok(f(None)),
        Target::User(name) => {
            let p = profile(&name).ok_or_else(|| format!("profile '{name}' not found"))?;
            if RegKey::predef(HKEY_USERS).open_subkey(&p.sid).is_ok() {
                return Ok(f(Some(&p.sid))); // already loaded (user is logged in)
            }
            let hive = load("WtpTargetUser", &format!("{}\\NTUSER.DAT", p.path))?;
            let r = f(Some(&hive.mount));
            drop(hive);
            Ok(r)
        }
        Target::DefaultProfile => {
            let hive = load(
                "WtpDefaultProfile",
                &format!("{}\\NTUSER.DAT", default_profile_path()),
            )?;
            let r = f(Some(&hive.mount));
            drop(hive);
            Ok(r)
        }
    }
}

/// Local Store database path for each profile directory.
pub fn store_db_paths(target: &Target) -> Vec<String> {
    profile_dirs(target)
        .into_iter()
        .map(|d| format!("{d}\\AppData\\Local\\Packages\\Microsoft.WindowsStore_8wekyb3d8bbwe\\LocalState\\store.db"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_local_profiles_and_resolves_paths() {
        let all = profiles();
        println!("profiles: {all:?}");
        assert!(all
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&current_user())));
        assert_eq!(
            normalize(&Target::User(current_user().to_uppercase())),
            Target::CurrentUser
        );
        let default_paths = store_db_paths(&Target::DefaultProfile);
        assert!(default_paths.len() > all.len() - 1);
        assert!(default_paths.last().unwrap().contains("Default"));
    }

    #[test]
    fn detects_for_current_user_and_default_profile_without_panicking() {
        let current = crate::core::tweaks::detect_all(
            &Target::CurrentUser,
            crate::core::catalog::Scope::General,
        )
        .expect("current user");
        println!("detected {}", current.len());
        assert!(current.len() > 80);
        assert!(current
            .iter()
            .any(|(id, _)| *id == "DisableStoreSearchSuggestions"));
        // Needs administrator rights to load the hive: Err when unelevated, Ok when elevated.
        let default = crate::core::tweaks::detect_all(
            &Target::DefaultProfile,
            crate::core::catalog::Scope::General,
        );
        println!(
            "default profile detection: {:?}",
            default.as_ref().map(|v| v.len())
        );
    }
}
