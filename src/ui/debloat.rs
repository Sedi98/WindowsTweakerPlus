use super::prefs::{self, Prefs};
use super::widgets::page_header;
use crate::core::apps::{self, AppScope};
use crate::core::catalog::{self, AppEntry, Recommendation};
use crate::i18n::{self, t, tf, tn};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    WindowExt as _,
};
use std::collections::HashSet;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub struct DebloatPage {
    installed: Option<HashSet<String>>,
    /// Indices into `catalog::apps()`.
    selected: HashSet<usize>,
    /// Indices into `catalog::apps()` ordered by the localized app name.
    order: Vec<usize>,
    only_installed: bool,
    search: Entity<InputState>,
    /// Summary-tile filter: only this group is listed.
    filter: Option<Recommendation>,
    collapsed: HashSet<Recommendation>,
    scope: AppScope,
    prefs: Entity<Prefs>,
    scopes: Vec<AppScope>,
    scope_select: Entity<SelectState<Vec<SharedString>>>,
    loading: bool,
    status: Option<SharedString>,
    removing: bool,
    _subscriptions: Vec<Subscription>,
}

impl DebloatPage {
    pub fn new(prefs: Entity<Prefs>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("debloat.search")));
        let mut subscriptions = vec![cx.observe(&search, |_, _, cx| cx.notify())];
        let (scopes, scope) = {
            let p = prefs.read(cx);
            (p.scopes.clone(), p.scope.clone())
        };
        let labels = prefs::labels(&scopes, AppScope::label);
        let start = prefs::index_of(&scopes, &scope);
        let scope_select = cx.new(|cx| SelectState::new(labels, Some(start), window, cx));
        subscriptions.push(cx.observe_in(&prefs, window, |this, prefs, window, cx| {
            let wanted = prefs.read(cx).scope.clone();
            if wanted != this.scope {
                this.scope = wanted.clone();
                this.selected.clear();
                let index = prefs::index_of(&this.scopes, &wanted);
                this.scope_select
                    .update(cx, |s, cx| s.set_selected_index(Some(index), window, cx));
                this.refresh(cx);
            }
        }));
        subscriptions.push(cx.subscribe(
            &scope_select,
            |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Some(s) = this.scopes.iter().find(|s| s.label() == value.as_ref()) {
                    if *s != this.scope {
                        this.scope = s.clone();
                        let chosen = s.clone();
                        this.prefs.update(cx, |p, cx| {
                            p.scope = chosen;
                            cx.notify();
                        });
                        this.selected.clear();
                        this.refresh(cx);
                    }
                }
            },
        ));
        let mut order: Vec<usize> = (0..catalog::apps().len()).collect();
        order.sort_by_cached_key(|&i| i18n::app_name(&catalog::apps()[i]).to_lowercase());
        let mut page = Self {
            order,
            filter: None,
            // Risky apps start folded away so they are never selected by accident.
            collapsed: HashSet::from([Recommendation::Unsafe]),
            scope,
            prefs,
            scopes,
            scope_select,
            installed: None,
            selected: HashSet::new(),
            only_installed: true,
            search,
            loading: false,
            status: None,
            removing: false,
            _subscriptions: subscriptions,
        };
        page.refresh(cx);
        page
    }

    /// True while apps are being removed.
    pub(super) fn busy(&self) -> bool {
        self.removing
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        cx.notify();
        let scope = self.scope.clone();
        cx.spawn(async move |this, cx| {
            let installed = cx
                .background_spawn(async move { apps::installed_packages(&scope) })
                .await;
            this.update(cx, |page, cx| {
                page.installed = Some(installed);
                page.loading = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn is_installed(&self, app: &AppEntry) -> bool {
        self.installed
            .as_ref()
            .is_none_or(|set| apps::is_installed(app, set))
    }

    fn select_recommended(&mut self, cx: &mut Context<Self>) {
        let picks: Vec<usize> = catalog::apps()
            .iter()
            .enumerate()
            .filter(|(_, a)| a.default && self.is_installed(a))
            .map(|(i, _)| i)
            .collect();
        self.selected.extend(picks);
        cx.notify();
    }

    fn confirm_removal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() || self.removing {
            return;
        }
        let count = self.selected.len();
        let risky = self
            .selected
            .iter()
            .any(|&i| catalog::apps()[i].rec == Recommendation::Unsafe);
        let edge = self
            .selected
            .iter()
            .any(|&i| apps::is_edge(&catalog::apps()[i]));
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let description = if edge {
                t("debloat.confirm_edge")
            } else if risky {
                t("debloat.confirm_risky")
            } else {
                t("debloat.confirm_plain")
            };
            alert
                .title(tn(
                    "debloat.confirm_title",
                    count,
                    &[("count", &count.to_string())],
                ))
                .description(description)
                .confirm()
                .ok_text(t("debloat.confirm_ok"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |page, cx| page.remove_selected(window, cx));
                    true
                })
        });
    }

    fn remove_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut indices: Vec<usize> = self.selected.iter().copied().collect();
        indices.sort_unstable();
        let queue: Vec<&'static AppEntry> =
            indices.into_iter().map(|i| &catalog::apps()[i]).collect();
        let total = queue.len();
        let scope = self.scope.clone();
        self.removing = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut failed: Vec<String> = Vec::new();
            for (n, app) in queue.into_iter().enumerate() {
                this.update(cx, |p, cx| {
                    let args = [
                        ("name", i18n::app_name(app)),
                        ("n", &(n + 1).to_string()),
                        ("total", &total.to_string()),
                    ];
                    p.status = Some(tf("debloat.removing", &args).into());
                    cx.notify();
                })
                .ok();
                let scope = scope.clone();
                if let Err(e) = cx
                    .background_spawn(async move { apps::remove(app, &scope) })
                    .await
                {
                    failed.push(format!(
                        "{}: {}",
                        i18n::app_name(app),
                        e.lines().next().unwrap_or(t("common.failed"))
                    ));
                }
            }
            this.update_in(cx, |page, window, cx| {
                page.removing = false;
                page.status = None;
                page.selected.clear();
                let message = if failed.is_empty() {
                    tn("debloat.removed", total, &[("total", &total.to_string())])
                } else {
                    let args = [
                        ("ok", (total - failed.len()).to_string()),
                        ("total", total.to_string()),
                        ("failed", failed.join("; ")),
                    ];
                    tf(
                        "debloat.partial",
                        &args.each_ref().map(|(k, v)| (*k, v.as_str())),
                    )
                };
                window.push_notification(message, cx);
                page.refresh(cx);
            })
            .ok();
        })
        .detach();
    }
}

