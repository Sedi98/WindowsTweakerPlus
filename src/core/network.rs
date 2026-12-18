//! Network tweaks that the registry alone cannot express (adapter offloads, TCP templates, DNS
//! servers) plus the one-shot repair tools of the Network page. All of it is machine-wide.
use super::ps::{self, quote};
use std::collections::HashMap;

/// Ids handled by [`apply_special`] / [`special_states`] (used by the catalog consistency tests).
#[cfg(test)]
pub fn is_special(id: &str) -> bool {
    matches!(
        id,
        "DisableNagle"
            | "DisableRsc"
            | "DisableLso"
            | "DisableAdapterPowerSaving"
            | "AutoTuningNormal"
            | "AutoTuningRestricted"
            | "AutoTuningDisabled"
            | "CongestionCubic"
            | "CongestionCtcp"
            | "DnsAutomatic"
            | "DnsCloudflare"
            | "DnsGoogle"
            | "DnsQuad9"
    )
}

/// Whether the tweak can be reverted (the toggles; group options are replaced by another option).
pub fn can_undo(id: &str) -> bool {
    matches!(
        id,
        "DisableNagle" | "DisableRsc" | "DisableLso" | "DisableAdapterPowerSaving"
    )
}

/// (tweak id, IPv4 servers) of the selectable DNS providers.
const DNS: &[(&str, &[&str])] = &[
    ("DnsCloudflare", &["1.1.1.1", "1.0.0.1"]),
    ("DnsGoogle", &["8.8.8.8", "8.8.4.4"]),
    ("DnsQuad9", &["9.9.9.9", "149.112.112.112"]),
];

const IFACES: &str = "HKLM:\\SYSTEM\\CurrentControlSet\\Services\\Tcpip\\Parameters\\Interfaces";

fn check(o: ps::Output) -> Result<(), String> {
    if o.ok {
        Ok(())
    } else {
        Err(o.text)
    }
}

fn nagle(enable: bool) -> Result<(), String> {
    let body = if enable {
        "New-ItemProperty -Path $k -Name TcpAckFrequency -Value 1 -PropertyType DWord -Force | Out-Null; \
         New-ItemProperty -Path $k -Name TCPNoDelay -Value 1 -PropertyType DWord -Force | Out-Null"
    } else {
        "Remove-ItemProperty -Path $k -Name TcpAckFrequency -ErrorAction SilentlyContinue; \
         Remove-ItemProperty -Path $k -Name TCPNoDelay -ErrorAction SilentlyContinue"
    };
    check(ps::run(&format!(
        "Get-NetAdapter -Physical | ForEach-Object {{ $k = '{IFACES}\\' + $_.InterfaceGuid; \
         if (Test-Path -LiteralPath $k) {{ {body} }} }}"
    )))
}

fn dns(id: &str) -> Result<(), String> {
    let servers = match DNS.iter().find(|(i, _)| *i == id) {
        Some((_, s)) => format!(
            "-ServerAddresses @({})",
            s.iter().map(|a| quote(a)).collect::<Vec<_>>().join(",")
        ),
        None => "-ResetServerAddresses".to_string(),
    };
    check(ps::run(&format!(
        "Get-NetAdapter -Physical | Where-Object {{ $_.Status -eq 'Up' }} | ForEach-Object {{ \
         Set-DnsClientServerAddress -InterfaceIndex $_.ifIndex {servers} }}; Clear-DnsClientCache"
    )))
}

/// Applies (or reverts) a tweak from [`is_special`]; unknown ids are a no-op.
pub fn apply_special(id: &str, apply: bool) -> Result<(), String> {
    let tcp = |args: &str| {
        check(ps::run(&format!(
            "Set-NetTCPSetting -SettingName InternetCustom {args}"
        )))
    };
    match id {
        "DisableNagle" => nagle(apply),
        "DisableRsc" => check(ps::run(&format!(
            "Set-NetOffloadGlobalSetting -ReceiveSegmentCoalescing {}",
            if apply { "Disabled" } else { "Enabled" }
        ))),
        "DisableLso" => check(ps::run(&format!(
            "Get-NetAdapter -Physical | ForEach-Object {{ {}-NetAdapterLso -Name $_.Name -ErrorAction SilentlyContinue }}",
            if apply { "Disable" } else { "Enable" }
        ))),
        "DisableAdapterPowerSaving" => check(ps::run(&format!(
            "Get-NetAdapter -Physical | ForEach-Object {{ \
             Set-NetAdapterPowerManagement -Name $_.Name -AllowComputerToTurnOffDevice {} -ErrorAction SilentlyContinue }}",
            if apply { "Disabled" } else { "Enabled" }
        ))),
        "AutoTuningNormal" => tcp("-AutoTuningLevelLocal Normal"),
        "AutoTuningRestricted" => tcp("-AutoTuningLevelLocal Restricted"),
        "AutoTuningDisabled" => tcp("-AutoTuningLevelLocal Disabled"),
        "CongestionCubic" => tcp("-CongestionProvider CUBIC"),
        "CongestionCtcp" => tcp("-CongestionProvider CTCP"),
        "DnsAutomatic" | "DnsCloudflare" | "DnsGoogle" | "DnsQuad9" => dns(id),
        _ => Ok(()),
    }
}

