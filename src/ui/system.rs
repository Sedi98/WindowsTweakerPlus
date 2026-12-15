use super::widgets::{card, page_header};
use crate::core::monitor::{Latest, Sampler};
use crate::core::sysinfo::{self, Snapshot};
use crate::i18n::{t, tf};
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName};
use gpui_kit::*;
use std::collections::VecDeque;
use std::time::Duration;

const HISTORY: usize = 60;

/// One live tile: current value, range seen this session and a sparkline of recent samples.
struct Metric {
    /// i18n key of the tile title (also its element id).
    title: &'static str,
    /// i18n key of the unit.
    unit: &'static str,
    decimals: usize,
    samples: VecDeque<f32>,
    current: Option<f32>,
    range: Option<(f32, f32)>,
}

impl Metric {
    fn new(title: &'static str, unit: &'static str, decimals: usize) -> Self {
        Self {
            title,
            unit,
            decimals,
            samples: VecDeque::new(),
            current: None,
            range: None,
        }
    }

    fn push(&mut self, value: Option<f32>) {
        self.current = value;
        let Some(v) = value else { return };
        if self.samples.len() == HISTORY {
            self.samples.pop_front();
        }
        self.samples.push_back(v);
        self.range = Some(self.range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
    }

    fn value_text(&self) -> String {
        self.current.map_or(t("metric.na").into(), |v| {
            format!("{v:.*} {}", self.decimals, t(self.unit))
                .trim()
                .to_string()
        })
    }

    fn range_text(&self) -> String {
        match self.range {
            Some((lo, hi)) => tf(
                "metric.range",
                &[
                    ("lo", &format!("{lo:.*}", self.decimals)),
                    ("hi", &format!("{hi:.*}", self.decimals)),
                ],
            ),
            None => t("metric.unavailable").into(),
        }
    }
}

pub struct SystemPage {
    snapshot: Option<Snapshot>,
    loading: bool,
    sampler: Sampler,
    last_seq: u64,
    /// False until the first real (post warm-up) sample arrives; tiles show a spinner meanwhile.
    live_ready: bool,
    /// False until the first tick has read memory usage.
    ram_ready: bool,
    /// CPU load, CPU clock, CPU power, RAM, GPU load, GPU power.
    metrics: Vec<Metric>,
    memory: Option<::sysinfo::System>,
}

impl SystemPage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            snapshot: None,
            loading: false,
            sampler: Sampler::start(),
            last_seq: 0,
            live_ready: false,
            ram_ready: false,
            metrics: vec![
                Metric::new("metric.cpu_load", "unit.percent", 1),
                Metric::new("metric.cpu_clock", "unit.ghz", 2),
                Metric::new("metric.cpu_power", "unit.w", 1),
                Metric::new("metric.ram", "unit.percent", 1),
                Metric::new("metric.gpu_load", "unit.percent", 1),
                Metric::new("metric.gpu_power", "unit.w", 1),
            ],
            memory: ::sysinfo::System::new().ok(),
        };
        page.refresh(cx);
        page.start_ticking(cx);
        page
    }

    fn start_ticking(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this.update(cx, |page, cx| page.tick(cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let Latest {
            cpu_load,
            cpu_ghz,
            cpu_watts,
            gpu_load,
            gpu_watts,
            seq,
        } = self.sampler.latest();
        let ram = self.memory.as_mut().and_then(|mem| {
            mem.refresh_memory();
            (mem.total_memory() > 0)
                .then(|| mem.used_memory() as f32 / mem.total_memory() as f32 * 100.0)
        });
        // Counter-backed tiles only advance when the sampler produced a new reading.
        if seq != self.last_seq {
            // The first counter sample is a warm-up spike; keep it out of the range and sparkline.
            let warm_up = self.last_seq == 0 && seq == 1;
            self.last_seq = seq;
            self.live_ready |= !warm_up;
            for (i, v) in [
                (0, cpu_load),
                (1, cpu_ghz),
                (2, cpu_watts),
                (4, gpu_load),
                (5, gpu_watts),
            ] {
                if !warm_up {
                    self.metrics[i].push(v);
                }
            }
        }
        self.metrics[3].push(ram);
        self.ram_ready = true;
        cx.notify();
    }

    /// Re-reads the hardware overview so its labels follow the interface language.
    pub fn relocalize(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let snapshot = cx.background_spawn(async { sysinfo::collect() }).await;
            this.update(cx, |page, cx| {
                page.snapshot = Some(snapshot);
                page.loading = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// Polyline with a faint fill underneath, scaled to the visible range of the samples.
fn sparkline(samples: Vec<f32>, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if samples.len() < 2 {
                return;
            }
            let (lo, hi) = samples
                .iter()
                .fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
            let span = (hi - lo).max(hi.abs() * 0.05).max(0.001);
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let step = w / (HISTORY - 1) as f32;
            let x0 = w - step * (samples.len() - 1) as f32;
            let point = |i: usize, v: f32| {
                let y = h - 2.0 - (v - lo) / span * (h - 4.0);
                bounds.origin + point(px(x0 + step * i as f32), px(y))
            };

            let mut fill = PathBuilder::fill();
            fill.move_to(bounds.origin + gpui_kit::point(px(x0), px(h)));
            for (i, &v) in samples.iter().enumerate() {
                fill.line_to(point(i, v));
            }
            fill.line_to(bounds.origin + gpui_kit::point(px(w), px(h)));
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, color.opacity(0.14));
            }

            let mut line = PathBuilder::stroke(px(1.5));
            for (i, &v) in samples.iter().enumerate() {
                if i == 0 {
                    line.move_to(point(i, v));
                } else {
                    line.line_to(point(i, v));
                }
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, color);
            }
        },
    )
    .w_full()
    .h(px(34.))
}

