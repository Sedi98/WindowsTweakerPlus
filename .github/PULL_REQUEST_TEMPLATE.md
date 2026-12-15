## What does this change?

<!-- A short description, and the issue it closes (for example "Closes #12"). -->

## Type

- [ ] Bug fix
- [ ] New or changed tweak
- [ ] New or changed removable app
- [ ] Translation
- [ ] Code / refactor
- [ ] Documentation

## Checklist

- [ ] `cargo build` and `cargo test` pass
- [ ] `cargo fmt` and `cargo clippy` show no new warnings in the files I touched

**For a new or changed tweak:**
- [ ] Entry added to `assets/data/tweaks.json`
- [ ] `.reg` file in `assets/reg/` **and** an undo file in `assets/reg/undo/` (or I explain below why it cannot be undone)
- [ ] Translations added in all of `assets/lang/{az-AZ,ru-RU,tr-TR}/data.json`
- [ ] Tested on Windows build: <!-- e.g. 11 24H2 (26100) -->
- [ ] I took a restore point first and checked that the undo works

**For a new or changed app:**
- [ ] Entry added to `assets/data/apps.json` with a fair `rec` rating (`safe` / `optional` / `unsafe`)
- [ ] Translations added in the `data.json` files

## Notes for the reviewer

<!-- Risks, things you could not test, screenshots. -->
