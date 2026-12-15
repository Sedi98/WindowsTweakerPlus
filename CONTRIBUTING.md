# Contributing to WindowsTweakerPlus

Thanks for wanting to help. Bug reports, new tweaks, translations and code are all welcome. By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## Ways to contribute

- **Report a bug** or **suggest a tweak** by opening an [issue](../../issues/new/choose).
- **Add or fix a tweak or removable app.** This is mostly editing JSON and `.reg` files, so you do not need to know Rust.
- **Improve a translation** (`az-AZ`, `ru-RU`, `tr-TR`) or add a new language.
- **Fix code.** Look for issues labelled `good first issue` or `help wanted`.

For anything larger than a small fix, open an issue first so we can agree on the approach before you spend time on it.

## Development setup

- Windows 11. The app uses `winreg` and `gpui`, so it only builds and runs on Windows.
- [Rust](https://rustup.rs/). `rust-toolchain.toml` pins the **nightly** channel, so `rustup` installs it on the first build.

```powershell
cargo build
cargo test
cargo run -- --no-elevate --page=tweaks
```

`--no-elevate` skips the UAC prompt, which is handy while developing. Tweaks that write to `HKLM` will then fail, which is expected. See the README for the other flags.

> **Test in a virtual machine or on a machine you can restore.** The app changes system-wide registry settings and removes app packages. Take a snapshot or restore point before trying your changes for real.

Catalogs and translations are embedded into the binary at compile time (`include_dir`), so **rebuild after changing anything under `assets/`**.

### Code style

```powershell
cargo fmt
cargo clippy --all-targets -- -D warnings
```

CI runs `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`, and a pull request cannot be merged while either fails.

## Adding a tweak

A tweak is a `.reg` file plus catalog entries. All of these are needed:

1. **Apply file:** `assets/reg/<Name>.reg`. Add a comment above each key explaining what it does, as the existing files do.
2. **Undo file:** `assets/reg/undo/<OtherName>.reg`, which restores the Windows default. If a tweak truly cannot be undone, say so in the PR.
3. **Catalog entry** in `assets/data/tweaks.json`, in the `tweaks` array:

   ```json
   {
     "id": "DisableTelemetry",
     "label": "Disable telemetry, tracking & targeted ads",
     "undo_label": "Enable telemetry, tracking & targeted ads",
     "tooltip": "What it does, and what you lose by turning it on.",
     "category": "PrivacySuggestedContent",
     "reg": "Disable_Telemetry.reg",
     "undo_reg": "Enable_Telemetry.reg",
     "min_build": null,
     "reboot": false,
     "recommended": true
   }
   ```

   - `id` must be unique. `category` must match an id in `categories`.
   - `min_build` is the lowest Windows build that supports the tweak (`null` for all). Tweaks on newer builds than the user's are hidden.
   - `reboot` is `true` if a restart is needed. Set `recommended` to `true` only for tweaks that are safe and useful for most people.
   - Several mutually exclusive choices (for example taskbar combine modes) are listed as `options` of a `groups` entry instead of as separate switches.
4. **Translations:** add the same `id` under `tweaks` in `assets/lang/az-AZ/data.json`, `ru-RU/data.json` and `tr-TR/data.json` (`label`, `undo_label`, `tooltip`). English comes from `tweaks.json` itself. If you do not speak a language, say so in the PR and a maintainer or another contributor will help; do not use machine translation without saying it.
5. **Test it** on a real Windows build and note the build number in the PR. Apply it, check the effect, then undo it and check that the setting is back.

`cargo test` checks that every referenced `.reg` file is embedded and that translated ids match real ids, so run it before you push.

Keep tweaks honest: the tooltip must say what changes and any downside, and a tweak must not disable security protections silently.

## Adding a removable app

Add an entry to `assets/data/apps.json`:

```json
{
  "ids": ["Clipchamp.Clipchamp"],
  "name": "Microsoft Clipchamp",
  "desc": "Create and edit videos with trimming, captions, and audio",
  "rec": "safe",
  "default": true,
  "method": "Appx"
}
```

- `ids`: the package name(s) (Appx) or winget id(s).
- `method`: `Appx` or `WinGet`.
- `rec`: **`safe`** (nothing depends on it), **`optional`** (a feature most people may still want), or **`unsafe`** (removing it can break Windows features). When unsure, pick the more cautious rating.
- `default`: whether it is preselected.
- Add the `name` and `desc` translations under `apps` in each `assets/lang/*/data.json`, keyed by the first id.

## Pull request flow

1. Fork the repository and create a branch from `main`: `git checkout -b add-disable-foo-tweak`.
2. Make your change, keeping it focused. One tweak or one fix per PR is easiest to review.
3. Run `cargo build`, `cargo test` and `cargo fmt`.
4. Push and open a pull request. Fill in the template checklist.
5. A maintainer reviews it. Please respond to comments by pushing more commits to the same branch.

Write commit messages in the imperative mood ("Add tweak to disable Foo"). By contributing you agree that your work is released under the project's [MIT license](LICENSE).

## Releasing (maintainers)

1. Set the new `version` in `Cargo.toml`, commit and merge it to `main`.
2. Tag and push:

   ```powershell
   git tag v0.2.0
   git push origin v0.2.0
   ```

3. The **Release** workflow builds the binary, attaches the `.exe` directly (no zip) with a SHA-256 checksum and publishes a GitHub release. The release notes are built from the commit messages since the previous tag, grouped by type, so write them as [Conventional Commits](https://www.conventionalcommits.org): `feat:`, `fix:`, `perf:`, `refactor:`, `docs:`, `ci:`, `chore:`; add `!` (for example `feat!:`) for a breaking change. It fails if the tag and the `Cargo.toml` version differ. Only tags with a suffix such as `v1.2.0-rc.1` are marked as pre-releases; plain versions (including `0.x`) are published as normal releases.

The binary is not code-signed, so Windows SmartScreen may warn about it.

## Security

Do not report vulnerabilities in public issues. See [SECURITY.md](SECURITY.md).
