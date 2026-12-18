use super::apply_dialog::{ApplyDialog, Op};
use super::prefs::{self, Prefs};
use super::widgets::{card, page_header};
use crate::core::catalog::{self, Group, Preset, Scope, Tweak};
use crate::core::network::Tool;
use crate::core::target::Target;
use crate::core::tweaks;
use crate::i18n::{self, t, tf};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _, IconName, IndexPath, Sizable as _,
    WindowExt as _,
};
use std::collections::HashMap;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The Tweaks page and the Network page share this implementation; `scope` picks the catalog part.
pub struct TweaksPage {
    scope: Scope,
    tool_running: Option<Tool>,
    build: u32,
    search: Entity<InputState>,
    /// Detected state per tweak id (true = currently applied).
    detected: HashMap<&'static str, bool>,
    /// Desired state of toggle tweaks.
    want: HashMap<&'static str, bool>,
    /// Detected / desired option per group id (a tweak id).
    group_detected: HashMap<&'static str, Option<&'static str>>,
    group_want: HashMap<&'static str, Option<&'static str>>,
    group_selects: HashMap<&'static str, Entity<SelectState<Vec<SharedString>>>>,
    target: Target,
    targets: Vec<Target>,
    target_select: Entity<SelectState<Vec<SharedString>>>,
    prefs: Entity<Prefs>,
    detecting: bool,
    pub(super) busy: bool,
    _subscriptions: Vec<Subscription>,
}

fn in_scope(scope: Scope, category: &str) -> bool {
    catalog::catalog().scope_of_category(category) == scope
}

/// Icon of a Network preset; unknown ids fall back to a star.
fn preset_icon(id: &str) -> gpui_kit::assets::IconName {
    use gpui_kit::assets::IconName as Lucide;
    match id {
        "Gaming" => Lucide::Gamepad2,
        "Downloads" => Lucide::Download,
        "Standard" => Lucide::RotateCcw,
        _ => Lucide::Star,
    }
}

fn tool_label(tool: Tool) -> &'static str {
    match tool {
        Tool::FlushDns => t("network.tool.flush_dns"),
        Tool::RenewIp => t("network.tool.renew_ip"),
        Tool::ResetWinsock => t("network.tool.reset_winsock"),
        Tool::ResetTcpIp => t("network.tool.reset_tcpip"),
    }
}

fn group_labels(group: &'static Group) -> Vec<SharedString> {
    std::iter::once(t("tweaks.no_change").into())
        .chain(
            group
                .options
                .iter()
                .map(|o| SharedString::from(i18n::option_label(group, o))),
        )
        .collect()
}

