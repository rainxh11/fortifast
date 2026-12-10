//! User-positioned QR scan frame, following OtpApp's local GDI capture flow.
use crate::{screen, theme::color as c, view::FortiFast, widgets};
use gpui_kit::{
    base::motion::{Transition, TransitionState},
    prelude::FluentBuilder,
    *,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Duration;
pub struct Scanner {
    owner: AnyWindowHandle,
    app: WeakEntity<FortiFast>,
    busy: bool,
    error: Option<String>,
    hovered: bool,
    motion: TransitionState<f32>,
    focus: FocusHandle,
}
fn hwnd(window: &Window) -> Option<windows_sys::Win32::Foundation::HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as _),
        _ => None,
    }
}
fn show(window: &Window, visible: bool) {
    if let Some(h) = hwnd(window) {
        // SAFETY: The borrowed Window owns a live native HWND; no ownership is transferred.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                h,
                if visible {
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOW
                } else {
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE
                },
            );
        }
    }
}
pub fn open(
    owner: AnyWindowHandle,
    app: WeakEntity<FortiFast>,
    cx: &mut App,
) -> anyhow::Result<()> {
    if cx
        .windows()
        .iter()
        .any(|w| w.downcast::<Scanner>().is_some())
    {
        return Ok(());
    }
    // Raw GPUI window: no opaque Root surface over the transparent scan region.
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(420.), px(360.)), cx)),
            window_min_size: Some(size(px(420.), px(180.))),
            window_background: WindowBackgroundAppearance::Transparent,
            titlebar: Some(TitlebarOptions {
                title: Some("FortiFast QR scanner".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        },
        move |window, cx| {
            if let Some(h) = hwnd(window) {
                crate::vertical::configure(h);
                // SAFETY: SetWindowPos changes only the z-order of this live scanner window.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::SetWindowPos(
                        h,
                        windows_sys::Win32::UI::WindowsAndMessaging::HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOMOVE
                            | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE,
                    );
                }
            }
            cx.new(|cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                Scanner {
                    owner,
                    app,
                    busy: false,
                    error: None,
                    hovered: false,
                    motion: TransitionState::default(),
                    focus,
                }
            })
        },
    )?;
    Ok(())
}
impl Scanner {
    fn scan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let region = match screen::marked_region(window, px(64.), px(2.)) {
            Ok(r) => r,
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.error = None;
        show(window, false);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(220))
                .await;
            let result = cx
                .background_executor()
                .spawn(async move { screen::capture(region).and_then(crate::qr::pixels) })
                .await;
            let _ = this.update_in(cx, |scan, window, cx| {
                scan.busy = false;
                match result {
                    Ok(uri) => {
                        let app = scan.app.clone();
                        let _ = scan.owner.update(cx, |_, window, cx| {
                            let _ = app.update(cx, |app, cx| app.accept_qr(uri, window, cx));
                        });
                        window.remove_window();
                    }
                    Err(e) => {
                        scan.error = Some(e.to_string());
                        show(window, true);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}
impl Render for Scanner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hover = self
            .motion
            .sample(
                if self.hovered { 1. } else { 0. },
                Transition::new(Duration::from_millis(120)).ease(widgets::ease),
                window,
                cx,
            )
            .value;
        div()
            .size_full()
            .flex()
            .flex_col()
            .border_2()
            .border_color(rgb(c::PRIMARY))
            .track_focus(&self.focus)
            .font_family(crate::theme::FONT_FAMILY)
            .text_color(rgb(c::TEXT))
            .on_key_down(cx.listener(|_, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    w.remove_window();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .h(px(64.))
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .p_2()
                    .bg(rgb(c::TITLEBAR))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .window_control_area(WindowControlArea::Drag)
                                    .child("Move this frame over a QR code"),
                            )
                            .child(
                                div()
                                    .id("scan-cancel")
                                    .role(Role::Button)
                                    .aria_label("Close scanner")
                                    .tab_index(0)
                                    .cursor_pointer()
                                    .on_click(|_, w, _| w.remove_window())
                                    .child("×"),
                            ),
                    )
                    .child(
                        gpui_kit::base::Button::new("capture-qr")
                            .role(Role::Button)
                            .aria_label("Scan QR region")
                            .tab_index(0)
                            .cursor_pointer()
                            .px_2()
                            .bg(rgb(c::PANEL_HOVER))
                            .border_1()
                            .border_color(rgb(c::PRIMARY))
                            .opacity(0.8 + 0.2 * hover)
                            .on_hover(cx.listener(|a, h, _, cx| {
                                a.hovered = *h;
                                cx.notify();
                            }))
                            .on_click(cx.listener(|a, _, w, cx| a.scan(w, cx)))
                            .child("Scan this region"),
                    ),
            )
            .child(div().flex_1())
            .when_some(self.error.clone(), |d, e| {
                d.child(
                    div()
                        .p_2()
                        .bg(rgb(c::DANGER_BACKGROUND))
                        .text_color(rgb(c::DANGER))
                        .child(e),
                )
            })
    }
}
