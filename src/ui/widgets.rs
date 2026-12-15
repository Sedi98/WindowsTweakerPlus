use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::*;

/// Page title block: one h1-level title and a muted description line.
pub fn page_header(title: &'static str, subtitle: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_2xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.into()),
        )
}

/// Page backdrop: the base background with a faint blue tint, so white cards read as raised.
pub fn page_tint(cx: &App) -> Hsla {
    cx.theme().background.blend(cx.theme().blue.opacity(0.06))
}

/// Bordered surface used for grouped content: base background on the tinted page, hairline, no shadow.
pub fn card(title: impl Into<SharedString>, accent: Hsla, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .p_4()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().background)
        .child(
            h_flex()
                .pb_1()
                .gap_2()
                .items_center()
                .child(div().w(px(3.)).h(px(16.)).rounded_full().bg(accent))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.into()),
                ),
        )
}
