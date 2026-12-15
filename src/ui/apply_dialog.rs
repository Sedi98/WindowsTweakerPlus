//! Review-then-run dialog for the Tweaks page: lists every change that is about to be made, and after the
//! user confirms, shows overall progress plus the state of each step as it runs.

use super::tweaks::TweaksPage;
use crate::core::catalog::Tweak;
use crate::core::target::Target;
use crate::core::tweaks;
use crate::i18n::{self, t, tf, tn};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    h_flex, v_flex, ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// What `Apply` will do to one tweak.
#[derive(Clone)]
pub enum Op {
    Apply(&'static Tweak),
    Undo(&'static Tweak),
}

impl Op {
    fn label(&self) -> String {
        match self {
            Op::Apply(tw) => i18n::tweak_label(tw).to_string(),
            Op::Undo(tw) => match i18n::tweak_undo_label(tw) {
                Some(label) => label.to_string(),
                None => tf("apply.undo_fallback", &[("label", i18n::tweak_label(tw))]),
            },
        }
    }

    fn tweak(&self) -> &'static Tweak {
        match self {
            Op::Apply(t) | Op::Undo(t) => t,
        }
    }

    fn is_apply(&self) -> bool {
        matches!(self, Op::Apply(_))
    }
}

#[derive(Clone)]
enum Kind {
    RestorePoint,
    Tweak(Op),
    RestartExplorer,
}

enum Status {
    Pending,
    Running,
    Done,
    Skipped,
    Failed(String),
}

struct Step {
    label: String,
    /// Short verb shown in front of the label ("Apply", "Revert").
    verb: Option<&'static str>,
    kind: Kind,
    status: Status,
}

#[derive(PartialEq, Clone, Copy)]
enum Phase {
    Review,
    Running,
    /// The restore point could not be created; waiting for the user to continue or cancel.
    RestoreFailed,
    Finished,
}

pub struct ApplyDialog {
    steps: Vec<Step>,
    phase: Phase,
    target: Target,
    page: WeakEntity<TweaksPage>,
}

impl ApplyDialog {
    pub fn open(
        ops: Vec<Op>,
        restore_point: bool,
        restart_explorer: bool,
        target: Target,
        page: WeakEntity<TweaksPage>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut steps = Vec::new();
        let mut push = |label: String, verb, kind| {
            steps.push(Step {
                label,
                verb,
                kind,
                status: Status::Pending,
            })
        };
        if restore_point {
            push(t("apply.restore_point").into(), None, Kind::RestorePoint);
        }
        for op in ops {
            let verb = if op.is_apply() {
                t("apply.verb_apply")
            } else {
                t("apply.verb_revert")
            };
            push(op.label(), Some(verb), Kind::Tweak(op));
        }
        if restart_explorer {
            push(
                t("apply.restart_explorer").into(),
                None,
                Kind::RestartExplorer,
            );
        }
        let entity = cx.new(|_| Self {
            steps,
            phase: Phase::Review,
            target,
            page,
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(t("apply.title"))
                .w(px(560.))
                .close_button(false)
                .overlay_closable(false)
                .keyboard(false)
                .child(entity.clone())
        });
    }

