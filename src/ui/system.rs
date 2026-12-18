use super::widgets::page_header;
use crate::core::monitor::{Latest, Sampler};
use crate::core::sysinfo::{self, Snapshot};
use crate::i18n::{t, tf};
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName};
use gpui_kit::*;
use std::collections::VecDeque;
use std::time::Duration;

const HISTORY: usize = 60;
/// Marker unit for byte rates, formatted by `Metric::fmt` instead of translated.
const UNIT_BPS: &str = "bps";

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

    /// Number and unit for a value; byte rates scale themselves to B/KB/MB/GB per second.
    fn fmt(&self, v: f32) -> (String, String) {
        if self.unit == UNIT_BPS {
            let (mut v, mut i) = (v, 0);
            while v >= 1000.0 && i < 3 {
                v /= 1024.0;
                i += 1;
            }
            let d = if v < 10.0 && i > 0 { 1 } else { 0 };
            return (
                format!("{v:.d$}"),
                ["B/s", "KB/s", "MB/s", "GB/s"][i].into(),
            );
        }
        (format!("{v:.*}", self.decimals), t(self.unit).to_string())
    }

    fn value_text(&self) -> String {
        self.current.map_or(t("metric.na").into(), |v| {
            let (n, u) = self.fmt(v);
            format!("{n} {u}").trim().to_string()
        })
    }

    /// Number and unit separately, so the tile can size them differently.
    fn parts(&self) -> (String, String) {
        match self.current {
            Some(v) => self.fmt(v),
            None => (t("metric.na").to_string(), String::new()),
        }
    }

    fn range_text(&self) -> String {
        match self.range {
            Some((lo, hi)) => tf(
                "metric.range",
                &[("lo", &self.fmt(lo).0), ("hi", &self.fmt(hi).0)],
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
    /// CPU load / clock / power, RAM, GPU load / power, disk rate / busy, network total / rx / tx.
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
                Metric::new("metric.disk", UNIT_BPS, 0),
                Metric::new("metric.disk_active", "unit.percent", 0),
                Metric::new("metric.network", UNIT_BPS, 0),
                Metric::new("metric.net_rx", UNIT_BPS, 0),
                Metric::new("metric.net_tx", UNIT_BPS, 0),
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
            disk_bps,
            disk_active,
            net_rx,
            net_tx,
            seq,
        } = self.sampler.latest();
        let net_total = net_rx.zip(net_tx).map(|(r, t)| r + t);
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
                (6, disk_bps),
                (7, disk_active),
                (9, net_rx),
                (10, net_tx),
                (8, net_total),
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
                window.paint_path(path, color.opacity(0.10));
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
    .h(px(70.))
}

impl Render for SystemPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (ready, ram_ready) = (self.live_ready, self.ram_ready);
        // (main metric, secondary metrics, accent): CPU, memory, GPU.
        let groups: [(usize, &[usize], Hsla); 5] = [
            (0, &[1, 2], theme.cyan),
            (3, &[], theme.magenta),
            (6, &[7], theme.yellow),
            (8, &[9, 10], theme.green),
            (4, &[5], theme.red),
        ];
        let last = groups.len() - 1;
        let tiles = groups
            .into_iter()
            .enumerate()
            .map(|(n, (main, extra, color))| {
                let m = &self.metrics[main];
                let waiting = if m.title == "metric.ram" {
                    !ram_ready
                } else {
                    !ready
                };
                let max = m
                    .range
                    .map(|(_, hi)| {
                        let (n, u) = m.fmt(hi);
                        format!("{n} {u}").trim().to_string()
                    })
                    .unwrap_or_default();
                let (value, sub) = if waiting {
                    (
                        h_flex()
                            .h(px(44.))
                            .items_center()
                            .text_color(color)
                            .child(Spinner::new())
                            .into_any_element(),
                        t("system.reading").to_string(),
                    )
                } else {
                    let (num, unit) = m.parts();
                    let sub = if extra.is_empty() {
                        m.range_text()
                    } else {
                        extra
                            .iter()
                            .map(|&i| self.metrics[i].value_text())
                            .collect::<Vec<_>>()
                            .join("   ")
                    };
                    (
                        h_flex()
                            .items_baseline()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(38.))
                                    .line_height(px(44.))
                                    .font_weight(FontWeight::LIGHT)
                                    .child(num),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.muted_foreground)
                                    .child(unit),
                            )
                            .into_any_element(),
                        sub,
                    )
                };
                let mut tile = v_flex()
                    .id(m.title)
                    .relative()
                    .overflow_hidden()
                    .flex_1()
                    .min_w(px(150.))
                    .h(px(168.))
                    .px_5()
                    .pt_4()
                    .gap_1()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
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
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(max),
                            ),
                    )
                    .child(div().pt_2().child(value))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(sub),
                    )
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .child(sparkline(m.samples.iter().copied().collect(), color)),
                    );
                if n != last {
                    tile = tile.border_r_1().border_color(theme.border);
                }
                tile
            });
        let live = h_flex()
            .w_full()
            .overflow_hidden()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background.blend(theme.foreground.opacity(0.02)))
            .children(tiles);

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
                let theme = cx.theme();
                let items =
                    snapshot
                        .sections
                        .iter()
                        .filter(|s| !s.rows.is_empty())
                        .map(|section| {
                            let (icon, accent) = match section.kind {
                                "processor" => (IconName::Cpu, theme.blue),
                                "memory" => (IconName::MemoryStick, theme.magenta),
                                "storage" => (IconName::HardDrive, theme.yellow),
                                "graphics" => (IconName::LayoutDashboard, theme.red),
                                "mainboard" => (IconName::Settings2, theme.green),
                                _ => (IconName::Info, theme.cyan),
                            };
                            // Storage rows are mount points, so their label belongs to the text.
                            let line = |row: &crate::core::sysinfo::Row| {
                                let label = row.label.trim();
                                if section.kind == "storage" {
                                    format!("{label} {}", row.value)
                                } else {
                                    format!("{label}: {}", row.value)
                                }
                            };
                            let first = &section.rows[0];
                            let main = if section.kind == "storage" {
                                line(first)
                            } else {
                                first.value.clone()
                            };
                            let detail = section
                                .rows
                                .iter()
                                .skip(1)
                                .map(line)
                                .collect::<Vec<_>>()
                                .join("  ·  ");
                            h_flex()
                                .id(section.title)
                                .flex_1()
                                .min_w(px(340.))
                                .gap_4()
                                .items_start()
                                .child(
                                    div()
                                        .size_10()
                                        .flex_shrink_0()
                                        .rounded(theme.radius_lg)
                                        .bg(accent.opacity(0.16))
                                        .text_color(accent)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(Icon::new(icon)),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(theme.muted_foreground)
                                                .child(section.title),
                                        )
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(main),
                                        )
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(theme.muted_foreground)
                                                .child(detail),
                                        ),
                                )
                        });
                h_flex()
                    .flex_wrap()
                    .items_start()
                    .gap_x_8()
                    .gap_y_6()
                    .px_2()
                    .children(items)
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
