# WindowsTweakerPlus

A native Windows desktop app for tweaking privacy, appearance and behaviour settings and for removing preinstalled apps ("debloating"), written in Rust with [gpui-kit](https://crates.io/crates/gpui-kit).

> **Warning:** this app changes system-wide registry settings (including `HKLM`) and removes app packages for all users. Create a restore point first and use it at your own risk. See [Safety](#safety).

## Features

### System
- Hardware overview: OS, CPU, RAM, GPU, motherboard, BIOS and disks.
- Live CPU load, CPU clock, CPU power and GPU readings, sampled once a second. Values your hardware does not expose are left empty.

### Tweaks
- 120+ tweaks in 12 categories: Privacy & Suggested Content, System, Start Menu & Search, AI, Windows Update, Taskbar, Appearance, File Explorer, Gaming, Multi-tasking, Optional Windows Features and Other.
- Search, and a one-click **Select recommended** button.
- Tweaks that need a newer Windows build than yours are hidden.
- Most tweaks can be reverted from the app.
- **Target picker:** apply tweaks to the current user, to another local user profile, or to the Default profile, so that accounts created later inherit them (Sysprep scenario).
- Optional **restore point** before applying, and optional **Explorer restart** afterwards.
- **Review dialog:** lists every step before anything runs. After you confirm, it shows a progress bar and the state of each step (done, failed with the error, or skipped).

### Debloat
- 162 removable apps, each rated **safe**, **optional** or **unsafe**.
- Detects which apps are installed on this machine.
- Removes apps through Appx, or through winget for the few apps that need it. If winget cannot remove Edge, the app falls back to a forced removal; the confirmation text warns you about this.
- Scope picker: all users, the current user, or one profile.
- Search and filtering, with a confirmation dialog before anything is removed.

### Settings
- Display language, which applies immediately and is remembered.
- Light or dark theme. The default follows the system appearance.

### Languages
English (en-US), Azerbaijani (az-AZ), Russian (ru-RU) and Turkish (tr-TR).

## Getting started

### Requirements
- Windows 11 (some tweaks are hidden on older builds).
- [Rust](https://rustup.rs/) with the **nightly** toolchain. `rust-toolchain.toml` pins it, so `rustup` installs it on the first build. Nightly is needed because `gpui-macros` 0.3 uses `str::trim_prefix`, which is not yet stable.

### Build and run

```powershell
cargo build --release
```

This produces `target/release/windows-tweaker-plus.exe`. Run it, or use `cargo run --release`.

The app asks for administrator rights through UAC when it starts, because tweaks write to `HKLM` and app removal affects all users.

### Command-line flags

These flags are mainly for development:

| Flag | Effect |
| --- | --- |
| `--no-elevate` | Skip the UAC prompt. Tweaks that need administrator rights will fail. |
| `--page=system\|tweaks\|debloat` | Open on a specific page. |
| `--theme=dark\|light` | Override the theme. |
| `--size=WxH` | Set the initial window size, for example `--size=1120x740`. |

## Usage

1. Open **Tweaks**, pick the tweaks you want, or press **Select recommended**.
2. Choose who the tweaks apply to, and turn the restore point and Explorer restart on or off.
3. Press **Apply**, review the list of steps, and confirm.
4. To remove apps, open **Debloat**, select them, choose the scope and confirm.

To revert a tweak, select its undo action and apply it the same way.

## Safety

- **Create a restore point.** The restore point switch on the Tweaks page does this for you before applying.
- Review the tooltips. Some tweaks disable features you may rely on, and a few can block Windows Insider updates.
- Apps rated **unsafe** can break Windows features. Do not remove them unless you know what they do.
- Some operations have not been tested in an elevated session yet: loading another profile's registry hive, the Store search ACL edit and the forced Edge removal. Be careful with these.

The software is provided as is, without warranty (see [LICENSE](LICENSE)).

## Project layout

```
src/core/    registry, PowerShell, app removal, hardware info, tweak logic
src/ui/      pages (system, tweaks, debloat, settings) and the apply dialog
src/i18n.rs  localization
assets/data/ tweak and app catalogs (JSON)
assets/reg/  .reg files for each tweak and its undo
assets/lang/ translations
```

## Contributing

Contributions are welcome, from bug reports and translations to new tweaks. Read [CONTRIBUTING.md](CONTRIBUTING.md) to get started, and please follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## Support

If the app is useful to you, you can support its development with a [donation](https://cayvoy.com/donate/sadi5309).

## License

[MIT](LICENSE) © 2026 Sadi Mammadov
