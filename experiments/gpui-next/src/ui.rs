//! Native tokens corresponding to Lynx's dark surface and terminal palette.
use gpui::*;

pub const BG: u32 = 0x0d0d0d;
pub const SURFACE: u32 = 0x121212;
pub const CARD: u32 = 0x171717;
pub const HOVER: u32 = 0x222222;
pub const BORDER: u32 = 0x2b2b2b;
pub const TEXT: u32 = 0xf1f1f1;
pub const MUTED: u32 = 0xa4a4a4;
pub const DIM: u32 = 0x777777;
pub const ACCENT: u32 = 0xfba25e;
pub const LIVE: u32 = 0x72c79b;
pub const WARNING: u32 = 0xe5bb71;
pub const ERROR: u32 = 0xe88d87;
pub const MONO: &str = "DejaVu Sans Mono";

pub fn small(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.))
        .text_color(rgb(DIM))
        .child(label.into())
}

pub fn section(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label.into())
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .h(px(27.))
        .px_2()
        .rounded_md()
        .cursor_pointer()
        .bg(rgb(if active { HOVER } else { SURFACE }))
        .text_color(rgb(if active { TEXT } else { MUTED }))
        .hover(|style| style.bg(rgb(HOVER)).text_color(rgb(TEXT)))
        .child(label.into())
}

pub fn dot(color: u32) -> Div {
    div()
        .size(px(7.))
        .rounded_full()
        .bg(rgb(color))
        .flex_shrink_0()
}
