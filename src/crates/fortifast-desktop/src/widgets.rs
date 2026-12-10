use crate::theme::color as c;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    base::{
        Scrollbar, ScrollbarMode,
        input::{Input, InputAccessibility, InputEditorStyle, InputState},
    },
    *,
};

pub fn field(
    label: &'static str,
    state: &Entity<InputState>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    state.update(cx, |state, _| {
        let mut selection: Hsla = rgb(c::PRIMARY).into();
        selection.a = 0.25;
        state.set_editor_style(InputEditorStyle {
            foreground: rgb(c::TEXT).into(),
            muted_foreground: rgb(c::TEXT_MUTED).into(),
            background: rgb(c::PANEL).into(),
            border: rgb(c::PRIMARY).into(),
            caret: rgb(c::PRIMARY).into(),
            selection,
            ..Default::default()
        });
        state.set_accessibility(
            InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
        );
    });
    let focus = state.read(cx).focus_handle(cx);
    let focused = focus.is_focused(window);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(
            div()
                .text_color(rgb(c::TEXT_SECONDARY))
                .text_size(px(12.))
                .child(label),
        )
        .child(
            div()
                .id(SharedString::from(format!("field-{label}")))
                .h(px(32.))
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .bg(rgb(c::PANEL))
                .border_1()
                .border_color(rgb(c::PRIMARY))
                .rounded_tl(px(4.))
                .rounded_br(px(4.))
                .when(focused, |d| d.border_2().border_color(rgb(c::FOCUS)))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| focus.focus(w, cx))
                .child(Input::new(state)),
        )
}
pub fn scroll(id: &'static str, handle: &ScrollHandle, content: impl IntoElement) -> Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(handle)
                .pr(px(14.))
                .child(content),
        )
        .child(
            Scrollbar::vertical(handle)
                .mode(ScrollbarMode::Always)
                .styles(|s| {
                    s.track(|s| s.bg(rgb(c::SIDEBAR).into()).width(px(12.)))
                        .thumb(|s| s.bg(rgb(c::PRIMARY)).width(px(5.)).radius(px(0.)))
                        .thumb_hover(|s| s.bg(rgb(c::PRIMARY_HOVER)).width(px(7.)))
                        .thumb_active(|s| s.bg(rgb(c::PRIMARY_PRESSED)).width(px(7.)))
                }),
        )
}
/// Draws the asymmetric chamfer on both the fill and the inset border.
pub fn frame(fill: Option<Hsla>, edge: Option<Hsla>, cut: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let w = bounds.size.width;
            let h = bounds.size.height;
            let cut = px(cut).min(w / 2.).min(h / 2.);
            let trace = |mut path: PathBuilder, inset: Pixels| {
                let a = bounds.origin;
                path.move_to(a + point(cut + inset, inset));
                path.line_to(a + point(w - inset, inset));
                path.line_to(a + point(w - inset, h - cut - inset));
                path.line_to(a + point(w - cut - inset, h - inset));
                path.line_to(a + point(inset, h - inset));
                path.line_to(a + point(inset, cut + inset));
                path.close();
                path.build()
            };
            if let Some(fill) = fill
                && let Ok(path) = trace(PathBuilder::fill(), px(0.))
            {
                window.paint_path(path, fill);
            }
            if let Some(edge) = edge
                && let Ok(path) = trace(PathBuilder::stroke(px(1.)), px(0.5))
            {
                window.paint_path(path, edge);
            }
        },
    )
    .absolute()
    .inset_0()
}

pub fn cyan(alpha: f32) -> Hsla {
    let mut color: Hsla = rgb(c::PRIMARY).into();
    color.a = alpha;
    color
}

pub fn icon(path: &'static str, size: f32, color: u32) -> Svg {
    svg()
        .path(path)
        .size(px(size))
        .flex_shrink_0()
        .text_color(rgb(color))
}

pub fn panel(fill: u32) -> Div {
    div()
        .relative()
        .child(frame(Some(rgb(fill).into()), Some(cyan(0.8)), 10.))
}

pub fn titlebar_surface() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            let origin = bounds.origin;
            let width = bounds.size.width;
            let height = bounds.size.height;
            let cut = px(crate::theme::metric::SHELL_CHAMFER);
            let mut path = PathBuilder::fill();
            path.move_to(origin + point(cut, px(0.)));
            path.line_to(origin + point(width, px(0.)));
            path.line_to(origin + point(width, height));
            path.line_to(origin + point(px(0.), height));
            path.line_to(origin + point(px(0.), cut));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(c::TITLEBAR));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(px(48.))
}

pub fn stripes() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |bounds, _, window, _| {
            for index in 0..3 {
                let origin = bounds.origin + point(px(24. * index as f32), px(0.));
                let mut path = PathBuilder::fill();
                path.move_to(origin + point(px(12.), px(0.)));
                path.line_to(origin + point(px(24.), px(0.)));
                path.line_to(origin + point(px(12.), px(14.)));
                path.line_to(origin + point(px(0.), px(14.)));
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, rgb(c::PRIMARY));
                }
            }
        },
    )
    .absolute()
    .bottom(px(2.))
    .right(px(36.))
    .w(px(72.))
    .h(px(14.))
}
pub fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(c::TEXT_MUTED))
        .child(text.into())
}
pub fn heading(text: &'static str) -> Div {
    div()
        .text_size(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(c::PRIMARY))
        .child(text)
}
pub fn bytes(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1e6)
    } else {
        format!("{:.1} KB", n as f64 / 1e3)
    }
}
pub fn ease(t: f32) -> f32 {
    if t < 0.5 {
        2. * t * t
    } else {
        1. - (-2. * t + 2.).powi(2) / 2.
    }
}
