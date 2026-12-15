use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Output {
    pub ok: bool,
    pub text: String,
}

fn hidden(program: &str) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Runs a PowerShell script (fed through stdin, so no quoting issues) and returns combined output.
pub fn run(script: &str) -> Output {
    let spawned = hidden("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            return Output {
                ok: false,
                text: format!("cannot start powershell: {e}"),
            }
        }
    };
    let prelude = "$ProgressPreference='SilentlyContinue';[Console]::OutputEncoding=[Text.Encoding]::UTF8;$ErrorActionPreference='Stop';\n";
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prelude.as_bytes());
        let _ = stdin.write_all(script.as_bytes());
    }
    match child.wait_with_output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            if !err.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            Output {
                ok: o.status.success(),
                text,
            }
        }
        Err(e) => Output {
            ok: false,
            text: e.to_string(),
        },
    }
}

pub fn run_program(program: &str, args: &[&str]) -> Output {
    match hidden(program).args(args).output() {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            if !err.is_empty() {
                text.push('\n');
                text.push_str(&err);
            }
            Output {
                ok: o.status.success(),
                text,
            }
        }
        Err(e) => Output {
            ok: false,
            text: format!("{program}: {e}"),
        },
    }
}

/// Single-quote a value for embedding into a PowerShell script.
pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// True when the process runs with a high-integrity (elevated) token.
pub fn is_elevated() -> bool {
    run_program("whoami.exe", &["/groups"])
        .text
        .contains("S-1-16-12288")
}

/// Relaunches the current executable through UAC. Returns true when the elevated copy started.
pub fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let args: Vec<String> = std::env::args().skip(1).map(|a| quote(&a)).collect();
    let list = if args.is_empty() {
        String::new()
    } else {
        format!(" -ArgumentList {}", args.join(","))
    };
    run(&format!(
        "Start-Process -FilePath {} -Verb RunAs{list}",
        quote(&exe.to_string_lossy())
    ))
    .ok
}
