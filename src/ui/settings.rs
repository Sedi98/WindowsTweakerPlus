use super::prefs::{self, Prefs};
use super::widgets::{card, page_header};
use crate::core::apps::AppScope;
use crate::core::target::Target;
use crate::i18n::{self, t, Lang};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IndexPath, Theme, ThemeMode};
use gpui_kit::*;

/// Emitted when the user picks another interface language.
pub struct LanguageChosen(pub Lang);

type Picker = Entity<SelectState<Vec<SharedString>>>;

pub struct SettingsPage {
    language: Picker,
    target: Picker,
    scope: Picker,
    prefs: Entity<Prefs>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LanguageChosen> for SettingsPage {}

fn current_index() -> IndexPath {
    IndexPath::default().row(
        Lang::ALL
            .iter()
            .position(|l| *l == i18n::lang())
            .unwrap_or(0),
    )
}

impl SettingsPage {
    pub fn new(prefs: Entity<Prefs>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let names: Vec<SharedString> = Lang::ALL
            .iter()
            .map(|l| SharedString::from(l.native_name()))
            .collect();
        let language = cx.new(|cx| SelectState::new(names, Some(current_index()), window, cx));
        let (targets, target, scopes, scope) = {
            let p = prefs.read(cx);
            (
                p.targets.clone(),
                p.target.clone(),
                p.scopes.clone(),
                p.scope.clone(),
            )
        };
        let target_picker = {
            let labels = prefs::labels(&targets, Target::label);
            let start = prefs::index_of(&targets, &target);
            cx.new(|cx| SelectState::new(labels, Some(start), window, cx))
        };
        let scope_picker = {
            let labels = prefs::labels(&scopes, AppScope::label);
            let start = prefs::index_of(&scopes, &scope);
            cx.new(|cx| SelectState::new(labels, Some(start), window, cx))
        };

        let mut subs = Vec::new();
        subs.push(cx.subscribe(
            &language,
            |_, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Some(lang) = Lang::ALL
                    .into_iter()
                    .find(|l| l.native_name() == value.as_ref())
                {
                    if lang != i18n::lang() {
                        cx.emit(LanguageChosen(lang));
                    }
                }
            },
        ));
        subs.push(cx.subscribe(
            &target_picker,
            |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                let found = this
                    .prefs
                    .read(cx)
                    .targets
                    .iter()
                    .find(|t| t.label() == value.as_ref())
                    .cloned();
                if let Some(found) = found {
                    this.prefs.update(cx, |p, cx| {
                        if p.target != found {
                            p.target = found;
                            cx.notify();
                        }
                    });
                }
            },
        ));
        subs.push(cx.subscribe(
            &scope_picker,
            |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                let found = this
                    .prefs
                    .read(cx)
                    .scopes
                    .iter()
                    .find(|s| s.label() == value.as_ref())
                    .cloned();
                if let Some(found) = found {
                    this.prefs.update(cx, |p, cx| {
                        if p.scope != found {
                            p.scope = found;
                            cx.notify();
                        }
                    });
                }
            },
        ));
        // Keep the pickers in step when the footers change the same values.
        subs.push(cx.observe_in(&prefs, window, |this, prefs, window, cx| {
            let (target, scope) = {
                let p = prefs.read(cx);
                (
                    prefs::index_of(&p.targets, &p.target),
                    prefs::index_of(&p.scopes, &p.scope),
                )
            };
            this.target
                .update(cx, |s, cx| s.set_selected_index(Some(target), window, cx));
            this.scope
                .update(cx, |s, cx| s.set_selected_index(Some(scope), window, cx));
            cx.notify();
        }));
        Self {
            language,
            target: target_picker,
            scope: scope_picker,
            prefs,
            _subscriptions: subs,
        }
    }

    /// Puts the language picker back on the active language (used when a change was refused).
    pub fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.language.update(cx, |s, cx| {
            s.set_selected_index(Some(current_index()), window, cx)
        });
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (restart, restore) = {
            let p = self.prefs.read(cx);
            (p.restart_explorer, p.restore_point)
        };
        let field = |label: &'static str, picker: &Picker| {
            v_flex().gap_1().child(div().text_sm().child(label)).child(
                div()
                    .w_full()
                    .child(Select::new(picker).accessibility_label(label)),
            )
        };

        let language = card(t("settings.language"), cx.theme().blue, cx)
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t("settings.language_hint")),
            )
            .child(div().w_full().child(
                Select::new(&self.language).accessibility_label(t("settings.language_label")),
            ));

        let dark = cx.theme().is_dark();
        let appearance = card(t("settings.appearance"), cx.theme().green, cx).child(
            Switch::new("settings-dark-theme")
                .label(t("settings.dark_theme"))
                .checked(dark)
                .on_change(cx.listener(|_, v: &bool, _, cx| {
                    Theme::change(
                        if *v {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        },
                        None,
                        cx,
                    );
                    crate::settings::set("theme", if *v { "dark" } else { "light" });
                    cx.refresh_windows();
                })),
        );

        let tweaks = card(t("nav.tweaks"), cx.theme().magenta, cx)
            .child(field(t("tweaks.target_label"), &self.target))
            .child(
                Switch::new("settings-restart-explorer")
                    .label(t("tweaks.restart_explorer"))
                    .checked(restart)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.prefs.update(cx, |p, cx| {
                            p.restart_explorer = *v;
                            cx.notify();
                        })
                    })),
            )
            .child(
                Switch::new("settings-restore-point")
                    .label(t("tweaks.restore_point"))
                    .checked(restore)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.prefs.update(cx, |p, cx| {
                            p.restore_point = *v;
                            cx.notify();
                        })
                    })),
            );

        let debloat = card(t("nav.debloat"), cx.theme().cyan, cx)
            .child(field(t("debloat.scope_label"), &self.scope));

        // Same masonry layout as the tweaks page: cards fill the shortest column.
        let cards = [
            (2, language.into_any_element()),
            (1, appearance.into_any_element()),
            (3, tweaks.into_any_element()),
            (1, debloat.into_any_element()),
        ];
        let width: f32 = window.viewport_size().width.into();
        let columns = (((width - 48.0 - 48.0) / 360.0).floor() as usize).clamp(1, 3);
        let mut lanes: Vec<(usize, Vec<AnyElement>)> =
            (0..columns).map(|_| (0, Vec::new())).collect();
        for (weight, element) in cards {
            let lane = lanes.iter_mut().min_by_key(|(w, _)| *w).expect("lane");
            lane.0 += weight;
            lane.1.push(element);
        }
        let grid = h_flex().items_start().gap_4().children(
            lanes
                .into_iter()
                .map(|(_, items)| v_flex().flex_1().min_w_0().gap_4().children(items)),
        );

        v_flex()
            .size_full()
            .p_6()
            .gap_5()
            .child(page_header(t("settings.title"), t("settings.subtitle"), cx))
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(grid),
            )
    }
}