impl TweaksPage {
    pub fn new(
        scope: Scope,
        prefs: Entity<Prefs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t("tweaks.search")));
        let mut subscriptions = vec![cx.observe(&search, |_, _, cx| cx.notify())];
        let mut group_selects = HashMap::new();
        for group in catalog::catalog()
            .groups
            .iter()
            .filter(|g| in_scope(scope, &g.category))
        {
            let select = cx.new(|cx| {
                SelectState::new(group_labels(group), Some(IndexPath::default()), window, cx)
            });
            let gid: &'static str = &group.id;
            subscriptions.push(cx.subscribe(
                &select,
                move |this, _, event: &SelectEvent<Vec<SharedString>>, cx| {
                    let SelectEvent::Confirm(value) = event;
                    let group = catalog::catalog().groups.iter().find(|g| g.id == gid);
                    let chosen = group
                        .and_then(|g| {
                            let v = value.as_ref()?;
                            g.options
                                .iter()
                                .find(|o| i18n::option_label(g, o) == v.as_ref())
                        })
                        .map(|o| o.tweak.as_str());
                    this.group_want.insert(gid, chosen);
                    cx.notify();
                },
            ));
            group_selects.insert(gid, select);
        }
        let (targets, target) = {
            let p = prefs.read(cx);
            (p.targets.clone(), p.target.clone())
        };
        // Network settings are machine-wide: they never follow the chosen profile.
        let target = if scope == Scope::Network {
            Target::CurrentUser
        } else {
            target
        };
        let labels = prefs::labels(&targets, Target::label);
        let start = prefs::index_of(&targets, &target);
        let target_select = cx.new(|cx| SelectState::new(labels, Some(start), window, cx));
        subscriptions.push(cx.observe_in(&prefs, window, |this, prefs, window, cx| {
            let wanted = prefs.read(cx).target.clone();
            if this.scope == Scope::General && wanted != this.target {
                this.target = wanted.clone();
                let index = prefs::index_of(&this.targets, &wanted);
                this.target_select
                    .update(cx, |s, cx| s.set_selected_index(Some(index), window, cx));
                this.detect(window, cx);
            }
            cx.notify();
        }));
        subscriptions.push(cx.subscribe_in(
            &target_select,
            window,
            |this, _, event: &SelectEvent<Vec<SharedString>>, window, cx| {
                let SelectEvent::Confirm(Some(value)) = event else {
                    return;
                };
                if let Some(t) = this.targets.iter().find(|t| t.label() == value.as_ref()) {
                    if *t != this.target {
                        this.target = t.clone();
                        let chosen = t.clone();
                        this.prefs.update(cx, |p, cx| {
                            p.target = chosen;
                            cx.notify();
                        });
                        this.detect(window, cx);
                    }
                }
            },
        ));
        let mut page = Self {
            scope,
            tool_running: None,
            target,
            prefs,
            targets,
            target_select,
            build: tweaks::windows_build(),
            search,
            detected: HashMap::new(),
            want: HashMap::new(),
            group_detected: HashMap::new(),
            group_want: HashMap::new(),
            group_selects,
            detecting: false,
            busy: false,
            _subscriptions: subscriptions,
        };
        page.detect(window, cx);
        page
    }

    /// Reads the live system state for every tweak and resets the pending selection to it.
    pub(super) fn detect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.detecting = true;
        cx.notify();
        let target = self.target.clone();
        let scope = self.scope;
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { tweaks::detect_all(&target, scope) })
                .await;
            this.update_in(cx, |page, window, cx| {
                page.detected.clear();
                page.want.clear();
                match result {
                    Ok(states) => page.detected.extend(states),
                    Err(e) => window.push_notification(
                        tf(
                            "tweaks.read_error",
                            &[("target", &page.target.label()), ("error", &e.to_string())],
                        ),
                        cx,
                    ),
                }
                let scope = page.scope;
                for t in catalog::catalog()
                    .tweaks
                    .iter()
                    .filter(|t| in_scope(scope, &t.category))
                {
                    page.want.insert(
                        t.id.as_str(),
                        page.detected.get(t.id.as_str()).copied().unwrap_or(false),
                    );
                }
                for group in catalog::catalog()
                    .groups
                    .iter()
                    .filter(|g| in_scope(scope, &g.category))
                {
                    let current = group
                        .options
                        .iter()
                        .find(|o| {
                            page.detected
                                .get(o.tweak.as_str())
                                .copied()
                                .unwrap_or(false)
                        })
                        .map(|o| o.tweak.as_str());
                    page.group_detected.insert(group.id.as_str(), current);
                    page.group_want.insert(group.id.as_str(), current);
                    let index = current
                        .and_then(|c| group.options.iter().position(|o| o.tweak == c))
                        .map_or(0, |i| i + 1);
                    if let Some(select) = page.group_selects.get(group.id.as_str()) {
                        select.update(cx, |s, cx| {
                            s.set_selected_index(Some(IndexPath::default().row(index)), window, cx)
                        });
                    }
                }
                page.detecting = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn supported(&self, t: &Tweak) -> bool {
        tweaks::is_supported(t, self.build)
    }

    fn pending(&self) -> Vec<Op> {
        let cat = catalog::catalog();
        let mut ops = Vec::new();
        for t in cat
            .tweaks
            .iter()
            .filter(|t| self.supported(t) && in_scope(self.scope, &t.category))
        {
            let was = self.detected.get(t.id.as_str()).copied().unwrap_or(false);
            let now = self.want.get(t.id.as_str()).copied().unwrap_or(was);
            if now && !was {
                ops.push(Op::Apply(t));
            } else if !now && was && tweaks::can_undo(t) {
                ops.push(Op::Undo(t));
            }
        }
        for g in cat
            .groups
            .iter()
            .filter(|g| in_scope(self.scope, &g.category))
        {
            let was = self.group_detected.get(g.id.as_str()).copied().flatten();
            if let Some(want) = self.group_want.get(g.id.as_str()).copied().flatten() {
                if Some(want) != was {
                    if let Some(t) = catalog::tweak(want) {
                        ops.push(Op::Apply(t));
                    }
                }
            }
        }
        ops
    }

    fn select_recommended(&mut self, cx: &mut Context<Self>) {
        let (build, scope) = (self.build, self.scope);
        for t in catalog::catalog().tweaks.iter().filter(|t| {
            t.recommended && tweaks::is_supported(t, build) && in_scope(scope, &t.category)
        }) {
            self.want.insert(t.id.as_str(), true);
        }
        cx.notify();
    }

    fn reset_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scope = self.scope;
        for t in catalog::catalog()
            .tweaks
            .iter()
            .filter(|t| in_scope(scope, &t.category))
        {
            let was = self.detected.get(t.id.as_str()).copied().unwrap_or(false);
            self.want.insert(t.id.as_str(), was);
        }
        for group in catalog::catalog()
            .groups
            .iter()
            .filter(|g| in_scope(scope, &g.category))
        {
            let current = self
                .group_detected
                .get(group.id.as_str())
                .copied()
                .flatten();
            self.choose_option(group, current, window, cx);
        }
        cx.notify();
    }

    /// Sets the pending option of a group (`None` = no change) and moves its picker.
    fn choose_option(
        &mut self,
        group: &'static Group,
        chosen: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.group_want.insert(group.id.as_str(), chosen);
        let index = chosen
            .and_then(|c| group.options.iter().position(|o| o.tweak == c))
            .map_or(0, |i| i + 1);
        if let Some(select) = self.group_selects.get(group.id.as_str()) {
            select.update(cx, |s, cx| {
                s.set_selected_index(Some(IndexPath::default().row(index)), window, cx)
            });
        }
    }

    /// Replaces the whole pending selection with a preset: its toggles are checked, every other
    /// toggle is unchecked, and each group takes the preset's option (or stays unchanged).
    fn apply_preset(
        &mut self,
        preset: &'static Preset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = self.scope;
        for t in catalog::catalog()
            .tweaks
            .iter()
            .filter(|t| in_scope(scope, &t.category))
        {
            self.want
                .insert(t.id.as_str(), preset.tweaks.contains(&t.id));
        }
        for group in catalog::catalog()
            .groups
            .iter()
            .filter(|g| in_scope(scope, &g.category))
        {
            let chosen = preset.groups.get(&group.id).and_then(|id| {
                group
                    .options
                    .iter()
                    .find(|o| &o.tweak == id)
                    .map(|o| o.tweak.as_str())
            });
            self.choose_option(group, chosen, window, cx);
        }
        cx.notify();
    }

    fn ask_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        if self.tool_running.is_some() || self.busy {
            return;
        }
        if !tool.needs_restart() {
            self.run_tool(tool, window, cx);
            return;
        }
        let this = cx.entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            alert
                .title(tf("network.confirm_title", &[("tool", tool_label(tool))]))
                .description(t("network.confirm_reset"))
                .confirm()
                .ok_text(t("network.confirm_ok"))
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    this.update(cx, |page, cx| page.run_tool(tool, window, cx));
                    true
                })
        });
    }

    fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        self.tool_running = Some(tool);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_spawn(async move { tool.run() }).await;
            this.update_in(cx, |page, window, cx| {
                page.tool_running = None;
                let name = tool_label(tool);
                let message = match result {
                    Ok(()) if tool.needs_restart() => {
                        tf("network.tool_done_restart", &[("tool", name)])
                    }
                    Ok(()) => tf("network.tool_done", &[("tool", name)]),
                    Err(e) => tf(
                        "network.tool_failed",
                        &[("tool", name), ("error", e.lines().next().unwrap_or(""))],
                    ),
                };
                window.push_notification(message, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ops = self.pending();
        if ops.is_empty() || self.busy {
            return;
        }
        ApplyDialog::open(
            ops,
            self.prefs.read(cx).restore_point,
            self.prefs.read(cx).restart_explorer,
            self.target.clone(),
            cx.entity().downgrade(),
            window,
            cx,
        );
    }

    fn matches(&self, query: &str, t: &'static Tweak) -> bool {
        query.is_empty()
            || i18n::tweak_label(t).to_lowercase().contains(query)
            || i18n::tweak_tooltip(t).to_lowercase().contains(query)
    }
}

impl Render for TweaksPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let cat = catalog::catalog();
        let pending = self.pending();
        let applying = pending.iter().filter(|o| matches!(o, Op::Apply(_))).count();
        let undoing = pending.len() - applying;

        let mut cards: Vec<(usize, AnyElement)> = Vec::new();
        let accents = [
            cx.theme().blue,
            cx.theme().magenta,
            cx.theme().cyan,
            cx.theme().green,
        ];
        let scope = self.scope;
        let network = scope == Scope::Network;
        let mut categories: Vec<_> = cat
            .categories
            .iter()
            .filter(|c| c.network == network)
            .collect();
        categories.sort_by_cached_key(|c| i18n::category_name(c).to_lowercase());
        for (n, category) in categories.into_iter().enumerate() {
            let mut weight = 0;
            let mut body: Vec<(String, AnyElement)> = Vec::new();
            for group in cat.groups.iter().filter(|g| g.category == category.id) {
                let visible = query.is_empty()
                    || i18n::group_label(group).to_lowercase().contains(&query)
                    || group
                        .options
                        .iter()
                        .any(|o| i18n::option_label(group, o).to_lowercase().contains(&query));
                if !visible {
                    continue;
                }
                let select = self
                    .group_selects
                    .get(group.id.as_str())
                    .expect("group select");
                body.push((
                    i18n::group_label(group).to_lowercase(),
                    v_flex()
                        .id(SharedString::from(format!("group-{}", group.id)))
                        .gap_1()
                        .child(div().text_sm().child(i18n::group_label(group)))
                        .child(
                            Select::new(select)
                                .small()
                                .disabled(self.busy || self.detecting),
                        )
                        .into_any_element(),
                ));
                weight += 2;
            }
            for t in cat.tweaks.iter().filter(|t| {
                t.category == category.id && self.supported(t) && self.matches(&query, t)
            }) {
                let id: &'static str = &t.id;
                let checked = self.want.get(id).copied().unwrap_or(false);
                let mut label = i18n::tweak_label(t).to_string();
                if !tweaks::can_undo(t) && self.detected.get(id).copied().unwrap_or(false) {
                    label = tf("tweaks.label_applied", &[("label", &label)]);
                }
                body.push((
                    i18n::tweak_label(t).to_lowercase(),
                    div()
                        .id(SharedString::from(format!("tweak-row-{id}")))
                        .tooltip({
                            let text = SharedString::from(i18n::tweak_tooltip(t));
                            move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(text.clone())
                                    .max_w(px(360.))
                                    .build(window, cx)
                            }
                        })
                        .child(
                            Checkbox::new(SharedString::from(format!("tweak-{id}")))
                                .label(label)
                                .checked(checked)
                                .on_change(cx.listener(move |this, value: &bool, _, cx| {
                                    this.want.insert(id, *value);
                                    cx.notify();
                                })),
                        )
                        .into_any_element(),
                ));
                weight += 1;
            }
            body.sort_by(|a, b| a.0.cmp(&b.0));
            let body: Vec<AnyElement> = body.into_iter().map(|(_, e)| e).collect();
            if !body.is_empty() {
                cards.push((
                    weight + 2,
                    card(
                        i18n::category_name(category),
                        accents[n % accents.len()],
                        cx,
                    )
                    .children(body)
                    .into_any_element(),
                ));
            }
        }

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

        let toolbar = h_flex()
            .gap_2()
            .child(
                Button::new("recommended")
                    .icon(IconName::Star)
                    .label(t("tweaks.select_recommended"))
                    .disabled(self.busy || self.detecting)
                    .on_click(cx.listener(|this, _, _, cx| this.select_recommended(cx))),
            )
            .child(
                Button::new("reset")
                    .icon(IconName::Undo2)
                    .label(t("tweaks.reset"))
                    .disabled(self.busy || self.detecting)
                    .on_click(cx.listener(|this, _, window, cx| this.reset_selection(window, cx))),
            )
            .child(
                Button::new("redetect")
                    .icon(IconName::RefreshCw)
                    .label(t("tweaks.redetect"))
                    .loading(self.detecting)
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.detect(window, cx))),
            )
            .child(div().flex_1())
            .child(
                div().w(px(240.)).child(
                    Input::new(&self.search)
                        .cleanable(true)
                        .prefix(gpui_kit::component::Icon::new(IconName::Search).small()),
                ),
            );

        let extras = network.then(|| {
            let locked = self.busy || self.detecting;
            let presets = cat.presets.iter().map(|p| {
                let text = SharedString::from(i18n::preset_tooltip(p));
                div()
                    .id(SharedString::from(format!("preset-{}", p.id)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(text.clone())
                            .max_w(px(360.))
                            .build(window, cx)
                    })
                    .child(
                        Button::new(SharedString::from(format!("preset-btn-{}", p.id)))
                            .icon(preset_icon(&p.id))
                            .label(i18n::preset_label(p))
                            .disabled(locked)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.apply_preset(p, window, cx)
                            })),
                    )
            });
            let tools = Tool::ALL.into_iter().map(|tool| {
                Button::new(SharedString::from(format!("tool-{}", tool_label(tool))))
                    .icon(IconName::RefreshCw)
                    .label(tool_label(tool))
                    .loading(self.tool_running == Some(tool))
                    .disabled(self.busy || self.tool_running.is_some())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.ask_tool(tool, window, cx)),
                    )
            });
            let row = |title: &'static str| {
                h_flex().flex_wrap().items_center().gap_2().child(
                    div()
                        .min_w(px(110.))
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
            };
            v_flex()
                .gap_2()
                .child(row(t("network.presets")).children(presets))
                .child(row(t("network.tools")).children(tools))
        });

        let (restart_explorer, restore_point) = {
            let p = self.prefs.read(cx);
            (p.restart_explorer, p.restore_point)
        };
        let summary: SharedString = match pending.len() {
            0 => t("tweaks.no_pending").into(),
            _ => tf(
                "tweaks.pending",
                &[
                    ("apply", &applying.to_string()),
                    ("undo", &undoing.to_string()),
                ],
            )
            .into(),
        };

        // Wraps onto a second row instead of clipping when a longer language fills the bar.
        let footer = h_flex()
            .flex_wrap()
            .px_6()
            .py_3()
            .gap_x_4()
            .gap_y_2()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .overflow_hidden()
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .when(!network, |footer| {
                footer.child(
                    div().w(px(250.)).flex_none().child(
                        Select::new(&self.target_select)
                            .disabled(self.busy || self.detecting)
                            .accessibility_label(t("tweaks.target_label")),
                    ),
                )
            })
            .child(
                Switch::new("restart-explorer")
                    .label(t("tweaks.restart_explorer"))
                    .checked(restart_explorer)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.prefs.update(cx, |p, cx| {
                            p.restart_explorer = *v;
                            cx.notify();
                        });
                    })),
            )
            .child(
                Switch::new("restore-point")
                    .label(t("tweaks.restore_point"))
                    .checked(restore_point)
                    .on_change(cx.listener(|this, v: &bool, _, cx| {
                        this.prefs.update(cx, |p, cx| {
                            p.restore_point = *v;
                            cx.notify();
                        });
                    })),
            )
            .child(
                Button::new("apply")
                    .primary()
                    .icon(IconName::Check)
                    .label(t("tweaks.apply"))
                    .loading(self.busy)
                    .disabled(pending.is_empty() || self.detecting)
                    .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
            );

        v_flex()
            .size_full()
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .p_6()
                    .gap_4()
                    .child(if network {
                        page_header(t("network.title"), t("network.subtitle"), cx)
                    } else {
                        page_header(t("tweaks.title"), t("tweaks.subtitle"), cx)
                    })
                    .child(toolbar)
                    .children(extras)
                    .child(
                        div()
                            .id("tweaks-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .child(grid),
                    ),
            )
            .child(footer)
    }
}