/// Live state of every [`is_special`] tweak, read with a single PowerShell run.
pub fn special_states() -> Vec<(&'static str, bool)> {
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
         $t = Get-NetTCPSetting -SettingName InternetCustom; \
         'auto=' + $t.AutoTuningLevelLocal; 'cc=' + $t.CongestionProvider; \
         'rsc=' + (Get-NetOffloadGlobalSetting).ReceiveSegmentCoalescing; \
         $all = @(Get-NetAdapter -Physical); \
         $lso = @($all | ForEach-Object {{ Get-NetAdapterLso -Name $_.Name }}); \
         'lso=' + ($lso.Count -gt 0 -and @($lso | Where-Object {{ $_.IPv4Enabled -or $_.IPv6Enabled }}).Count -eq 0); \
         $pm = @($all | ForEach-Object {{ Get-NetAdapterPowerManagement -Name $_.Name }} | Where-Object {{ $_.AllowComputerToTurnOffDevice -ne 'Unsupported' }}); \
         'pm=' + ($pm.Count -gt 0 -and @($pm | Where-Object {{ $_.AllowComputerToTurnOffDevice -ne 'Disabled' }}).Count -eq 0); \
         $nag = @($all | ForEach-Object {{ Get-ItemProperty -LiteralPath ('{IFACES}\\' + $_.InterfaceGuid) }}); \
         'nagle=' + ($nag.Count -gt 0 -and @($nag | Where-Object {{ $_.TcpAckFrequency -ne 1 -or $_.TCPNoDelay -ne 1 }}).Count -eq 0); \
         foreach ($a in ($all | Where-Object {{ $_.Status -eq 'Up' }})) {{ \
           'dns=' + ((Get-ItemProperty -LiteralPath ('{IFACES}\\' + $a.InterfaceGuid)).NameServer -replace '\\s+', ',') }}"
    );
    let o = ps::run(&script);
    let mut single: HashMap<&str, String> = HashMap::new();
    let mut dns: Vec<String> = Vec::new();
    for line in o.text.lines() {
        match line.trim().split_once('=') {
            Some(("dns", v)) => dns.push(v.trim().trim_matches(',').to_string()),
            Some((k, v)) => {
                single.insert(
                    match k {
                        "auto" => "auto",
                        "cc" => "cc",
                        "rsc" => "rsc",
                        "lso" => "lso",
                        "pm" => "pm",
                        "nagle" => "nagle",
                        _ => continue,
                    },
                    v.trim().to_string(),
                );
            }
            None => {}
        }
    }
    let is = |k: &str, v: &str| single.get(k).is_some_and(|x| x.eq_ignore_ascii_case(v));
    let mut states = vec![
        ("DisableNagle", is("nagle", "True")),
        ("DisableRsc", is("rsc", "Disabled")),
        ("DisableLso", is("lso", "True")),
        ("DisableAdapterPowerSaving", is("pm", "True")),
        ("AutoTuningNormal", is("auto", "Normal")),
        ("AutoTuningRestricted", is("auto", "Restricted")),
        ("AutoTuningDisabled", is("auto", "Disabled")),
        ("CongestionCubic", is("cc", "CUBIC")),
        ("CongestionCtcp", is("cc", "CTCP")),
        (
            "DnsAutomatic",
            !dns.is_empty() && dns.iter().all(String::is_empty),
        ),
    ];
    for (id, servers) in DNS {
        let want = servers.join(",");
        states.push((id, !dns.is_empty() && dns.iter().all(|d| *d == want)));
    }
    states
}

/// One-shot repair actions offered as buttons on the Network page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    FlushDns,
    RenewIp,
    ResetWinsock,
    ResetTcpIp,
}

impl Tool {
    pub const ALL: [Tool; 4] = [
        Tool::FlushDns,
        Tool::RenewIp,
        Tool::ResetWinsock,
        Tool::ResetTcpIp,
    ];

    /// Resets rewrite network stacks: they need a confirmation and a restart.
    pub fn needs_restart(self) -> bool {
        matches!(self, Tool::ResetWinsock | Tool::ResetTcpIp)
    }

    pub fn run(self) -> Result<(), String> {
        let commands: &[(&str, &[&str])] = match self {
            Tool::FlushDns => &[("ipconfig.exe", &["/flushdns"])],
            Tool::RenewIp => &[
                ("ipconfig.exe", &["/release"]),
                ("ipconfig.exe", &["/renew"]),
            ],
            Tool::ResetWinsock => &[("netsh.exe", &["winsock", "reset"])],
            Tool::ResetTcpIp => &[
                ("netsh.exe", &["int", "ip", "reset"]),
                ("netsh.exe", &["int", "ipv6", "reset"]),
            ],
        };
        for (program, args) in commands {
            let o = ps::run_program(program, args);
            if !o.ok {
                return Err(o.text);
            }
        }
        Ok(())
    }
}
