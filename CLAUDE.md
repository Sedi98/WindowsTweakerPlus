# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

WindowsTweakerPlus is a native Windows 11 desktop app (Rust + [gpui-kit](https://crates.io/crates/gpui-kit)) that applies registry tweaks and removes preinstalled apps. It is **Windows-only** (`winreg`, PowerShell, UAC) and needs the **nightly** toolchain, which `rust-toolchain.toml` pins.

## Commands

```powershell
cargo build                      # dev build
cargo test --locked              # all tests (catalog / translation consistency checks)
cargo test <name>                # a single test, e.g. cargo test every_referenced_reg_file_is_embedded
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo run -- --no-elevate --page=tweaks --theme=dark --size=1120x740
```

- CI (`.github/workflows/ci.yml`, `windows-latest`) runs build, test, `fmt --check` and clippy with `-D warnings`; all four must pass. Never run the binary in CI: it asks for UAC.
- `--no-elevate` skips the UAC relaunch for development; tweaks that write `HKLM` then fail, which is expected.
- `assets/` is embedded with `include_dir` at compile time, so **rebuild after editing anything under `assets/`**.
- Be careful when running the app for real: it changes system-wide registry settings and removes app packages. Prefer a VM or restore point.

## Architecture

Strict split: `src/core/` is domain logic with **no UI types**; `src/ui/` holds gpui pages and calls into `core`.

### Data-driven catalog
Tweaks and apps are data, not code. `core/catalog.rs` loads `assets/data/tweaks.json` and `apps.json` (English source text) and the `.reg` files in `assets/reg/` (apply) and `assets/reg/undo/` (revert). A `Tweak` points at its files via `reg` / `undo_reg`. `Catalog.tweaks` holds plain toggles, `groups` holds mutually exclusive choices (each option references a tweak id), and `all_tweaks` is the union used for lookups by id. Adding a normal tweak is JSON + `.reg` files + translations, with no Rust change. The test suite checks that every referenced `.reg` is embedded and that translated ids match real ids.

### Applying a tweak (`core/tweaks.rs`)
`apply` / `undo` do two things: import the tweak's `.reg` text through `regfile::import`, then run `special(id, apply, target)`, a `match` on tweak id for work the registry cannot express (scheduled tasks, Appx/winget removal, optional Windows features, Store search ACLs). Tweak ids that appear in `special` are therefore coupled to the Rust code. State shown in the UI comes from `detect` / `detect_all`, which compare live registry values with the `.reg` entries.

### Registry layer (`core/regfile.rs`)
A small `.reg` v5 parser plus detector; `import` shells out to `reg import` (UTF-16LE + BOM, as regedit expects). `redirect_hkcu` rewrites `HKEY_CURRENT_USER` headers to `HKEY_USERS\<mount>` so the same file can target another profile.

### Targets (`core/target.rs`)
`Target` is the current user, another local profile, or the Default profile (Sysprep / future users). For non-current targets, `with_hkcu` loads the profile's offline hive for the duration of a closure and unloads it afterwards; tweaks touching only `HKLM` skip this.

### PowerShell and apps
`core/ps.rs` runs scripts through stdin (no quoting issues; use `ps::quote` for embedded values), plus elevation helpers. `core/apps.rs` handles Appx/winget removal with an `AppScope` (all users / current user / one profile) and a forced Edge removal path.

### UI (`src/ui/`)
`shell.rs` is the window root (icon rail + active page). Pages: `system`, `tweaks`, `debloat`, `settings`. `apply_dialog.rs` is the review-then-run dialog: it lists every `Op::Apply` / `Op::Undo` step, then shows progress and per-step results. Restore point creation and Explorer restart are in `core/tweaks.rs`.

### Localization (`src/i18n.rs`)
English is the default and fallback. UI strings live in `assets/lang/<code>/ui.json`; translated tweak/app/category/group text lives in `assets/lang/<code>/data.json`, keyed by the ids from `assets/data/*.json` (there is no `data.json` for en-US). Languages: en-US, az-AZ, ru-RU, tr-TR. User preferences (language, theme) persist in `%APPDATA%\WindowsTweakerPlus\settings.json` (`src/settings.rs`).

## Conventions

- Commit messages follow Conventional Commits (`feat:`, `fix:`, `docs:`, `ci:`, `style:`, `refactor:`, ...; `!` for breaking). The release workflow builds release notes from them, grouped by type, so the format matters.
- Releases: bump `version` in `Cargo.toml`, then push a `vX.Y.Z` tag. `.github/workflows/release.yml` fails if the tag and `Cargo.toml` differ; only tags with a suffix (`v1.2.0-rc.1`) are published as pre-releases, plain `0.x` versions are normal releases.
- `.reg` files are stored with CRLF endings (`.gitattributes`); keep them ASCII and give each key group a comment.
- `CONTRIBUTING.md` has the full checklists for adding a tweak or a removable app (including the `rec` safe/optional/unsafe rating).
- `/tasks/` is gitignored and used for local planning notes (`tasks/todo.md`, `tasks/lessons.md`).
