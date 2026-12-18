use super::ps;
use crate::i18n::{t, tf};
use serde_json::Value;
use sysinfo::{Disks, System};

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Default)]
pub struct Section {
    /// Stable id (`system`, `processor`, ...) the UI maps to an icon and accent.
    pub kind: &'static str,
    pub title: &'static str,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub headline: String,
    pub sections: Vec<Section>,
}

fn row(label: &str, value: impl Into<String>) -> Row {
    Row {
        label: label.into(),
        value: value.into(),
    }
}

fn gib(bytes: u64) -> String {
    tf(
        "fmt.gb",
        &[("v", &format!("{:.1}", bytes as f64 / 1_073_741_824.0))],
    )
}

fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Null => vec![],
        other => vec![other],
    }
}

fn s(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

pub fn collect() -> Snapshot {
    let mut sys = System::new().ok();
    if let Some(sys) = sys.as_mut() {
        sys.refresh_cpu_all();
        sys.refresh_memory();
    }
    let cim = ps::run(
        "[ordered]@{ \
         gpu=@(Get-CimInstance Win32_VideoController | ForEach-Object { @{ name=$_.Name; vram=[string]$_.AdapterRAM; driver=$_.DriverVersion } }); \
         board=(Get-CimInstance Win32_BaseBoard | Select-Object Manufacturer,Product); \
         bios=(Get-CimInstance Win32_BIOS | Select-Object Manufacturer,SMBIOSBIOSVersion); \
         cs=(Get-CimInstance Win32_ComputerSystem | Select-Object Manufacturer,Model); \
         ram=@(Get-CimInstance Win32_PhysicalMemory | ForEach-Object { @{ cap=[string]$_.Capacity; speed=[string]$_.Speed; man=$_.Manufacturer } }) \
         } | ConvertTo-Json -Depth 4 -Compress",
    );
    let j: Value = if cim.ok {
        serde_json::from_str(&cim.text).unwrap_or(Value::Null)
    } else {
        Value::Null
    };

    let os_name = System::long_os_version().unwrap_or_else(|_| "Windows".into());
    let host = System::host_name().unwrap_or_default();
    let cs = &j["cs"];
    let machine = format!("{} {}", s(cs, "Manufacturer"), s(cs, "Model"))
        .trim()
        .to_string();

    let mut system = vec![
        row(
            t("row.device"),
            if machine.is_empty() {
                host.clone()
            } else {
                machine
            },
        ),
        row(t("row.name"), host),
        row(t("row.os"), os_name),
        row(t("row.build"), super::tweaks::windows_build().to_string()),
        row(t("row.arch"), System::cpu_arch()),
    ];
    let up = System::uptime().unwrap_or(0);
    system.push(row(
        t("row.uptime"),
        tf(
            "fmt.uptime",
            &[
                ("d", &(up / 86400).to_string()),
                ("h", &(up % 86400 / 3600).to_string()),
                ("m", &(up % 3600 / 60).to_string()),
            ],
        ),
    ));

    let cpus = sys.as_ref().map_or(&[][..], |s| s.cpus());
    let cpu = cpus.first();
    let processor = vec![
        row(
            t("row.model"),
            cpu.map(|c| c.brand().trim().to_string())
                .unwrap_or_default(),
        ),
        row(
            t("row.cores"),
            System::physical_core_count().map_or("?".into(), |n| n.to_string()),
        ),
        row(t("row.threads"), cpus.len().to_string()),
        row(
            t("row.base_freq"),
            cpu.map_or("?".into(), |c| {
                tf(
                    "fmt.ghz",
                    &[("v", &format!("{:.2}", c.frequency() as f64 / 1000.0))],
                )
            }),
        ),
    ];

    let mut memory = vec![
        row(
            t("row.total"),
            gib(sys.as_ref().map_or(0, |s| s.total_memory())),
        ),
        row(
            t("row.in_use"),
            gib(sys.as_ref().map_or(0, |s| s.used_memory())),
        ),
    ];
    for (i, m) in items(&j["ram"]).iter().enumerate() {
        let cap: u64 = s(m, "cap").parse().unwrap_or(0);
        let speed = s(m, "speed");
        memory.push(row(
            &tf("row.module", &[("n", &(i + 1).to_string())]),
            tf(
                "fmt.module",
                &[
                    ("cap", &gib(cap)),
                    ("speed", &speed),
                    ("maker", &s(m, "man")),
                ],
            ),
        ));
    }

    let graphics: Vec<Row> = items(&j["gpu"])
        .iter()
        .enumerate()
        .flat_map(|(i, g)| {
            let vram: u64 = s(g, "vram").parse().unwrap_or(0);
            let mut v = vec![row(
                &tf("row.gpu", &[("n", &(i + 1).to_string())]),
                s(g, "name"),
            )];
            if vram > 0 {
                v.push(row(t("row.vram"), gib(vram)));
            }
            v.push(row(t("row.driver"), s(g, "driver")));
            v
        })
        .collect();

    let board = &j["board"];
    let bios = &j["bios"];
    let mainboard = vec![
        row(t("row.manufacturer"), s(board, "Manufacturer")),
        row(t("row.model"), s(board, "Product")),
        row(t("row.bios_vendor"), s(bios, "Manufacturer")),
        row(t("row.bios_version"), s(bios, "SMBIOSBIOSVersion")),
    ];

    let storage: Vec<Row> = Disks::new_with_refreshed_list()
        .iter()
        .flat_map(|disks| disks.iter())
        .map(|d| {
            let name = d.mount_point().to_string_lossy().to_string();
            let total = d.total_space();
            let free = d.available_space();
            row(
                &name,
                tf(
                    "fmt.disk_free",
                    &[
                        ("free", &gib(free)),
                        ("total", &gib(total)),
                        ("fs", &d.file_system().to_string_lossy()),
                    ],
                ),
            )
        })
        .collect();

    Snapshot {
        headline: cpu
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default(),
        sections: vec![
            Section {
                kind: "system",
                title: t("sec.system"),
                rows: system,
            },
            Section {
                kind: "processor",
                title: t("sec.processor"),
                rows: processor,
            },
            Section {
                kind: "memory",
                title: t("sec.memory"),
                rows: memory,
            },
            Section {
                kind: "graphics",
                title: t("sec.graphics"),
                rows: graphics,
            },
            Section {
                kind: "mainboard",
                title: t("sec.mainboard"),
                rows: mainboard,
            },
            Section {
                kind: "storage",
                title: t("sec.storage"),
                rows: storage,
            },
        ],
    }
}
