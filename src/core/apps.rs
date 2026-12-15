use super::catalog::{AppEntry, RemovalMethod};
use super::{ps, target, tweaks};
use crate::i18n::{t, tf};
use std::collections::HashSet;

/// Whose copy of an Appx package is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppScope {
    /// Every profile plus the provisioned image, so new accounts do not get the app back.
    AllUsers,
    CurrentUser,
    User(String),
}

impl AppScope {
    pub fn label(&self) -> String {
        match self {
            AppScope::AllUsers => t("scope.all").into(),
            AppScope::CurrentUser => t("scope.current").into(),
            AppScope::User(n) => tf("target.user", &[("name", n)]),
        }
    }
}

/// Lower-cased names of Appx packages installed in the given scope.
pub fn installed_packages(scope: &AppScope) -> HashSet<String> {
    let script = match scope {
        AppScope::AllUsers => "try { $p = Get-AppxPackage -AllUsers } catch { $p = Get-AppxPackage }; $p | ForEach-Object { $_.Name }".to_string(),
        AppScope::CurrentUser => "Get-AppxPackage | ForEach-Object { $_.Name }".to_string(),
        AppScope::User(n) => match target::profile(n) {
            Some(p) => format!("Get-AppxPackage -User {} | ForEach-Object {{ $_.Name }}", p.sid),
            None => return HashSet::new(),
        },
    };
    let o = ps::run(&script);
    if !o.ok {
        return HashSet::new();
    }
    o.text
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect()
}

/// `None` when the installation state cannot be known (WinGet apps).
pub fn is_installed(app: &AppEntry, installed: &HashSet<String>) -> bool {
    match app.method {
        RemovalMethod::WinGet => true,
        RemovalMethod::Appx => app.ids.iter().any(|id| {
            let id = id.to_lowercase();
            installed.iter().any(|name| name.contains(&id))
        }),
    }
}

const EDGE_IDS: [&str; 2] = ["Microsoft.Edge", "XPFFTQ037JWMHS"];

pub fn is_edge(app: &AppEntry) -> bool {
    app.ids.iter().any(|id| EDGE_IDS.contains(&id.as_str()))
}

fn edge_installed() -> bool {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .any(|base| {
            std::path::Path::new(&base)
                .join("Microsoft\\Edge\\Application\\msedge.exe")
                .exists()
        })
}

/// Uninstalls Edge even though Windows blocks it: unlocks `AllowUninstall`, plants the stub
/// Windows checks for, runs Edge's own uninstaller with `--force-uninstall`, then removes leftovers.
pub fn force_remove_edge() -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use winreg::enums::*;
    use winreg::RegKey;
    let err = |e: std::io::Error| e.to_string();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (update, _) = hklm
        .create_subkey_with_flags(
            "SOFTWARE\\Microsoft\\EdgeUpdateDev",
            KEY_WRITE | KEY_WOW64_32KEY,
        )
        .map_err(err)?;
    update.set_value("AllowUninstall", &"").map_err(err)?;

    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let stub =
        std::path::PathBuf::from(&root).join("SystemApps\\Microsoft.MicrosoftEdge_8wekyb3d8bbwe");
    std::fs::create_dir_all(&stub).map_err(err)?;
    std::fs::write(stub.join("MicrosoftEdge.exe"), b"").map_err(err)?;

    let uninstall: String = hklm
        .open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Microsoft Edge",
            KEY_READ | KEY_WOW64_32KEY,
        )
        .and_then(|k| k.get_value("UninstallString"))
        .map_err(|_| "Edge uninstaller could not be found".to_string())?;
    let status = std::process::Command::new("cmd.exe")
        .raw_arg(format!("/c {uninstall} --force-uninstall"))
        .creation_flags(0x0800_0000)
        .status()
        .map_err(err)?;
    if !status.success() {
        return Err(format!("Edge uninstaller exited with {status}"));
    }

    let var = |n: &str| std::env::var(n).unwrap_or_default();
    let leftovers = [
        format!("{}\\Microsoft\\Windows\\Start Menu\\Programs\\Microsoft Edge.lnk", var("ProgramData")),
        format!("{}\\Microsoft\\Internet Explorer\\Quick Launch\\Microsoft Edge.lnk", var("APPDATA")),
        format!("{}\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\\Microsoft Edge.lnk", var("APPDATA")),
        format!("{}\\Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\\Tombstones\\Microsoft Edge.lnk", var("APPDATA")),
        format!("{}\\Desktop\\Microsoft Edge.lnk", var("PUBLIC")),
        format!("{}\\Desktop\\Microsoft Edge.lnk", var("USERPROFILE")),
    ];
    for path in leftovers {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir_all(&stub);

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    for sub in [
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run",
    ] {
        if let Ok(key) = hkcu.open_subkey_with_flags(sub, KEY_WRITE) {
            for name in [
                "MicrosoftEdgeAutoLaunch_A9F6DCE4ABADF4F51CF45CD7129E3C6C",
                "Microsoft Edge Update",
            ] {
                let _ = key.delete_value(name);
            }
        }
    }
    Ok(())
}

pub fn remove(app: &AppEntry, scope: &AppScope) -> Result<(), String> {
    match app.method {
        RemovalMethod::Appx => {
            let ids: Vec<&str> = app.ids.iter().map(String::as_str).collect();
            tweaks::remove_appx(&ids, scope)
        }
        RemovalMethod::WinGet => {
            let mut last = Ok(());
            for id in &app.ids {
                let o = ps::run_program(
                    "winget.exe",
                    &[
                        "uninstall",
                        "--accept-source-agreements",
                        "--disable-interactivity",
                        "--id",
                        id,
                    ],
                );
                if !o.ok {
                    last = Err(o.text);
                }
            }
            // winget cannot uninstall Edge on most systems; fall back to the forced removal.
            if is_edge(app) && edge_installed() {
                return force_remove_edge();
            }
            if is_edge(app) {
                Ok(())
            } else {
                last
            }
        }
    }
}
