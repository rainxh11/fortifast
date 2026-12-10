use crate::{
    store::SavedProfile,
    theme::{FONT_FAMILY, color as c},
    widgets as ui,
};
use anyhow::Result;
use gpui_kit::{
    base::{Button, Scrollbar, ScrollbarMode},
    *,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub enum Action {
    Open,
    Menu { x: i32, y: i32 },
    Connect(u64),
    Disconnect,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    state: &'static str,
    sender: async_channel::Sender<Action>,
}

fn icon(state: &str) -> Result<Icon> {
    let data: &[u8] = match state {
        "connected" => {
            include_bytes!("../../../../fortifast-design-system/icons/tray/connected-32.png")
        }
        "connecting" => {
            include_bytes!("../../../../fortifast-design-system/icons/tray/connecting-32.png")
        }
        "error" => include_bytes!("../../../../fortifast-design-system/icons/tray/error-32.png"),
        _ => include_bytes!("../../../../fortifast-design-system/icons/tray/disconnected-32.png"),
    };
    let pixels = image::load_from_memory(data)?.into_rgba8();
    let (w, h) = pixels.dimensions();
    Ok(Icon::from_rgba(pixels.into_raw(), w, h)?)
}

impl Tray {
    #[cfg(all(test, feature = "visual-verification"))]
    pub(crate) fn test_context_click(&self) -> Result<()> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_RBUTTONUP};

        // tray-icon 0.28 receives Shell_NotifyIcon callbacks via this private message.
        const TRAY_CALLBACK: u32 = 6002;
        // SAFETY: The test posts to the tray window owned by this instance.
        let sent = unsafe {
            PostMessageW(
                self.icon.window_handle(),
                TRAY_CALLBACK,
                0,
                WM_RBUTTONUP as _,
            )
        };
        anyhow::ensure!(sent != 0, std::io::Error::last_os_error());
        Ok(())
    }

    pub fn new() -> Result<(Self, async_channel::Receiver<Action>)> {
        let (sender, receiver) = async_channel::unbounded();
        let clicks = sender.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                id,
                button,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
                && id.as_ref() == "fortifast"
            {
                let action = match button {
                    MouseButton::Left => Action::Open,
                    MouseButton::Right => Action::Menu {
                        x: position.x.round() as i32,
                        y: position.y.round() as i32,
                    },
                    MouseButton::Middle => return,
                };
                let _ = clicks.try_send(action);
            }
        }));
        let icon = TrayIconBuilder::new()
            .with_id("fortifast")
            .with_icon(icon("disconnected")?)
            .with_tooltip("FortiFast — Disconnected")
            .with_menu_on_right_click(false)
            .build()?;
        Ok((
            Self {
                icon,
                state: "disconnected",
                sender,
            },
            receiver,
        ))
    }

    pub fn update(&mut self, state: &'static str) -> Result<()> {
        if self.state != state {
            self.icon.set_icon(Some(icon(state)?))?;
            self.icon
                .set_tooltip(Some(format!("FortiFast — {state}")))?;
            self.state = state;
        }
        Ok(())
    }

    pub fn open_menu(&self, x: i32, y: i32, profiles: &[SavedProfile], active: bool, cx: &mut App) {
        if let Some(existing) = cx
            .windows()
            .into_iter()
            .find_map(|handle| handle.downcast::<TrayMenu>())
        {
            let _ = existing.update(cx, |_, window, _| window.remove_window());
        }
        let profiles: Vec<_> = profiles
            .iter()
            .map(|p| (p.id, p.profile.name.clone()))
            .collect();
        let rows = if active {
            1
        } else {
            profiles.len().clamp(1, 5)
        };
        let height = 154. + rows as f32 * 34.;
        let sender = self.sender.clone();
        let window_size = size(px(244.), px(height));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(0.), px(0.)),
                window_size,
            ))),
            window_background: WindowBackgroundAppearance::Transparent,
            titlebar: Some(TitlebarOptions {
                title: Some("FortiFast tray menu".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            focus: false,
            ..Default::default()
        };
        #[cfg(all(test, feature = "visual-verification"))]
        let options = if std::env::var_os("FORTIFAST_VISUAL_TRAY").is_some() {
            // Expose the same view as a capturable top-level window for Computer Use.
            WindowOptions {
                kind: WindowKind::Normal,
                ..options
            }
        } else {
            options
        };
        let _ = cx.open_window(options, |window, cx| {
            crate::configure_window_frame(window);
            position_menu(window, x, y, window_size);
            cx.new(|cx| {
                cx.observe_window_activation(window, |menu: &mut TrayMenu, window, _| {
                    if window.is_window_active() {
                        menu.activated = true;
                    } else if menu.activated {
                        window.remove_window();
                    }
                })
                .detach();
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                window.activate_window();
                TrayMenu {
                    sender,
                    profiles,
                    active,
                    focus,
                    activated: window.is_window_active(),
                    scroll: ScrollHandle::new(),
                }
            })
        });
    }
}

