//! Minimal `.reg` (v5) parser, applier and state detector.
use super::ps;
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Dword(u32),
    Str(String),
    Delete,
    /// Binary / expand / multi values: applied, but not compared.
    Opaque,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Set {
        name: String,
        value: Value,
    },
    DeleteKey,
    /// A header without values: the key itself is created.
    CreateKey,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub hive: String,
    pub path: String,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Applied,
    NotApplied,
    Unknown,
}

fn unquote(s: &str) -> Option<String> {
    let s = s.trim();
    let inner = s.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(n);
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

/// Splits `"name"=value` / `@=value` into (name, raw value).
fn split_assignment(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix('@') {
        return Some((String::new(), rest.trim_start().strip_prefix('=')?.trim()));
    }
    if !line.starts_with('"') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut i = 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => break,
            _ => i += 1,
        }
    }
    let name = unquote(line.get(..=i)?)?;
    let rest = line.get(i + 1..)?.trim_start().strip_prefix('=')?;
    Some((name, rest.trim()))
}

fn parse_value(raw: &str) -> Value {
    if raw == "-" {
        Value::Delete
    } else if let Some(hex) = raw.strip_prefix("dword:") {
        u32::from_str_radix(hex.trim(), 16)
            .map(Value::Dword)
            .unwrap_or(Value::Opaque)
    } else if let Some(s) = unquote(raw) {
        Value::Str(s)
    } else {
        Value::Opaque
    }
}

pub fn parse(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut current: Option<(String, String)> = None;
    let mut has_values = false;
    // Join `\` line continuations (used by hex values).
    let mut lines: Vec<String> = Vec::new();
    let mut carry = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if !carry.is_empty() || line.ends_with('\\') && line.contains("hex") {
            carry.push_str(line.trim_end_matches('\\').trim());
            if !line.ends_with('\\') {
                lines.push(std::mem::take(&mut carry));
            }
        } else {
            lines.push(line.to_string());
        }
    }
    for line in lines.iter().map(String::as_str) {
        if line.is_empty() || line.starts_with(';') || line.starts_with("Windows Registry Editor") {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let (delete, header) = match header.strip_prefix('-') {
                Some(h) => (true, h),
                None => (false, header),
            };
            let (hive, path) = header.split_once('\\').unwrap_or((header, ""));
            if let (Some((h, p)), false) = (&current, has_values) {
                out.push(Entry {
                    hive: h.clone(),
                    path: p.clone(),
                    action: Action::CreateKey,
                });
            }
            has_values = false;
            current = Some((hive.to_string(), path.to_string()));
            if delete {
                out.push(Entry {
                    hive: hive.into(),
                    path: path.into(),
                    action: Action::DeleteKey,
                });
                current = None;
            }
        } else if let (Some((hive, path)), Some((name, raw))) = (&current, split_assignment(line)) {
            has_values = true;
            out.push(Entry {
                hive: hive.clone(),
                path: path.clone(),
                action: Action::Set {
                    name,
                    value: parse_value(raw),
                },
            });
        }
    }
    if let (Some((h, p)), false) = (&current, has_values) {
        out.push(Entry {
            hive: h.clone(),
            path: p.clone(),
            action: Action::CreateKey,
        });
    }
    out
}

