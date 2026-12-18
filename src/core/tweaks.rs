use super::catalog::{self, Scope, Tweak};
use super::ps::{self, quote};
use super::regfile::{self, State};
use super::target::{self, Target};

pub fn windows_build() -> u32 {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    winreg::RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

pub fn is_supported(t: &Tweak, build: u32) -> bool {
    t.min_build.is_none_or(|min| build >= min)
}

/// Whether the tweak can be reverted from the app.
pub fn can_undo(t: &Tweak) -> bool {
    t.undo_reg.is_some()
        || super::network::can_undo(&t.id)
        || matches!(
            t.id.as_str(),
            "EnableWindowsSandbox"
                | "EnableWindowsSubsystemForLinux"
                | "DisableStoreSearchSuggestions"
        )
}

const TELEMETRY_TASKS: &[(&str, &str)] = &[
    (
        "\\Microsoft\\Windows\\Application Experience\\",
        "Microsoft Compatibility Appraiser",
    ),
    (
        "\\Microsoft\\Windows\\Application Experience\\",
        "Microsoft Compatibility Appraiser Exp",
    ),
    (
        "\\Microsoft\\Windows\\Application Experience\\",
        "ProgramDataUpdater",
    ),
    (
        "\\Microsoft\\Windows\\Application Experience\\",
        "StartupAppTask",
    ),
    (
        "\\Microsoft\\Windows\\Customer Experience Improvement Program\\",
        "Consolidator",
    ),
    (
        "\\Microsoft\\Windows\\Customer Experience Improvement Program\\",
        "UsbCeip",
    ),
    (
        "\\Microsoft\\Windows\\DiskDiagnostic\\",
        "Microsoft-Windows-DiskDiagnosticDataCollector",
    ),
    ("\\Microsoft\\Windows\\Autochk\\", "Proxy"),
];

fn telemetry_tasks(enable: bool) -> Result<(), String> {
    let verb = if enable { "Enable" } else { "Disable" };
    let mut script = String::new();
    for (path, name) in TELEMETRY_TASKS {
        script.push_str(&format!(
            "if (Get-ScheduledTask -TaskPath {} -TaskName {} -ErrorAction SilentlyContinue) {{ {verb}-ScheduledTask -TaskPath {0} -TaskName {1} | Out-Null }}\n",
            quote(path),
            quote(name)
        ));
    }
    check(ps::run(&script))
}

fn check(o: ps::Output) -> Result<(), String> {
    if o.ok {
        Ok(())
    } else {
        Err(o.text)
    }
}

pub fn remove_appx(names: &[&str], scope: &super::apps::AppScope) -> Result<(), String> {
    use super::apps::AppScope;
    let (get, remove, provisioned) = match scope {
        AppScope::AllUsers => ("-AllUsers".to_string(), "-AllUsers".to_string(), true),
        AppScope::CurrentUser => (String::new(), String::new(), false),
        AppScope::User(name) => {
            let sid = target::profile(name)
                .map(|p| p.sid)
                .ok_or_else(|| format!("profile '{name}' not found"))?;
            (format!("-User {sid}"), format!("-User {sid}"), false)
        }
    };
    let mut script = String::new();
    for n in names {
        let pat = quote(&format!("*{n}*"));
        script.push_str(&format!(
            "Get-AppxPackage {get} -Name {pat} | ForEach-Object {{ Remove-AppxPackage -Package $_.PackageFullName {remove} -ErrorAction Continue }}\n"
        ));
        if provisioned {
            script.push_str(&format!(
                "Get-AppxProvisionedPackage -Online | Where-Object {{ $_.DisplayName -like {pat} }} | ForEach-Object {{ Remove-AppxProvisionedPackage -Online -PackageName $_.PackageName | Out-Null }}\n"
            ));
        }
    }
    check(ps::run(&script))
}

fn winget_uninstall(id: &str) -> Result<(), String> {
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
    if o.ok {
        Ok(())
    } else {
        Err(o.text)
    }
}

fn optional_feature(name: &str, enable: bool) -> Result<(), String> {
    let cmd = if enable {
        format!(
            "Enable-WindowsOptionalFeature -Online -FeatureName {name} -All -NoRestart | Out-Null"
        )
    } else {
        format!("Disable-WindowsOptionalFeature -Online -FeatureName {name} -NoRestart | Out-Null")
    };
    check(ps::run(&cmd))
}

fn special(id: &str, apply: bool, target: &Target) -> Result<(), String> {
    use super::apps::AppScope;
    match (id, apply) {
        ("DisableTelemetry", a) => telemetry_tasks(!a),
        ("DisableBing", true) => remove_appx(&["Microsoft.BingSearch"], &AppScope::AllUsers),
        ("DisableCopilot", true) => {
            remove_appx(&["Microsoft.Copilot"], &AppScope::AllUsers)?;
            // Best effort: the store variant is only present on some builds.
            let _ = winget_uninstall("XP9CXNGPPJ97XX");
            Ok(())
        }
        ("DisableWidgets", true) => {
            let _ = ps::run("Get-Process *Widget* -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue");
            remove_appx(
                &[
                    "Microsoft.StartExperiencesApp",
                    "MicrosoftWindows.Client.WebExperience",
                    "Microsoft.WidgetsPlatformRuntime",
                ],
                &AppScope::AllUsers,
            )
        }
        ("DisableStoreSearchSuggestions", a) => store_suggestions(target, !a),
        ("EnableWindowsSandbox", a) => optional_feature("Containers-DisposableClientVM", a),
        ("EnableWindowsSubsystemForLinux", a) => {
            optional_feature("VirtualMachinePlatform", a)?;
            optional_feature("Microsoft-Windows-Subsystem-Linux", a)
        }
        _ => super::network::apply_special(id, apply),
    }
}

fn import_for(text: &str, target: &Target) -> Result<(), String> {
    // Only documents that touch HKCU need the target's hive.
    if target::normalize(target) == Target::CurrentUser
        || !text.to_lowercase().contains("hkey_current_user")
    {
        return regfile::import(text);
    }
    target::with_hkcu(target, |mount| match mount {
        Some(m) => regfile::import(&regfile::redirect_hkcu(text, m)),
        None => regfile::import(text),
    })?
}

pub fn apply(t: &Tweak, target: &Target) -> Result<(), String> {
    if let Some(file) = &t.reg {
        let text = catalog::reg_text(file, false).ok_or_else(|| format!("missing {file}"))?;
        import_for(text, target)?;
    }
    special(&t.id, true, target)
}

pub fn undo(t: &Tweak, target: &Target) -> Result<(), String> {
    if let Some(file) = &t.undo_reg {
        let text = catalog::reg_text(file, true).ok_or_else(|| format!("missing {file}"))?;
        import_for(text, target)?;
    }
    special(&t.id, false, target)
}

/// Registry-detectable state of a tweak (features without registry backing are `Unknown`).
/// `hkcu_mount` redirects `HKEY_CURRENT_USER` reads to another loaded hive.
pub fn detect(t: &Tweak, hkcu_mount: Option<&str>) -> State {
    t.reg
        .as_deref()
        .and_then(|f| catalog::reg_text(f, false))
        .map_or(State::Unknown, |text| {
            regfile::detect_in(&regfile::parse(text), hkcu_mount)
        })
}

/// Detects every tweak of a page for a target, loading its hive once.
pub fn detect_all(target: &Target, scope: Scope) -> Result<Vec<(&'static str, bool)>, String> {
    let cat = catalog::catalog();
    let mut states = target::with_hkcu(target, |mount| {
        cat.all_tweaks
            .iter()
            .filter(|t| cat.scope_of_category(&t.category) == scope)
            .map(|t| (t.id.as_str(), detect(t, mount) == State::Applied))
            .collect::<Vec<_>>()
    })?;
    states.extend(match scope {
        Scope::General => special_states(target),
        Scope::Network => super::network::special_states(),
    });
    Ok(states)
}

fn store_disabled(target: &Target) -> bool {
    let paths = target::store_db_paths(target);
    if paths.is_empty() {
        return false;
    }
    let list = paths.iter().map(|p| quote(p)).collect::<Vec<_>>().join(",");
    let script = format!(
        "$e=[Security.Principal.SecurityIdentifier]::new('S-1-1-0'); $ok=$true; \
         foreach($p in @({list})){{ \
           if(-not (Test-Path -LiteralPath $p)){{ $ok=$false; continue }}; \
           $d=$false; foreach($r in (Get-Acl -LiteralPath $p).Access){{ \
             if($r.AccessControlType -eq 'Deny' -and ($r.FileSystemRights -band 'FullControl') -ne 0){{ \
               try{{ if($r.IdentityReference.Translate([Security.Principal.SecurityIdentifier]) -eq $e){{ $d=$true }} }}catch{{}} }} }}; \
           if(-not $d){{ $ok=$false }} }}; \
         $ok"
    );
    let o = ps::run(&script);
    o.ok && o.text.trim().eq_ignore_ascii_case("true")
}

fn store_suggestions(target: &Target, enable: bool) -> Result<(), String> {
    let paths = target::store_db_paths(target);
    if paths.is_empty() {
        return Err("no target profile could be resolved".into());
    }
    let list = paths.iter().map(|p| quote(p)).collect::<Vec<_>>().join(",");
    let script = if enable {
        // Restore access, drop the EVERYONE deny rule, delete the file so Windows recreates it.
        format!(
            "$e=[Security.Principal.SecurityIdentifier]::new('S-1-1-0'); \
             foreach($p in @({list})){{ if(-not (Test-Path -LiteralPath $p)){{ continue }}; \
               takeown /F $p /A | Out-Null; icacls $p /grant '*S-1-5-32-544:F' /C | Out-Null; \
               $acl=Get-Acl -LiteralPath $p; \
               foreach($r in @($acl.Access)){{ if($r.AccessControlType -eq 'Deny'){{ try{{ if($r.IdentityReference.Translate([Security.Principal.SecurityIdentifier]) -eq $e){{ $null=$acl.RemoveAccessRuleSpecific($r) }} }}catch{{}} }} }}; \
               Set-Acl -LiteralPath $p -AclObject $acl; Remove-Item -LiteralPath $p -Force }}"
        )
    } else {
        // Create the (possibly absent) database and deny EVERYONE access so Windows cannot fill it.
        format!(
            "$e=[Security.Principal.SecurityIdentifier]::new('S-1-1-0'); \
             foreach($p in @({list})){{ \
               if(-not (Test-Path -LiteralPath $p)){{ New-Item -ItemType Directory -Force -Path (Split-Path $p) | Out-Null; New-Item -ItemType File -Force -Path $p | Out-Null }}; \
               $acl=Get-Acl -LiteralPath $p; \
               $acl.SetAccessRule([Security.AccessControl.FileSystemAccessRule]::new($e,'FullControl','Deny')) | Out-Null; \
               Set-Acl -LiteralPath $p -AclObject $acl }}"
        )
    };
    check(ps::run(&script))
}

/// Machine-level features without registry backing: sandbox, WSL, Store search suggestions.
fn special_states(target: &Target) -> Vec<(&'static str, bool)> {
    let o = ps::run(
        "(Get-WindowsOptionalFeature -Online | Where-Object { $_.State -eq 'Enabled' } | ForEach-Object { $_.FeatureName }) -join ','",
    );
    let has = |n: &str| o.ok && o.text.split(',').any(|f| f.trim().eq_ignore_ascii_case(n));
    vec![
        ("EnableWindowsSandbox", has("Containers-DisposableClientVM")),
        (
            "EnableWindowsSubsystemForLinux",
            has("Microsoft-Windows-Subsystem-Linux"),
        ),
        ("DisableStoreSearchSuggestions", store_disabled(target)),
    ]
}

pub fn restart_explorer() {
    let _ = ps::run_program("taskkill.exe", &["/F", "/IM", "explorer.exe"]);
    let _ = std::process::Command::new("explorer.exe").spawn();
}

pub fn create_restore_point() -> Result<(), String> {
    check(ps::run(
        "Enable-ComputerRestore -Drive \"$env:SystemDrive\\\" -ErrorAction SilentlyContinue; \
         Checkpoint-Computer -Description 'WindowsTweakerPlus' -RestorePointType MODIFY_SETTINGS",
    ))
}