struct TrayMenu {
    sender: async_channel::Sender<Action>,
    profiles: Vec<(u64, String)>,
    active: bool,
    focus: FocusHandle,
    activated: bool,
    scroll: ScrollHandle,
}

impl TrayMenu {
    fn item(
        &self,
        id: impl Into<ElementId>,
        label: SharedString,
        icon: &'static str,
        action: impl Fn() -> Action + 'static,
    ) -> Button {
        let sender = self.sender.clone();
        Button::new(id)
            .aria_label(label.clone())
            .tab_index(0)
            .w_full()
            .h(px(32.))
            .flex_shrink_0()
            .px_2()
            .cursor_pointer()
            .hover(|style| style.bg(rgb(c::PANEL_HOVER)))
            .active(|style| style.bg(ui::cyan(0.20)))
            .focus_visible(|style| style.border_1().border_color(rgb(c::FOCUS)))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(ui::icon(icon, 17., c::PRIMARY))
                    .child(div().truncate().child(label)),
            )
            .on_click(move |_, window, _| {
                let _ = sender.try_send(action());
                window.remove_window();
            })
    }
}

impl Render for TrayMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut profiles = div().flex().flex_col().gap(px(2.));
        for (id, name) in &self.profiles {
            let id = *id;
            profiles = profiles.child(self.item(
                SharedString::from(format!("tray-connect-{id}")),
                name.clone().into(),
                "icons/connect.svg",
                move || Action::Connect(id),
            ));
        }
        let connection = if self.active {
            div().h(px(34.)).flex_shrink_0().child(self.item(
                "tray-disconnect",
                "Disconnect".into(),
                "icons/disconnect.svg",
                || Action::Disconnect,
            ))
        } else if self.profiles.is_empty() {
            div()
                .h(px(34.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px_2()
                .text_color(rgb(c::TEXT_MUTED))
                .child("No VPN profiles")
        } else {
            div()
                .relative()
                .h(px(34. * self.profiles.len().min(5) as f32))
                .flex_shrink_0()
                .child(
                    div()
                        .id("tray-profile-list")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(profiles),
                )
                .child(
                    Scrollbar::vertical(&self.scroll)
                        .mode(ScrollbarMode::Always)
                        .styles(|style| {
                            style.thumb(|thumb| thumb.bg(rgb(c::PRIMARY)).width(px(4.)))
                        }),
                )
        };
        div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(4.))
            .size_full()
            .p(px(10.))
            .font_family(FONT_FAMILY)
            .font_weight(FontWeight::BOLD)
            .text_size(px(16.))
            .line_height(px(20.))
            .text_color(rgb(c::TEXT))
            .overflow_hidden()
            .track_focus(&self.focus)
            .child(ui::frame(
                Some(rgb(c::BACKGROUND).into()),
                Some(ui::cyan(1.)),
                11.,
            ))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    window.remove_window();
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .h(px(24.))
                    .flex_shrink_0()
                    .line_height(px(24.))
                    .text_color(rgb(c::PRIMARY))
                    .px_2()
                    .text_size(px(18.))
                    .child("FortiFast"),
            )
            .child(self.item(
                "tray-open",
                "Open FortiFast".into(),
                "icons/shield.svg",
                || Action::Open,
            ))
            .child(
                div()
                    .h(px(25.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(ui::cyan(0.35))
                    .pt_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .px_2()
                            .text_color(rgb(c::TEXT_SECONDARY))
                            .child(if self.active {
                                "VPN session"
                            } else {
                                "Connect a profile"
                            }),
                    ),
            )
            .child(connection)
            .child(
                div()
                    .h(px(37.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(ui::cyan(0.35))
                    .pt_1()
                    .child(self.item(
                        "tray-quit",
                        "Quit FortiFast".into(),
                        "icons/close.svg",
                        || Action::Quit,
                    )),
            )
    }
}

fn position_menu(window: &Window, x: i32, y: i32, menu: Size<Pixels>) {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                GetClientRect, GetWindowRect, HWND_TOPMOST, SWP_NOACTIVATE, SetWindowPos,
            },
        },
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: Monitor queries write into local structs and positioning targets this live HWND.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return;
        }
        let (mut horizontal_dpi, mut vertical_dpi) = (96, 96);
        GetDpiForMonitor(
            monitor,
            MDT_EFFECTIVE_DPI,
            &mut horizontal_dpi,
            &mut vertical_dpi,
        );
        let width = (menu.width.as_f32() * horizontal_dpi as f32 / 96.).round() as i32;
        let height = (menu.height.as_f32() * vertical_dpi as f32 / 96.).round() as i32;
        let hwnd = handle.hwnd.get() as _;
        // Move onto the target monitor before measuring its actual non-client frame.
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
        let mut outer = RECT::default();
        let mut client = RECT::default();
        if GetWindowRect(hwnd, &mut outer) == 0 || GetClientRect(hwnd, &mut client) == 0 {
            return;
        }
        // SetWindowPos sizes the outer window. GPUI lays out inside its client area.
        let width = width + (outer.right - outer.left) - client.right;
        let height = height + (outer.bottom - outer.top) - client.bottom;
        let work = info.rcWork;
        let left = (x - width).clamp(work.left, (work.right - width).max(work.left));
        let above = if y - height >= work.top {
            y - height - 6
        } else {
            y + 6
        };
        let top = above.clamp(work.top, (work.bottom - height).max(work.top));
        SetWindowPos(hwnd, HWND_TOPMOST, left, top, width, height, SWP_NOACTIVATE);
    }
}