impl Render for SystemPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // One hue per family (CPU / memory / GPU), taken from the theme palette.
        let colors = [
            theme.blue,
            theme.blue,
            theme.blue,
            theme.magenta,
            theme.cyan,
            theme.cyan,
        ];

        let (ready, ram_ready) = (self.live_ready, self.ram_ready);
        let tiles = self.metrics.iter().zip(colors).map(|(m, color)| {
            // Counter-backed tiles wait for the first real sample; RAM for the first tick.
            let waiting = if m.title == "metric.ram" {
                !ram_ready
            } else {
                !ready
            };
            let (value, range) = if waiting {
                (
                    h_flex()
                        .h(px(36.))
                        .items_center()
                        .text_color(color)
                        .child(Spinner::new())
                        .into_any_element(),
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t("system.reading"))
                        .into_any_element(),
                )
            } else {
                (
                    div()
                        .text_3xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(m.value_text())
                        .into_any_element(),
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(m.range_text())
                        .into_any_element(),
                )
            };
            v_flex()
                .id(m.title)
                .w(px(236.))
                .gap_1()
                .p_4()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(color.opacity(0.28))
                .bg(theme.background.blend(color.opacity(0.07)))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().size_2().rounded_full().bg(color))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(t(m.title)),
                        ),
                )
                .child(value)
                .child(range)
                .child(
                    div()
                        .pt_2()
                        .child(sparkline(m.samples.iter().copied().collect(), color)),
                )
        });
        let live = h_flex().flex_wrap().items_start().gap_3().children(tiles);

        let subtitle = self
            .snapshot
            .as_ref()
            .map(|s| s.headline.clone())
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| t("system.subtitle").into());

        let header = h_flex()
            .items_start()
            .justify_between()
            .child(page_header(t("system.title"), subtitle, cx))
            .child(
                Button::new("refresh-system")
                    .icon(IconName::RefreshCw)
                    .label(t("system.refresh"))
                    .loading(self.loading)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );

        let details = match &self.snapshot {
            None => h_flex()
                .py_6()
                .justify_center()
                .items_center()
                .gap_2()
                .text_color(cx.theme().muted_foreground)
                .child(Spinner::new())
                .child(t("system.reading"))
                .into_any_element(),
            Some(snapshot) => {
                let accents = [
                    cx.theme().blue,
                    cx.theme().magenta,
                    cx.theme().cyan,
                    cx.theme().green,
                ];
                let cards = snapshot
                    .sections
                    .iter()
                    .filter(|s| !s.rows.is_empty())
                    .enumerate()
                    .map(|(n, section)| {
                        let rows = section.rows.iter().enumerate().map(|(i, row)| {
                            h_flex()
                                .id(SharedString::from(format!("{}-{i}", section.title)))
                                .gap_3()
                                .items_start()
                                .child(
                                    div()
                                        .w(px(130.))
                                        .flex_shrink_0()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(row.label.trim_start().to_string()),
                                )
                                .child(div().flex_1().min_w_0().text_sm().child(row.value.clone()))
                        });
                        card(section.title, accents[n % accents.len()], cx)
                            .flex_1()
                            .min_w(px(380.))
                            .gap_2()
                            .children(rows)
                    });
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_4()
                    .children(cards)
                    .into_any_element()
            }
        };

        v_flex().size_full().p_6().gap_5().child(header).child(
            div()
                .id("system-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(v_flex().gap_5().child(live).child(details)),
        )
    }
}