/// Redirects `HKEY_CURRENT_USER` headers to `HKEY_USERS\\<mount>` so a document can target another hive.
pub fn redirect_hkcu(text: &str, mount: &str) -> String {
    const NAME: &str = "HKEY_CURRENT_USER";
    text.lines()
        .map(|line| {
            let t = line.trim_start();
            let (open, rest) = match t.strip_prefix("[-") {
                Some(r) => ("[-", r),
                None => match t.strip_prefix('[') {
                    Some(r) => ("[", r),
                    None => return line.to_string(),
                },
            };
            if rest.len() >= NAME.len() && rest[..NAME.len()].eq_ignore_ascii_case(NAME) {
                format!("{open}HKEY_USERS\\{mount}{}", &rest[NAME.len()..])
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn predef(hive: &str) -> Option<RegKey> {
    let h = match hive {
        "HKEY_CURRENT_USER" | "HKCU" => HKEY_CURRENT_USER,
        "HKEY_LOCAL_MACHINE" | "HKLM" => HKEY_LOCAL_MACHINE,
        "HKEY_CLASSES_ROOT" | "HKCR" => HKEY_CLASSES_ROOT,
        "HKEY_USERS" | "HKU" => HKEY_USERS,
        _ => return None,
    };
    Some(RegKey::predef(h))
}

/// `Applied` only when every comparable entry matches the live registry.
#[cfg(test)]
pub fn detect(entries: &[Entry]) -> State {
    detect_in(entries, None)
}

/// Like [`detect`], reading `HKEY_CURRENT_USER` entries from `HKEY_USERS\\<hkcu_mount>` when given.
pub fn detect_in(entries: &[Entry], hkcu_mount: Option<&str>) -> State {
    let mut compared = 0;
    for e in entries {
        let redirected = hkcu_mount.filter(|_| e.hive.eq_ignore_ascii_case("HKEY_CURRENT_USER"));
        let (root, path) = match redirected {
            Some(mount) => (RegKey::predef(HKEY_USERS), format!("{mount}\\{}", e.path)),
            None => match predef(&e.hive) {
                Some(root) => (root, e.path.clone()),
                None => continue,
            },
        };
        let key = root.open_subkey(&path).ok();
        let matches = match &e.action {
            Action::DeleteKey => key.is_none(),
            Action::CreateKey => key.is_some(),
            Action::Set {
                value: Value::Opaque,
                ..
            } => continue,
            Action::Set {
                name,
                value: Value::Delete,
            } => key.is_none_or(|k| k.get_raw_value(name).is_err()),
            Action::Set {
                name,
                value: Value::Dword(want),
            } => key.and_then(|k| k.get_value::<u32, _>(name).ok()) == Some(*want),
            Action::Set {
                name,
                value: Value::Str(want),
            } => key
                .and_then(|k| k.get_value::<String, _>(name).ok())
                .is_some_and(|got| got.eq_ignore_ascii_case(want)),
        };
        compared += 1;
        if !matches {
            return State::NotApplied;
        }
    }
    if compared == 0 {
        State::Unknown
    } else {
        State::Applied
    }
}

/// Imports a `.reg` document with `reg import` (UTF-16LE + BOM, as regedit expects).
pub fn import(text: &str) -> Result<(), String> {
    let path = std::env::temp_dir().join(format!("wtp_{}.reg", std::process::id()));
    let mut bytes = vec![0xFF, 0xFE];
    for unit in text
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
    {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    let result = ps::run_program("reg.exe", &["import", &path.to_string_lossy()]);
    let _ = std::fs::remove_file(&path);
    if result.ok {
        Ok(())
    } else {
        Err(result.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "Windows Registry Editor Version 5.00\n\n; c\n[HKEY_CURRENT_USER\\Software\\A]\n\"One\"=dword:00000001\n\"Two\"=\"x\\\\y\"\n\"Gone\"=-\n@=\"def\"\n\"Bin\"=hex:01,02,\\\n  03\n\n[-HKEY_CURRENT_USER\\Software\\B]\n";

    #[test]
    fn parses_all_forms() {
        let e = parse(SAMPLE);
        assert_eq!(e.len(), 6);
        assert_eq!(
            e[0].action,
            Action::Set {
                name: "One".into(),
                value: Value::Dword(1)
            }
        );
        assert_eq!(
            e[1].action,
            Action::Set {
                name: "Two".into(),
                value: Value::Str("x\\y".into())
            }
        );
        assert_eq!(
            e[2].action,
            Action::Set {
                name: "Gone".into(),
                value: Value::Delete
            }
        );
        assert_eq!(
            e[3].action,
            Action::Set {
                name: String::new(),
                value: Value::Str("def".into())
            }
        );
        assert_eq!(
            e[4].action,
            Action::Set {
                name: "Bin".into(),
                value: Value::Opaque
            }
        );
        assert_eq!(e[5].action, Action::DeleteKey);
        assert_eq!(e[5].path, "Software\\B");
    }

    #[test]
    fn redirects_only_hkcu_headers() {
        let out = redirect_hkcu("[hkey_current_user\\A]\n\"k\"=\"HKEY_CURRENT_USER\"\n[-HKEY_CURRENT_USER\\B]\n[HKEY_LOCAL_MACHINE\\C]", "M");
        assert_eq!(out, "[HKEY_USERS\\M\\A]\n\"k\"=\"HKEY_CURRENT_USER\"\n[-HKEY_USERS\\M\\B]\n[HKEY_LOCAL_MACHINE\\C]");
    }

    #[test]
    fn detect_roundtrip_on_missing_key() {
        let e = parse("[HKEY_CURRENT_USER\\Software\\WtpNope]\n\"X\"=dword:00000001\n");
        assert_eq!(detect(&e), State::NotApplied);
        let d = parse("[HKEY_CURRENT_USER\\Software\\WtpNope]\n\"X\"=-\n");
        assert_eq!(detect(&d), State::Applied);
    }

    #[test]
    fn import_roundtrip_in_private_hkcu_key() {
        let on = "Windows Registry Editor Version 5.00\n\n[HKEY_CURRENT_USER\\Software\\WtpTestKey]\n\"A\"=dword:00000001\n\"S\"=\"héllo\"\n";
        let off =
            "Windows Registry Editor Version 5.00\n\n[-HKEY_CURRENT_USER\\Software\\WtpTestKey]\n";
        import(on).expect("import on");
        assert_eq!(detect(&parse(on)), State::Applied);
        assert_eq!(detect(&parse(off)), State::NotApplied);
        import(off).expect("import off");
        assert_eq!(detect(&parse(on)), State::NotApplied);
        assert_eq!(detect(&parse(off)), State::Applied);
    }

    #[test]
    fn all_embedded_reg_files_parse() {
        use crate::core::catalog::{catalog, reg_text};
        let mut entries = 0;
        let mut unknown = Vec::new();
        for t in &catalog().all_tweaks {
            for (file, undo) in [(&t.reg, false), (&t.undo_reg, true)] {
                if let Some(f) = file {
                    let parsed = parse(reg_text(f, undo).unwrap());
                    assert!(!parsed.is_empty(), "{f} parsed empty");
                    entries += parsed.len();
                    if !undo && detect(&parsed) == State::Unknown {
                        unknown.push(t.id.clone());
                    }
                }
            }
        }
        println!("entries={entries} undetectable={unknown:?}");
        assert!(entries > 300);
    }
}