pub fn hide(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        // SAFETY: The borrowed GPUI window owns this HWND.
        unsafe {
            ShowWindow(handle.hwnd.get() as _, SW_HIDE);
        }
    }
}

pub fn show(window: &mut gpui_kit::Window) {
    if let Ok(h) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(h) = h.as_raw()
    {
        // SAFETY: The GPUI window owns the HWND and remains live during this call.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                h.hwnd.get() as _,
                windows_sys::Win32::UI::WindowsAndMessaging::SW_RESTORE,
            );
        }
    }
    window.activate_window();
}

#[cfg(all(test, feature = "visual-verification"))]
pub(crate) async fn verify_layout(cx: &mut AsyncApp, output: &std::path::Path) -> Result<()> {
    use anyhow::ensure;
    for (count, active) in [(0, false), (1, false), (3, false), (8, false), (1, true)] {
        let menu: AnyWindowHandle = cx
            .update(|cx| {
                let (tray, _) = Tray::new()?;
                let profiles = (0..count)
                    .map(|index| SavedProfile {
                        id: index + 1,
                        profile: fortifast_core::profile::ManualProfile {
                            name: format!("VPN profile {}", index + 1),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .collect::<Vec<_>>();
                tray.open_menu(1000, 900, &profiles, active, cx);
                cx.windows()
                    .into_iter()
                    .find_map(|handle| handle.downcast::<TrayMenu>())
                    .ok_or_else(|| anyhow::anyhow!("Tray menu did not open"))
            })?
            .into();
        cx.background_executor()
            .timer(std::time::Duration::from_millis(200))
            .await;
        cx.update(|cx| {
            menu.update(cx, |_, window, cx| {
                let rows = if active { 1 } else { count.clamp(1, 5) };
                let expected = 154. + rows as f32 * 34.;
                ensure!(
                    (window.viewport_size().height.as_f32() - expected).abs() <= 1.,
                    "Tray client height differs from content height for {count} profiles"
                );
                window.draw(cx).clear(cx);
                window
                    .render_to_image()?
                    .save(output.join(format!("tray-{count}-{active}.png")))?;
                window.remove_window();
                Ok::<_, anyhow::Error>(())
            })
        })??;
    }
    Ok(())
}
