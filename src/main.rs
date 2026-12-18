#![cfg_attr(not(test), windows_subsystem = "windows")]

mod core;
mod i18n;
mod settings;
mod ui;

use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::*;

/// Default window size; `--size=WxH` overrides it (handy for checking the minimum size).
fn window_size() -> Size<Pixels> {
    std::env::args()
        .find_map(|a| {
            let (w, h) = a.strip_prefix("--size=")?.split_once('x')?;
            Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))
        })
        .unwrap_or(size(px(1120.), px(740.)))
}

fn main() {
    // Tweaks write to HKLM and remove packages for all users, so the app needs administrator rights.
    let skip = std::env::args().any(|a| a == "--no-elevate");
    if !skip && !core::ps::is_elevated() && core::ps::relaunch_elevated() {
        return;
    }
    i18n::init();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            // Follow the system appearance; `--theme=dark|light` overrides it.
            let forced = std::env::args()
                .find_map(|a| match a.as_str() {
                    "--theme=dark" => Some(ThemeMode::Dark),
                    "--theme=light" => Some(ThemeMode::Light),
                    // Otherwise the saved choice, then the system appearance.
                    _ => None,
                })
                .or_else(|| match settings::get("theme").as_deref() {
                    Some("dark") => Some(ThemeMode::Dark),
                    Some("light") => Some(ThemeMode::Light),
                    _ => None,
                });
            match forced {
                Some(mode) => Theme::change(mode, None, cx),
                None => Theme::sync_system_appearance(None, cx),
            }
            let mut options = TitleBar::window_options();
            options.window_bounds = Some(WindowBounds::centered(None, window_size(), cx));
            options.window_min_size = Some(size(px(920.), px(600.)));
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| ui::Shell::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