    fn tweak_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.kind, Kind::Tweak(_)))
            .count()
    }

    fn finished_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| !matches!(s.status, Status::Pending | Status::Running))
            .count()
    }

    fn failed_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| matches!(s.status, Status::Failed(_)))
            .count()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Review {
            return;
        }
        self.page
            .update(cx, |p, cx| {
                p.busy = true;
                cx.notify();
            })
            .ok();
        self.run_from(0, window, cx);
    }

    /// Continues after a failed restore point, at the user's request.
    fn continue_without_restore_point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase == Phase::RestoreFailed {
            let next = self
                .steps
                .iter()
                .position(|s| matches!(s.status, Status::Pending))
                .unwrap_or(self.steps.len());
            self.run_from(next, window, cx);
        }
    }

    /// Abandons the remaining steps; nothing has been changed yet.
    fn cancel_remaining(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::RestoreFailed {
            return;
        }
        for s in self
            .steps
            .iter_mut()
            .filter(|s| matches!(s.status, Status::Pending))
        {
            s.status = Status::Skipped;
        }
        self.finish(window, cx);
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Finished;
        cx.notify();
        self.page
            .update(cx, |p, cx| {
                p.busy = false;
                p.detect(window, cx);
            })
            .ok();
    }

    fn run_from(&mut self, from: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Running;
        cx.notify();
        let target = self.target.clone();
        let total = self.steps.len();
        cx.spawn_in(window, async move |this, cx| {
            for i in from..total {
                let Ok((kind, applied)) = this.update(cx, |d, cx| {
                    d.steps[i].status = Status::Running;
                    cx.notify();
                    let applied = d
                        .steps
                        .iter()
                        .filter(|s| {
                            matches!(s.kind, Kind::Tweak(_)) && matches!(s.status, Status::Done)
                        })
                        .count();
                    (d.steps[i].kind.clone(), applied)
                }) else {
                    return;
                };
                let status = if matches!(kind, Kind::RestartExplorer) && applied == 0 {
                    Status::Skipped
                } else {
                    let target = target.clone();
                    let is_restore = matches!(kind, Kind::RestorePoint);
                    let result = cx
                        .background_spawn(async move {
                            match kind {
                                Kind::RestorePoint => tweaks::create_restore_point(),
                                Kind::Tweak(Op::Apply(t)) => tweaks::apply(t, &target),
                                Kind::Tweak(Op::Undo(t)) => tweaks::undo(t, &target),
                                Kind::RestartExplorer => {
                                    tweaks::restart_explorer();
                                    Ok(())
                                }
                            }
                        })
                        .await;
                    match result {
                        Ok(()) => Status::Done,
                        Err(e) => {
                            let status = Status::Failed(
                                e.trim()
                                    .lines()
                                    .next()
                                    .unwrap_or(t("common.failed"))
                                    .to_string(),
                            );
                            if is_restore {
                                // Pause: the user decides whether to go on without a restore point.
                                this.update(cx, |d, cx| {
                                    d.steps[i].status = status;
                                    d.phase = Phase::RestoreFailed;
                                    cx.notify();
                                })
                                .ok();
                                return;
                            }
                            status
                        }
                    }
                };
                if this
                    .update(cx, |d, cx| {
                        d.steps[i].status = status;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            this.update_in(cx, |d, window, cx| d.finish(window, cx))
                .ok();
        })
        .detach();
    }

    fn summary(&self) -> String {
        let tweak_total = self.tweak_count();
        let failed = self.failed_count();
        let ok = self
            .steps
            .iter()
            .filter(|s| matches!(s.kind, Kind::Tweak(_)) && matches!(s.status, Status::Done))
            .count();
        let reboot = self.steps.iter().any(|s| match (&s.kind, &s.status) {
            (Kind::Tweak(op), Status::Done) => op.tweak().reboot,
            _ => false,
        });
        let args = [("ok", ok.to_string()), ("total", tweak_total.to_string())];
        let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut text = tn("apply.summary", tweak_total, &args);
        if failed > 0 {
            let failed_text = tn(
                "apply.failed_steps",
                failed,
                &[("failed", &failed.to_string())],
            );
            text = tf(
                "apply.join_failed",
                &[("summary", &text), ("failed", &failed_text)],
            );
        }
        if reboot {
            text = tf("apply.reboot", &[("summary", &text)]);
        }
        text
    }

    fn header_text(&self) -> String {
        match self.phase {
            Phase::Review => tn(
                "apply.review",
                self.tweak_count(),
                &[
                    ("count", &self.tweak_count().to_string()),
                    ("target", &self.target.label()),
                ],
            ),
            Phase::Running => {
                let current = self
                    .steps
                    .iter()
                    .find(|s| matches!(s.status, Status::Running));
                match current {
                    Some(s) => tf(
                        "apply.step",
                        &[
                            ("n", &(self.finished_count() + 1).to_string()),
                            ("total", &self.steps.len().to_string()),
                            ("label", &s.label),
                        ],
                    ),
                    None => t("apply.working").into(),
                }
            }
            Phase::RestoreFailed => t("apply.restore_failed").into(),
            Phase::Finished => self.summary(),
        }
    }
}

impl Render for ApplyDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (success, danger) = (theme.success, theme.danger);

        let rows = self.steps.iter().enumerate().map(|(i, step)| {
            let marker: AnyElement = match &step.status {
                Status::Pending => div()
                    .size_2()
                    .rounded_full()
                    .border_1()
                    .border_color(muted)
                    .into_any_element(),
                Status::Running => Spinner::new().small().into_any_element(),
                Status::Done => Icon::new(IconName::CircleCheck)
                    .small()
                    .text_color(success)
                    .into_any_element(),
                Status::Failed(_) => Icon::new(IconName::CircleX)
                    .small()
                    .text_color(danger)
                    .into_any_element(),
                Status::Skipped => div()
                    .w_2()
                    .h(px(2.))
                    .rounded_full()
                    .bg(muted)
                    .into_any_element(),
            };
            let mut text = v_flex().flex_1().min_w_0().child(
                h_flex()
                    .gap_1p5()
                    .when_some(step.verb, |h, verb| {
                        h.child(div().text_xs().text_color(muted).child(verb))
                    })
                    .child(div().text_sm().child(step.label.clone())),
            );
            match &step.status {
                Status::Failed(e) => {
                    text = text.child(div().text_xs().text_color(danger).child(e.clone()))
                }
                Status::Skipped => {
                    text = text.child(div().text_xs().text_color(muted).child(t("apply.skipped")))
                }
                _ => {}
            }
            h_flex()
                .id(SharedString::from(format!("step-{i}")))
                .gap_3()
                .py_1p5()
                .items_start()
                .child(
                    div()
                        .w_4()
                        .h_6()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(marker),
                )
                .child(text)
        });

        let progress = (self.finished_count() as f32 / self.steps.len().max(1) as f32) * 100.0;

        let footer = match self.phase {
            Phase::Review => h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("apply-cancel")
                        .label(t("common.cancel"))
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("apply-confirm")
                        .primary()
                        .icon(IconName::Check)
                        .label(t("apply.confirm"))
                        .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
                ),
            Phase::Running => h_flex().gap_2().justify_end().child(
                Button::new("apply-wait")
                    .label(t("apply.applying"))
                    .loading(true)
                    .disabled(true),
            ),
            Phase::RestoreFailed => h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("apply-abort")
                        .label(t("common.cancel"))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.cancel_remaining(window, cx)),
                        ),
                )
                .child(
                    Button::new("apply-continue")
                        .danger()
                        .label(t("apply.continue_without_restore"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.continue_without_restore_point(window, cx)
                        })),
                ),
            Phase::Finished => h_flex().gap_2().justify_end().child(
                Button::new("apply-close")
                    .primary()
                    .label(t("common.close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            ),
        };

        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(muted).child(self.header_text()))
            .when(self.phase != Phase::Review, |v| {
                v.child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .child(Progress::new("apply-progress").value(progress)),
                        )
                        .child(div().text_xs().text_color(muted).w(px(44.)).child(format!(
                            "{}/{}",
                            self.finished_count(),
                            self.steps.len()
                        ))),
                )
            })
            .child(
                div()
                    .id("apply-steps")
                    .max_h(px(320.))
                    .px_3()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .overflow_y_scrollbar()
                    .children(rows),
            )
            .child(footer)
    }
}