const GROUPS: [Recommendation; 3] = [
    Recommendation::Safe,
    Recommendation::Optional,
    Recommendation::Unsafe,
];

fn group_title(rec: Recommendation) -> &'static str {
    match rec {
        Recommendation::Safe => t("debloat.group.safe"),
        Recommendation::Optional => t("debloat.group.optional"),
        Recommendation::Unsafe => t("debloat.group.unsafe"),
    }
}

/// Language-independent element id of a group.
fn group_id(rec: Recommendation) -> &'static str {
    match rec {
        Recommendation::Safe => "safe",
        Recommendation::Optional => "optional",
        Recommendation::Unsafe => "unsafe",
    }
}

fn group_color(rec: Recommendation, cx: &App) -> Hsla {
    match rec {
        Recommendation::Safe => cx.theme().green,
        Recommendation::Optional => cx.theme().blue,
        Recommendation::Unsafe => cx.theme().danger,
    }
}

impl Render for DebloatPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.search.read(cx).value().trim().to_lowercase();
        let busy = self.removing;
        let all = catalog::apps();

        // Per-group totals for the summary tiles and the action bar.
        let installed_in = |rec| {
            all.iter()
                .filter(|a| a.rec == rec && self.is_installed(a))
                .count()
        };
        let selected_in = |rec| self.selected.iter().filter(|&&i| all[i].rec == rec).count();

        let tiles = GROUPS.map(|rec| {
            let color = group_color(rec, cx);
            let active = self.filter == Some(rec);
            v_flex()
                .id(group_id(rec))
                .w(px(236.))
                .gap_0p5()
                .px_4()
                .py_3()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(if active { color } else { color.opacity(0.28) })
                .bg(theme
                    .background
                    .blend(color.opacity(if active { 0.12 } else { 0.07 })))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.filter = if this.filter == Some(rec) {
                        None
                    } else {
                        Some(rec)
                    };
                    cx.notify();
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().size_2().rounded_full().bg(color))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(group_title(rec)),
                        ),
                )
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(installed_in(rec).to_string()),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(tf(
                    "debloat.tile_stats",
                    &[("selected", &selected_in(rec).to_string())],
                )))
        });

        let toolbar = h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("recommended")
                    .icon(IconName::Star)
                    .label(t("debloat.select_recommended"))
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.select_recommended(cx))),
            )
            .child(
                Button::new("clear")
                    .icon(IconName::Close)
                    .label(t("debloat.clear"))
                    .disabled(busy || self.selected.is_empty())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.selected.clear();
                        cx.notify();
                    })),
            )
            .child(
                Switch::new("only-installed")
                    .label(t("debloat.only_installed"))
                    .checked(self.only_installed)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.only_installed = *v;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                div().w(px(240.)).child(
                    Input::new(&self.search)
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).small()),
                ),
            );

        // Visible apps per group, honouring the filters.
        let visible = |rec: Recommendation| -> Vec<usize> {
            self.order
                .iter()
                .copied()
                .filter(|&i| {
                    let a = &all[i];
                    a.rec == rec
                        && (!self.only_installed || self.is_installed(a))
                        && (query.is_empty()
                            || i18n::app_name(a).to_lowercase().contains(&query)
                            || i18n::app_desc(a).to_lowercase().contains(&query)
                            || a.ids.iter().any(|id| id.to_lowercase().contains(&query)))
                })
                .collect()
        };

        let mut sections: Vec<AnyElement> = Vec::new();
        for rec in GROUPS
            .into_iter()
            .filter(|r| self.filter.is_none_or(|f| f == *r))
        {
            let rows = visible(rec);
            if rows.is_empty() {
                continue;
            }
            let color = group_color(rec, cx);
            let open = self.filter.is_some() || !self.collapsed.contains(&rec);
            let selectable: Vec<usize> = rows
                .iter()
                .copied()
                .filter(|&i| self.is_installed(&all[i]))
                .collect();
            let all_selected =
                !selectable.is_empty() && selectable.iter().all(|i| self.selected.contains(i));

            let header = h_flex()
                .id(SharedString::from(format!("group-{}", group_id(rec))))
                .px_4()
                .py_2()
                .gap_2()
                .items_center()
                .bg(theme.background.blend(color.opacity(0.06)))
                .border_b_1()
                .border_color(theme.border)
                .child(
                    Button::new(SharedString::from(format!("fold-{}", group_id(rec))))
                        .ghost()
                        .xsmall()
                        .icon(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.collapsed.remove(&rec) {
                                this.collapsed.insert(rec);
                            }
                            cx.notify();
                        })),
                )
                .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(color))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(group_title(rec)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{}", rows.len())),
                )
                .when(rec == Recommendation::Unsafe, |h| {
                    h.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t("debloat.unsafe_hint")),
                    )
                })
                .child(div().flex_1())
                .child(
                    Checkbox::new(SharedString::from(format!("all-{}", group_id(rec))))
                        .label(t("debloat.select_all"))
                        .checked(all_selected)
                        .disabled(busy || selectable.is_empty())
                        .on_change(cx.listener(move |this, v: &bool, _, cx| {
                            for &i in &selectable {
                                if *v {
                                    this.selected.insert(i);
                                } else {
                                    this.selected.remove(&i);
                                }
                            }
                            cx.notify();
                        })),
                );

            let list = rows.into_iter().map(|i| {
                let app = &all[i];
                let selected = self.selected.contains(&i);
                let installed = self.is_installed(app);
                let all_ids = app.ids.join(", ");
                h_flex()
                    .id(SharedString::from(format!("app-{}", app.ids[0])))
                    .px_4()
                    .py_2()
                    .gap_3()
                    .items_center()
                    .when(selected, |row| row.bg(theme.primary.opacity(0.09)))
                    .when(!selected, |row| row.hover(|r| r.bg(theme.accent)))
                    .child(
                        Checkbox::new(SharedString::from(format!("sel-{}", app.ids[0])))
                            .checked(selected)
                            .disabled(busy || !installed)
                            .on_change(cx.listener(move |this, v: &bool, _, cx| {
                                if *v {
                                    this.selected.insert(i);
                                } else {
                                    this.selected.remove(&i);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(!installed, |d| d.text_color(theme.muted_foreground))
                                    .child(i18n::app_name(app)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(i18n::app_desc(app)),
                            ),
                    )
                    .when(!installed, |row| {
                        row.child(Tag::secondary().small().child(t("debloat.not_installed")))
                    })
                    .child(
                        div()
                            .id(SharedString::from(format!("ids-{}", app.ids[0])))
                            .w(px(200.))
                            .flex_shrink_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(all_ids.clone())
                                    .max_w(px(360.))
                                    .build(window, cx)
                            })
                            .child(app.ids[0].clone()),
                    )
            });

            sections.push(
                v_flex()
                    .child(header)
                    .when(open, |s| s.children(list))
                    .into_any_element(),
            );
        }

        let list_card = v_flex()
            .flex_1()
            .min_h_0()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .overflow_hidden()
            .child(if self.loading && self.installed.is_none() {
                h_flex()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .child(t("debloat.scanning"))
                    .into_any_element()
            } else if sections.is_empty() {
                h_flex()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .text_color(theme.muted_foreground)
                    .child(t("debloat.no_match"))
                    .into_any_element()
            } else {
                div()
                    .id("apps-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(v_flex().children(sections))
                    .into_any_element()
            });

        let count = self.selected.len();
        let summary: SharedString = match &self.status {
            Some(s) => s.clone(),
            None if count == 0 => t("debloat.none_selected").into(),
            None => tf(
                "debloat.selected_summary",
                &[
                    ("count", &count.to_string()),
                    ("safe", &selected_in(Recommendation::Safe).to_string()),
                    (
                        "optional",
                        &selected_in(Recommendation::Optional).to_string(),
                    ),
                    ("unsafe", &selected_in(Recommendation::Unsafe).to_string()),
                ],
            )
            .into(),
        };
        let footer = h_flex()
            .flex_wrap()
            .px_6()
            .py_3()
            .gap_x_4()
            .gap_y_2()
            .items_center()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(summary),
            )
            .child(
                div().w(px(290.)).flex_none().child(
                    Select::new(&self.scope_select)
                        .disabled(busy)
                        .accessibility_label(t("debloat.scope_label")),
                ),
            )
            .child(
                Button::new("remove")
                    .danger()
                    .icon(IconName::Delete)
                    .label(if count == 0 {
                        t("debloat.remove_selected").to_string()
                    } else {
                        tn("debloat.remove_n", count, &[("count", &count.to_string())])
                    })
                    .loading(busy)
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm_removal(window, cx))),
            );

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .gap_4()
                    .child(
                        h_flex()
                            .items_start()
                            .justify_between()
                            .child(page_header(t("debloat.title"), t("debloat.subtitle"), cx))
                            .child(
                                Button::new("rescan")
                                    .icon(IconName::RefreshCw)
                                    .label(t("debloat.rescan"))
                                    .loading(self.loading)
                                    .disabled(busy)
                                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                            ),
                    )
                    .child(h_flex().flex_wrap().gap_3().children(tiles))
                    .child(toolbar)
                    .child(list_card),
            )
            .child(footer)
    }
}
