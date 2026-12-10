use crate::{
    store::{SavedProfile, Store},
    theme::{FONT_FAMILY, color as c, metric as m},
    widgets as ui,
};
use fortifast_core::{
    client::{self, ConnectOptions, RetryPolicy},
    config::{Credentials, Profile},
    diagnostics::{Event, Level, LogEntry},
    profile::ManualProfile,
};
use gpui_kit::{
    base::{
        animation::Lerp,
        input::InputState,
        motion::{Transition, TransitionState},
    },
    prelude::FluentBuilder,
    *,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

#[cfg(all(test, feature = "visual-verification"))]
mod visual_tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Vpn,
    Profiles,
    Logs,
    Settings,
    Editor,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonStyle {
    Danger,
    Outline,
    Accent,
    Navigation(bool),
    Chrome,
}

#[derive(Default)]
struct Motion {
    hover: TransitionState<f32>,
    press: TransitionState<f32>,
}
pub struct FortiFast {
    tray: Option<crate::tray::Tray>,
    save_height_task: Option<Task<()>>,
    window_height: Pixels,
    generation: u64,
    loading: bool,
    import_mode: bool,
    store: Store,
    store_ok: bool,
    page: Page,
    next_page: Option<Page>,
    opacity: f32,
    fade: TransitionState<f32>,
    fields: HashMap<&'static str, Entity<InputState>>,
    draft: SavedProfile,
    editing: Option<u64>,
    scroll: ScrollHandle,
    log_scroll: ScrollHandle,
    hovered: HashSet<String>,
    pressed: HashSet<String>,
    motion: HashMap<String, Motion>,
    logs: VecDeque<LogEntry>,
    log_filter: bool,
    follow_logs: bool,
    status: String,
    active: Option<u64>,
    connected: bool,
    stopping: bool,
    quitting: bool,
    stop: Arc<AtomicBool>,
    otp_sender: Option<std::sync::mpsc::SyncSender<Zeroizing<String>>>,
    password_pending: Option<usize>,
    otp_pending: bool,
    auth: Entity<InputState>,
    sent: u64,
    received: u64,
    elapsed: Duration,
    address: String,
    error: Option<String>,
    delete_pending: Option<u64>,
    verbose: bool,
}
enum WorkerEvent {
    Session(Event),
    Otp,
    Finished(Result<(), String>),
}

impl FortiFast {
    fn profiles(
        &mut self,
        editing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = div().flex().flex_col().gap(px(7.)).p(px(12.));
        if self.store.profiles.is_empty() {
            rows = rows
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .child("No VPN profiles"),
                )
                .child(ui::note(
                    "Add an IPsec profile or import a FortiClient export.",
                ))
                .child(
                    self.button("empty-add", "Add profile", true, window, cx)
                        .self_start()
                        .gap_2()
                        .px_3()
                        .child(ui::icon("icons/plus.svg", 16., c::ON_PRIMARY))
                        .on_click(cx.listener(|a, _, w, cx| a.edit(None, w, cx))),
                );
        }
        for index in 0..self.store.profiles.len() {
            let p = &self.store.profiles[index];
            let id = p.id;
            let name = p.profile.name.clone();
            let endpoint = format!("{} · IPsec", p.profile.gateway);
            let active = self.active == Some(id);
            let action = if active {
                if self.connected { "" } else { "Cancel" }
            } else {
                "Connect"
            };
            let status_color = if active {
                if self.connected {
                    c::SUCCESS
                } else {
                    c::WARNING
                }
            } else {
                c::OFFLINE
            };
            let details = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(17.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::BOLD)
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(16.))
                        .text_color(rgb(c::TEXT_SECONDARY))
                        .truncate()
                        .child(endpoint),
                )
                .when(active && !self.connected, |d| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(c::WARNING))
                            .child(self.status.clone()),
                    )
                });
            let header = div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(14.))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(rgb(status_color))
                        .border_1()
                        .border_color(ui::cyan(if active { 0.08 } else { 0.35 })),
                )
                .child(details)
                .when(active && self.connected, |d| {
                    d.child(
                        div()
                            .h(px(32.))
                            .min_w(px(92.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .px_2()
                            .rounded(px(5.))
                            .bg(rgb(c::SUCCESS))
                            .text_color(rgb(c::ON_SUCCESS))
                            .font_weight(FontWeight::BOLD)
                            .child("Connected"),
                    )
                })
                .child(
                    self.styled_button(
                        format!("connect-{id}"),
                        action,
                        if active {
                            ButtonStyle::Danger
                        } else {
                            ButtonStyle::Outline
                        },
                        window,
                        cx,
                    )
                    .aria_label(if active && self.connected {
                        "Disconnect"
                    } else {
                        action
                    })
                    .min_w(px(if active && self.connected { 32. } else { 100. }))
                    .when(active && self.connected, |control| {
                        control.child(ui::icon("icons/disconnect.svg", 17., c::TEXT))
                    })
                    .when(!active, |control| {
                        control.flex_row_reverse().gap_2().child(ui::icon(
                            "icons/connect.svg",
                            17.,
                            c::PRIMARY,
                        ))
                    })
                    .disabled(self.stopping || (self.active.is_some() && !active))
                    .when(self.stopping || (self.active.is_some() && !active), |d| {
                        d.opacity(0.76)
                    })
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if active {
                            a.disconnect(cx);
                        } else {
                            a.connect(index, None, w, cx);
                        }
                    })),
                );
            let mut row = div()
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .gap_2()
                .min_h(px(m::PROFILE_ROW_HEIGHT))
                .py(px(6.))
                .px_3()
                .child(ui::frame(
                    Some(rgb(if active { c::PANEL_ACTIVE } else { c::PANEL }).into()),
                    Some(ui::cyan(if active { 0.95 } else { 0.48 })),
                    8.,
                ))
                .child(header);
            if editing {
                row = row.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            self.button(format!("edit-{id}"), "Edit", false, window, cx)
                                .on_click(
                                    cx.listener(move |a, _, w, cx| a.edit(Some(index), w, cx)),
                                ),
                        )
                        .child(
                            self.button(format!("duplicate-{id}"), "Duplicate", false, window, cx)
                                .on_click(cx.listener(move |a, _, w, cx| {
                                    a.edit(Some(index), w, cx);
                                    a.editing = None;
                                    a.draft.id = 0;
                                })),
                        )
                        .child(
                            self.button(format!("delete-{id}"), "Delete", false, window, cx)
                                .text_color(rgb(c::DANGER))
                                .on_click(cx.listener(move |a, _, _, cx| {
                                    if a.active == Some(id) {
                                        a.error = Some(
                                            "Disconnect this profile before deleting it.".into(),
                                        );
                                    } else {
                                        a.delete_pending = Some(id);
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
            rows = rows.child(row);
        }
        let list = ui::panel(c::BACKGROUND)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(ui::scroll("profiles-scroll", &self.scroll, rows));
        if editing {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .min_h_0()
                .gap_2()
                .child(ui::heading("Profiles"))
                .child(list)
                .into_any_element();
        }
        let elapsed = self.elapsed.as_secs();
        let title = self
            .active
            .and_then(|id| self.store.profiles.iter().find(|p| p.id == id))
            .map(|p| p.profile.name.clone())
            .unwrap_or_else(|| "No active connection".into());
        let (state_label, state_color) = if self.connected {
            ("Connected", c::SUCCESS)
        } else if self.active.is_some() {
            ("Connecting", c::WARNING)
        } else {
            ("Disconnected", c::OFFLINE)
        };
        let state_icon = if self.connected {
            div()
                .size(px(19.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(c::SUCCESS))
                .child(ui::icon("icons/check.svg", 14., c::ON_SUCCESS))
        } else {
            div().size(px(12.)).rounded_full().bg(rgb(state_color))
        };
        let stats_header = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(3.))
            .px_3()
            .py(px(8.))
            .child(ui::frame(
                Some(rgb(c::STATS_BACKGROUND).into()),
                Some(ui::cyan(0.8)),
                10.,
            ))
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(21.))
                    .truncate()
                    .child(title),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(rgb(state_color))
                    .text_size(px(14.))
                    .font_weight(FontWeight::BOLD)
                    .child(state_icon)
                    .child(state_label),
            );
        let mut metrics = div().flex().flex_col().px_3().py(px(5.));
        let values = [
            (
                "icons/clock.svg",
                if self.connected {
                    format!(
                        "{:02}:{:02}:{:02}",
                        elapsed / 3600,
                        elapsed / 60 % 60,
                        elapsed % 60
                    )
                } else {
                    "—".into()
                },
            ),
            (
                "icons/download.svg",
                if self.connected {
                    ui::bytes(self.received)
                } else {
                    "—".into()
                },
            ),
            (
                "icons/upload.svg",
                if self.connected {
                    ui::bytes(self.sent)
                } else {
                    "—".into()
                },
            ),
            (
                "icons/ip.svg",
                if self.connected {
                    self.address.clone()
                } else {
                    "—".into()
                },
            ),
        ];
        for (icon, value) in values {
            metrics = metrics.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(28.))
                    .text_size(px(15.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if self.connected {
                        c::TEXT
                    } else {
                        c::TEXT_MUTED
                    }))
                    .child(ui::icon(icon, 20., c::TEXT_SECONDARY))
                    .child(value),
            );
        }
        let stats = ui::panel(c::PANEL)
            .w(px(m::STATS_WIDTH))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .child(stats_header)
            .child(metrics);
        div()
            .flex()
            .gap_3()
            .size_full()
            .min_h_0()
            .child(list)
            .child(stats)
            .into_any_element()
    }
    fn logs_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .font_family("FantasqueSansM Nerd Font Mono")
            .text_size(px(13.));
        for entry in self
            .logs
            .iter()
            .filter(|e| !self.log_filter || e.level <= Level::Warn)
        {
            let seconds = entry
                .time
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let color = match entry.level {
                Level::Error => c::DANGER,
                Level::Warn => c::WARNING,
                Level::Info => c::SUCCESS,
                Level::Debug => c::PRIMARY,
                Level::Trace => c::TEXT_MUTED,
            };
            rows = rows.child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(c::TEXT_MUTED))
                            .child(format!(
                                "{:02}:{:02}:{:02}",
                                seconds / 3600 % 24,
                                seconds / 60 % 60,
                                seconds % 60
                            )),
                    )
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .text_color(rgb(color))
                            .child(entry.level.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(color))
                            .child(entry.message.clone()),
                    ),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .gap_2()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(ui::heading("Verbose logs"))
                    .child(div().flex_1())
                    .child(
                        self.button(
                            "log-filter",
                            if self.log_filter {
                                "Warnings"
                            } else {
                                "All levels"
                            },
                            self.log_filter,
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.log_filter = !a.log_filter;
                            cx.notify();
                        })),
                    )
                    .child(self.button("log-copy", "Copy", false, window, cx).on_click(
                        cx.listener(|a, _, _, cx| {
                            let text = a
                                .logs
                                .iter()
                                .map(|e| format!("{} {}", e.level, e.message))
                                .collect::<Vec<_>>()
                                .join("\n");
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }),
                    ))
                    .child(
                        self.button("log-clear", "Clear", false, window, cx)
                            .on_click(cx.listener(|a, _, _, cx| {
                                a.logs.clear();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                self.button(
                    "log-follow",
                    if self.follow_logs {
                        "✓ Follow latest"
                    } else {
                        "Follow latest"
                    },
                    self.follow_logs,
                    window,
                    cx,
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.follow_logs = !a.follow_logs;
                    cx.notify();
                })),
            )
            .child(ui::note(
                "UTC · metadata only · encrypted DNS and application payloads cannot be decoded",
            ))
            .child(
                ui::panel(c::STATS_BACKGROUND)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(ui::scroll("logs-scroll", &self.log_scroll, rows)),
            )
            .into_any_element()
    }
    fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let rows=div().flex().flex_col().gap_3().p_3()
            .child(ui::heading("Connection & diagnostics"))
            .child(ui::note("Automatic connection is configured per profile. Only one profile can auto-connect at launch."))
            .child(ui::note("Retries use 500 ms linear increments and stop at your chosen retry limit. Disconnect cancels pending retries."))
            .child(self.button("settings-profiles","Manage connection policies",false,window,cx).on_click(cx.listener(|a,_,w,cx|a.go(Page::Profiles,w,cx))))
            .child(self.button("settings-verbose",if self.verbose{"✓ Verbose traffic metadata"}else{"Verbose traffic metadata"},self.verbose,window,cx).on_click(cx.listener(|a,_,_,cx|{a.verbose= !a.verbose;cx.notify();})))
            .child(ui::note("Applies to the next session. Includes destination IP/port and observable plaintext DNS requests; never passwords, PSKs, OTPs or packet contents."))
            .child(ui::heading("Storage & lifetime"))
            .child(ui::note("Profiles and credentials use Windows DPAPI in %LOCALAPPDATA%\\FortiFast\\profiles.dat."))
            .child(ui::note("Close hides FortiFast in the tray. Minimize keeps it on the taskbar. Use Quit in the tray menu to disconnect and exit."))
            .child(ui::note("Wintun replaces Fortinet's adapter driver. The physical Fortinet filter can remain disabled."))
            .child(ui::note("FortiFast 0.2.0 · Cyan Tactical · Rajdhani / Fantasque Sans Mono Nerd Font"));
        ui::scroll("settings-scroll", &self.scroll, rows).into_any_element()
    }
}
impl Render for FortiFast {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .h(px(48.))
            .flex_shrink_0()
            .mx(px(12.))
            .px(px(5.))
            .relative()
            .border_b_1()
            .border_color(ui::cyan(0.55))
            .child(
                div()
                    .w(px(190.))
                    .h_full()
                    .flex()
                    .items_center()
                    .window_control_area(WindowControlArea::Drag)
                    .child(img("wordmark.svg").w(px(190.)).h(px(47.))),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                self.button("header-add", "", true, window, cx)
                    .aria_label("Add profile")
                    .child(ui::icon("icons/plus.svg", 20., c::ON_PRIMARY))
                    .on_click(cx.listener(|a, _, w, cx| a.edit(None, w, cx))),
            )
            .child(
                self.styled_button("header-minimize", "", ButtonStyle::Chrome, window, cx)
                    .aria_label("Minimize")
                    .child(ui::icon("icons/minus.svg", 20., c::TEXT))
                    .on_click(cx.listener(|_, _, window, _| window.minimize_window())),
            )
            .child(
                self.styled_button("header-close", "", ButtonStyle::Chrome, window, cx)
                    .aria_label("Close FortiFast")
                    .child(ui::icon("icons/close.svg", 20., c::TEXT))
                    .on_click(cx.listener(|a, _, w, _| a.close(w))),
            );
        let mut nav = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .w(px(m::SIDEBAR_WIDTH))
            .flex_shrink_0()
            .pl(px(9.))
            .pr(px(9.))
            .pt(px(11.))
            .pb(px(6.))
            .bg(rgb(c::SIDEBAR))
            .border_r_1()
            .border_color(ui::cyan(0.45));
        for (page, label, icon) in [
            (Page::Vpn, "VPN", "icons/shield.svg"),
            (Page::Profiles, "Profiles", "icons/profiles.svg"),
            (Page::Logs, "Logs", "icons/logs.svg"),
            (Page::Settings, "Settings", "icons/settings.svg"),
        ] {
            let selected =
                self.page == page || (page == Page::Profiles && self.page == Page::Editor);
            nav = nav.child(
                self.styled_button(
                    format!("nav-{label}"),
                    "",
                    ButtonStyle::Navigation(selected),
                    window,
                    cx,
                )
                .aria_label(label)
                .gap(px(11.))
                .h(px(38.))
                .px_3()
                .text_size(px(15.))
                .font_weight(FontWeight::BOLD)
                .child(ui::icon(
                    icon,
                    21.,
                    if selected { c::ON_PRIMARY } else { c::TEXT },
                ))
                .child(label)
                .w_full()
                .justify_start()
                .on_click(cx.listener(move |a, _, w, cx| a.go(page, w, cx))),
            );
        }
        nav = nav.child(div().flex_1()).child(
            div()
                .mx(px(3.))
                .pt_1()
                .border_t_1()
                .border_color(ui::cyan(0.35))
                .child(ui::note(concat!("v", env!("CARGO_PKG_VERSION")))),
        );
        let page = match self.page {
            Page::Vpn => self.profiles(false, window, cx),
            Page::Profiles => self.profiles(true, window, cx),
            Page::Editor => self.editor(window, cx),
            Page::Logs => self.logs_page(window, cx),
            Page::Settings => self.settings(window, cx),
        };
        let opacity = self
            .fade
            .sample(
                self.opacity,
                Transition::new(Duration::from_millis(80)).ease(ui::ease),
                window,
                cx,
            )
            .value;
        let mut content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p_3()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .opacity(opacity)
                    .child(page),
            );
        if let Some(error) = self.error.clone() {
            content = content.child(
                div()
                    .p_2()
                    .border_1()
                    .border_color(rgb(c::PRIMARY))
                    .bg(rgb(c::DANGER_BACKGROUND))
                    .text_color(rgb(c::DANGER))
                    .child(error),
            );
        }
        if self.otp_pending || self.password_pending.is_some() {
            let label = if self.otp_pending {
                "Gateway requests your OTP"
            } else {
                "Enter VPN password"
            };
            content = content.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .bg(rgb(c::PANEL))
                    .border_1()
                    .border_color(rgb(c::PRIMARY))
                    .child(ui::heading(label))
                    .child(ui::field(
                        "Authentication code / password",
                        &self.auth,
                        window,
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                self.button("auth-submit", "Continue", true, window, cx)
                                    .on_click(cx.listener(|a, _, w, cx| {
                                        let value = a.auth.read(cx).value().to_string();
                                        if a.otp_pending {
                                            if !(6..=8).contains(&value.len())
                                                || !value.bytes().all(|b| b.is_ascii_digit())
                                            {
                                                a.error =
                                                    Some("OTP must contain 6–8 digits".into());
                                                cx.notify();
                                                return;
                                            }
                                            if let Some(tx) = &a.otp_sender {
                                                let _ = tx.try_send(Zeroizing::new(value));
                                            }
                                            a.otp_pending = false;
                                        } else if let Some(index) = a.password_pending.take() {
                                            a.connect(index, Some(value), w, cx);
                                        }
                                        a.auth.update(cx, |s, cx| s.set_value("", w, cx));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                self.button("auth-cancel", "Cancel", false, window, cx)
                                    .on_click(cx.listener(|a, _, _, cx| {
                                        if a.active.is_some() {
                                            a.disconnect(cx);
                                        } else {
                                            a.password_pending = None;
                                            cx.notify();
                                        }
                                    })),
                            ),
                    ),
            );
        }
        if let Some(id) = self.delete_pending {
            content = content.child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(ui::note("Delete this profile and its credentials?"))
                    .child(
                        self.button("delete-confirm", "Delete", false, window, cx)
                            .text_color(rgb(c::DANGER))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                let before = a.store.profiles.clone();
                                a.store.profiles.retain(|p| p.id != id);
                                if !a.save_store() {
                                    a.store.profiles = before;
                                }
                                a.delete_pending = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        self.button("delete-cancel", "Cancel", false, window, cx)
                            .on_click(cx.listener(|a, _, _, cx| {
                                a.delete_pending = None;
                                cx.notify();
                            })),
                    ),
            );
        }
        div()
            .relative()
            .child(ui::frame(
                Some(rgb(c::BACKGROUND).into()),
                None,
                m::SHELL_CHAMFER,
            ))
            .flex()
            .flex_col()
            .size_full()
            .font_family(FONT_FAMILY)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(15.))
            .text_color(rgb(c::TEXT))
            .overflow_hidden()
            .child(ui::titlebar_surface())
            .child(bar)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .pb(px(14.))
                    .child(nav)
                    .child(content),
            )
            .child(ui::stripes())
            .child(ui::frame(
                None,
                Some(rgb(0xFFFFFF).into()),
                m::SHELL_CHAMFER,
            ))
    }
}

impl FortiFast {
    fn edit(&mut self, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.generation += 1;
        self.loading = false;
        self.draft = index
            .and_then(|i| self.store.profiles.get(i))
            .cloned()
            .unwrap_or_default();
        self.editing = index.map(|_| self.draft.id);
        self.populate(window, cx);
        self.import_mode = false;
        self.error = None;
        self.go(Page::Editor, window, cx);
    }
    fn populate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = &self.draft.profile;
        let values = vec![
            ("Name", p.name.clone(), false),
            ("Description", p.description.clone(), false),
            ("Gateway", p.gateway.clone(), false),
            ("UDP port", p.port.to_string(), false),
            ("Username", p.username.clone(), false),
            ("Pre-shared key", p.preshared_key.clone(), true),
            ("VPN password", self.draft.password.clone(), true),
            ("OTP URI", self.draft.otp_uri.clone(), true),
            ("Local ID", p.local_id.clone(), false),
            ("Peer ID", p.peer_id.clone(), false),
            ("Phase 1 proposals", p.phase1.join(", "), false),
            ("Phase 2 proposals", p.phase2.join(", "), false),
            ("DH group", p.dh_group.to_string(), false),
            ("PFS DH group", p.pfs_group.to_string(), false),
            ("IKE lifetime (seconds)", p.ike_lifetime.to_string(), false),
            ("ESP lifetime (seconds)", p.esp_lifetime.to_string(), false),
            (
                "ESP lifetime (KB, optional)",
                p.esp_lifetime_kb.map(|n| n.to_string()).unwrap_or_default(),
                false,
            ),
            ("IPv4 routes (CIDR)", p.routes.join(", "), false),
            ("Maximum retries", self.draft.max_retries.to_string(), false),
            ("Export path", String::new(), false),
            ("Export password", String::new(), true),
            ("Export profile (optional)", String::new(), false),
        ];
        self.fields = values
            .into_iter()
            .map(|(k, v, m)| (k, input(window, cx, &v, m)))
            .collect();
    }
    fn value(&self, key: &'static str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|e| e.read(cx).value().to_string())
            .unwrap_or_default()
    }
    fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        let result = (|| -> anyhow::Result<SavedProfile> {
            let mut draft = self.draft.clone();
            let p = &mut draft.profile;
            p.name = self.value("Name", cx);
            p.description = self.value("Description", cx);
            p.gateway = self.value("Gateway", cx);
            p.port = self
                .value("UDP port", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("UDP port must be 1..65535"))?;
            p.username = self.value("Username", cx);
            p.preshared_key = self.value("Pre-shared key", cx);
            p.local_id = self.value("Local ID", cx);
            p.peer_id = self.value("Peer ID", cx);
            p.phase1 = self
                .value("Phase 1 proposals", cx)
                .split(',')
                .map(|s| s.trim().into())
                .collect();
            p.phase2 = self
                .value("Phase 2 proposals", cx)
                .split(',')
                .map(|s| s.trim().into())
                .collect();
            p.dh_group = self
                .value("DH group", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid DH group"))?;
            p.pfs_group = self
                .value("PFS DH group", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid PFS group"))?;
            p.ike_lifetime = self
                .value("IKE lifetime (seconds)", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid IKE lifetime"))?;
            p.esp_lifetime = self
                .value("ESP lifetime (seconds)", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid ESP lifetime"))?;
            let kb = self.value("ESP lifetime (KB, optional)", cx);
            p.esp_lifetime_kb = if kb.trim().is_empty() {
                None
            } else {
                Some(
                    kb.parse()
                        .map_err(|_| anyhow::anyhow!("Invalid ESP KB lifetime"))?,
                )
            };
            p.routes = self
                .value("IPv4 routes (CIDR)", cx)
                .split(',')
                .map(|s| s.trim().into())
                .collect();
            p.build()?;
            draft.password = self.value("VPN password", cx);
            draft.otp_uri = self.value("OTP URI", cx);
            if !draft.otp_uri.trim().is_empty() {
                fortifast_core::otp::Totp::parse(&draft.otp_uri)?;
            }
            draft.max_retries = self
                .value("Maximum retries", cx)
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid maximum retries"))?;
            anyhow::ensure!(
                draft.max_retries <= 10000,
                "Maximum retries must be 0..10000"
            );
            if draft.id == 0 {
                draft.id = SystemTime::now().duration_since(UNIX_EPOCH)?.as_micros() as u64;
            }
            Ok(draft)
        })();
        match result {
            Ok(draft) => {
                if self.active == Some(draft.id) {
                    self.error = Some("Disconnect this profile before editing it.".into());
                    cx.notify();
                    return;
                }
                let previous = self.store.profiles.clone();
                if draft.auto_connect {
                    for p in &mut self.store.profiles {
                        p.auto_connect = false;
                    }
                }
                if let Some(index) = self.store.profiles.iter().position(|p| p.id == draft.id) {
                    self.store.profiles[index] = draft;
                } else {
                    self.store.profiles.push(draft);
                }
                if self.save_store() {
                    self.log(
                        Level::Info,
                        "Profile saved with Windows account encryption.",
                    );
                    self.error = None;
                    self.go(Page::Profiles, window, cx);
                } else {
                    self.store.profiles = previous;
                }
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        cx.notify();
    }
    fn pick(&mut self, qr: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let generation = self.generation;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                if qr {
                    "Choose OTP QR image"
                } else {
                    "Choose FortiClient XML export"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let selected = match picker.await {
                Ok(Ok(paths)) => Ok(paths.and_then(|p| p.into_iter().next())),
                _ => Err(anyhow::anyhow!("Could not open file picker")),
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    match selected? {
                        None => Ok(None),
                        Some(path) => {
                            if qr {
                                crate::qr::image(&path).map(Some)
                            } else {
                                Ok(Some(path.to_string_lossy().to_string()))
                            }
                        }
                    }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.generation != generation {
                    return;
                }
                app.loading = false;
                match result {
                    Ok(Some(value)) => {
                        if let Some(field) =
                            app.fields.get(if qr { "OTP URI" } else { "Export path" })
                        {
                            field.update(cx, |s, cx| s.set_value(value, window, cx));
                        }
                    }
                    Ok(None) => {}
                    Err(e) => app.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = true;
        let generation = self.generation;
        let path = self.value("Export path", cx);
        let password = Zeroizing::new(self.value("Export password", cx));
        let name = self.value("Export profile (optional)", cx);
        let vpn_password = self.value("VPN password", cx);
        let otp_uri = self.value("OTP URI", cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    Profile::load(
                        std::path::Path::new(&path),
                        &password,
                        if name.trim().is_empty() {
                            None
                        } else {
                            Some(&name)
                        },
                    )
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.generation != generation {
                    return;
                }
                app.loading = false;
                match result {
                    Ok(p) => {
                        app.draft.profile = ManualProfile::from_import(&p);
                        app.draft.password = vpn_password;
                        app.draft.otp_uri = otp_uri;
                        app.import_mode = false;
                        app.populate(window, cx);
                        app.scroll.set_offset(point(px(0.), px(0.)));
                        app.error = None;
                        app.log(
                            Level::Info,
                            "Export authenticated and decrypted locally; review before saving.",
                        );
                    }
                    Err(e) => app.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub fn accept_qr(&mut self, uri: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = self.fields.get("OTP URI") {
            field.update(cx, |s, cx| s.set_value(uri, window, cx));
            self.log(
                Level::Info,
                "Screen QR decoded locally; OTP URI ready for review.",
            );
        }
        cx.notify();
    }
    fn pair(
        &self,
        a: &'static str,
        b: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .gap_3()
            .w_full()
            .child(ui::field(a, &self.fields[a], window, cx))
            .child(ui::field(b, &self.fields[b], window, cx))
    }
    fn editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut content = div()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .child(ui::heading(if self.editing.is_some() {
                "Edit profile"
            } else {
                "Add profile"
            }))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        self.button(
                            "editor-manual",
                            "Manual setup",
                            !self.import_mode,
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.import_mode = false;
                            cx.notify();
                        })),
                    )
                    .child(
                        self.button(
                            "editor-import",
                            "Import FortiClient config",
                            self.import_mode,
                            window,
                            cx,
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.import_mode = true;
                            cx.notify();
                        })),
                    ),
            )
            .child(ui::note(
                "IPsec · IKEv1 aggressive · PSK / XAuth · Mode Config · NAT-T",
            ));
        if self.import_mode {
            content = content
                .child(ui::field(
                    "Export path",
                    &self.fields["Export path"],
                    window,
                    cx,
                ))
                .child(self.pair("Export password", "Export profile (optional)", window, cx))
                .child(ui::note(
                    "Import authenticates and decrypts locally. Review the settings before saving.",
                ))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            self.button("choose-export", "Choose config file…", false, window, cx)
                                .on_click(cx.listener(|a, _, w, cx| a.pick(false, w, cx))),
                        )
                        .child(
                            self.button("decrypt-export", "Decrypt & edit", true, window, cx)
                                .on_click(cx.listener(|a, _, w, cx| a.import(w, cx))),
                        ),
                );
            return ui::scroll("import-scroll", &self.scroll, content).into_any_element();
        }
        let sections = [
            (
                "Connection",
                vec![
                    ("Name", "Description"),
                    ("Gateway", "UDP port"),
                    ("Username", "Pre-shared key"),
                ],
            ),
            (
                "Phase 1",
                vec![
                    ("Phase 1 proposals", "DH group"),
                    ("IKE lifetime (seconds)", "Local ID"),
                ],
            ),
            (
                "Phase 2",
                vec![
                    ("Phase 2 proposals", "PFS DH group"),
                    ("ESP lifetime (seconds)", "ESP lifetime (KB, optional)"),
                ],
            ),
        ];
        for (title, pairs) in sections {
            content = content.child(ui::heading(title));
            for (a, b) in pairs {
                content = content.child(self.pair(a, b, window, cx));
            }
        }
        content=content.child(ui::field("Peer ID",&self.fields["Peer ID"],window,cx))
            .child(ui::note("Proposals: AES128|SHA1, AES256|SHA256. DH groups: 2, 5, 14, 19, 20. Replay protection stays enabled."))
            .child(ui::field("IPv4 routes (CIDR)",&self.fields["IPv4 routes (CIDR)"],window,cx))
            .child(ui::note("Comma separated IPv4 routes; existing LAN routes remain available."))
            .child(self.button("dpd",format!("{} Dead Peer Detection",if self.draft.profile.dead_peer_detection {"✓"}else{"○"}),self.draft.profile.dead_peer_detection,window,cx).on_click(cx.listener(|a,_,_,cx|{a.draft.profile.dead_peer_detection= !a.draft.profile.dead_peer_detection;cx.notify();})))
            .child(self.button("pfs",format!("{} Perfect Forward Secrecy",if self.draft.profile.pfs {"✓"}else{"○"}),self.draft.profile.pfs,window,cx).on_click(cx.listener(|a,_,_,cx|{a.draft.profile.pfs= !a.draft.profile.pfs;cx.notify();})))
            .child(ui::heading("Authentication"))
            .child(ui::field("VPN password",&self.fields["VPN password"],window,cx))
            .child(ui::note("Leave VPN password empty to prompt on each connection."))
            .child(ui::field("OTP URI",&self.fields["OTP URI"],window,cx))
            .child(ui::note("OTP is optional. Leave the URI empty to enter a code only when the gateway asks."))
            .child(div().flex().gap_2()
                .child(self.button("qr-image","QR image…",false,window,cx).on_click(cx.listener(|a,_,w,cx|a.pick(true,w,cx))))
                .child(self.button("qr-screen","Scan screen…",false,window,cx).on_click(cx.listener(|_,_,w,cx|{let _=crate::scanner::open(w.window_handle(),cx.entity().downgrade(),cx);}))))
            .child(ui::heading("Connection policy"))
            .child(self.button("auto-connect",format!("{} Connect automatically on app launch",if self.draft.auto_connect {"✓"}else{"○"}),self.draft.auto_connect,window,cx).on_click(cx.listener(|a,_,_,cx|{a.draft.auto_connect= !a.draft.auto_connect;cx.notify();})))
            .child(self.button("auto-retry",format!("{} Auto retry on failure / connection loss",if self.draft.auto_retry {"✓"}else{"○"}),self.draft.auto_retry,window,cx).on_click(cx.listener(|a,_,_,cx|{a.draft.auto_retry= !a.draft.auto_retry;cx.notify();})))
            .child(ui::field("Maximum retries",&self.fields["Maximum retries"],window,cx))
            .child(ui::note("500 ms, 1 s, 1.5 s … capped at 5 s. Default: 10 retries after the first attempt."));
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(ui::scroll("editor-scroll", &self.scroll, content))
            .child(
                div()
                    .p_3()
                    .flex()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(c::PRIMARY))
                    .child(
                        self.button("save-profile", "Save profile", true, window, cx)
                            .on_click(cx.listener(|a, _, w, cx| a.save_profile(w, cx))),
                    )
                    .child(
                        self.button("cancel-profile", "Cancel", false, window, cx)
                            .on_click(cx.listener(|a, _, w, cx| {
                                a.error = None;
                                a.go(Page::Profiles, w, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
fn input(window: &mut Window, cx: &mut App, value: &str, masked: bool) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .default_value(value.to_owned())
            .masked(masked)
    })
}
impl FortiFast {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_store(window, cx, Store::load(), true)
    }
    fn with_store(
        window: &mut Window,
        cx: &mut Context<Self>,
        loaded: anyhow::Result<Store>,
        autoconnect: bool,
    ) -> Self {
        let store_ok = loaded.is_ok();
        let error = loaded.as_ref().err().map(|e| e.to_string());
        let store = loaded.unwrap_or_default();
        let requested = std::env::args()
            .skip_while(|a| a != "--connect")
            .nth(1)
            .and_then(|a| a.parse::<u64>().ok());
        let auto = requested
            .and_then(|id| store.profiles.iter().position(|p| p.id == id))
            .or_else(|| store.profiles.iter().position(|p| p.auto_connect));
        let mut app = Self {
            tray: None,
            save_height_task: None,
            window_height: window.viewport_size().height,
            generation: 0,
            loading: false,
            import_mode: false,
            store,
            store_ok,
            page: Page::Vpn,
            next_page: None,
            opacity: 1.,
            fade: TransitionState::default(),
            fields: HashMap::new(),
            draft: SavedProfile::default(),
            editing: None,
            scroll: ScrollHandle::new(),
            log_scroll: ScrollHandle::new(),
            hovered: HashSet::new(),
            pressed: HashSet::new(),
            motion: HashMap::new(),
            logs: VecDeque::new(),
            log_filter: false,
            follow_logs: true,
            status: "Disconnected".into(),
            active: None,
            connected: false,
            stopping: false,
            quitting: false,
            stop: Arc::new(AtomicBool::new(false)),
            otp_sender: None,
            password_pending: None,
            otp_pending: false,
            auth: input(window, cx, "", true),
            sent: 0,
            received: 0,
            elapsed: Duration::ZERO,
            address: String::new(),
            error,
            delete_pending: None,
            verbose: true,
        };
        app.log(
            Level::Info,
            "FortiFast ready. Profiles are encrypted for your Windows account.",
        );
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = weak.update(cx, |app, _| app.close(window));
            false
        });
        if autoconnect {
            cx.observe_window_bounds(window, |app, window, cx| {
                if window.visibility() != WindowVisibility::Visible {
                    return;
                }
                let height = window.viewport_size().height;
                app.window_height = height;
                app.save_height_task = Some(cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(180))
                        .await;
                    let _ = crate::window_settings::save_height(height);
                }));
            })
            .detach();
            match crate::tray::Tray::new() {
                Ok((tray, events)) => {
                    app.tray = Some(tray);
                    cx.spawn_in(window, async move |this, cx| {
                        while let Ok(event) = events.recv().await {
                            if this
                                .update_in(cx, |app, window, cx| match event {
                                    crate::tray::Action::Open => crate::tray::show(window),
                                    crate::tray::Action::Menu { x, y } => {
                                        if let Some(tray) = &app.tray {
                                            tray.open_menu(
                                                x,
                                                y,
                                                &app.store.profiles,
                                                app.active.is_some(),
                                                cx,
                                            );
                                        }
                                    }
                                    crate::tray::Action::Connect(id) => {
                                        if let Some(index) =
                                            app.store.profiles.iter().position(|p| p.id == id)
                                        {
                                            crate::tray::show(window);
                                            app.connect(index, None, window, cx);
                                        }
                                    }
                                    crate::tray::Action::Disconnect => {
                                        if app.active.is_some() {
                                            app.disconnect(cx);
                                        }
                                    }
                                    crate::tray::Action::Quit => app.quit(window, cx),
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                }
                Err(e) => app.log(Level::Warn, format!("Tray unavailable: {e}")),
            }
        }
        if let Some(index) = auto.filter(|_| autoconnect) {
            cx.defer_in(window, move |app, window, cx| {
                app.connect(index, None, window, cx)
            });
        }
        app
    }
    fn log(&mut self, level: Level, message: impl Into<String>) {
        if self.logs.len() == 4000 {
            self.logs.pop_front();
        }
        self.logs.push_back(LogEntry {
            time: SystemTime::now(),
            level,
            message: message.into(),
        });
    }
    fn update_tray(&mut self) {
        let state = if self.connected {
            "connected"
        } else if self.active.is_some() {
            "connecting"
        } else if self.status == "Connection failed" {
            "error"
        } else {
            "disconnected"
        };
        if let Some(tray) = &mut self.tray {
            let _ = tray.update(state);
        }
    }
    fn save_store(&mut self) -> bool {
        if !self.store_ok {
            self.error =
                Some("Profile store could not be loaded; refusing to overwrite it.".into());
            return false;
        }
        match self.store.save() {
            Ok(()) => {
                self.update_tray();
                true
            }
            Err(e) => {
                self.error = Some(e.to_string());
                false
            }
        }
    }
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == page && self.next_page.is_none() {
            return;
        }
        self.next_page = Some(page);
        self.opacity = 0.;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            let _ = this.update_in(cx, |app, _, cx| {
                if let Some(page) = app.next_page.take() {
                    app.page = page;
                    app.scroll.set_offset(point(px(0.), px(0.)));
                }
                app.opacity = 1.;
                cx.notify();
            });
        })
        .detach();
    }
    fn button(
        &mut self,
        id: impl Into<String>,
        text: impl Into<SharedString>,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::Button {
        let style = if selected {
            ButtonStyle::Accent
        } else {
            ButtonStyle::Outline
        };
        self.styled_button(id, text, style, window, cx)
    }

    fn styled_button(
        &mut self,
        id: impl Into<String>,
        text: impl Into<SharedString>,
        style: ButtonStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::base::Button {
        let selected = matches!(style, ButtonStyle::Accent | ButtonStyle::Navigation(true));
        let quiet = matches!(style, ButtonStyle::Chrome | ButtonStyle::Navigation(_));
        let id = id.into();
        let motion = self.motion.entry(id.clone()).or_default();
        let policy = || Transition::new(Duration::from_millis(120)).ease(ui::ease);
        let hover = motion
            .hover
            .sample(
                if self.hovered.contains(&id) { 1. } else { 0. },
                policy(),
                window,
                cx,
            )
            .value;
        let press = motion
            .press
            .sample(
                if self.pressed.contains(&id) { 1. } else { 0. },
                policy(),
                window,
                cx,
            )
            .value;
        let danger = style == ButtonStyle::Danger;
        let (surface, highlight, opacity) = if danger {
            (c::DANGER_BUTTON, c::DANGER_PRESSED, 1.)
        } else if selected {
            (c::PRIMARY, c::PRIMARY_PRESSED, 1.)
        } else if quiet {
            (c::PANEL_HOVER, c::PRIMARY_PRESSED, hover.max(press))
        } else {
            (c::PANEL, c::PRIMARY_PRESSED, 1.)
        };
        let mut fill: Hsla = rgb(surface).into();
        let hovered: Hsla = rgb(if danger {
            c::DANGER_HOVER
        } else if selected {
            c::PRIMARY_HOVER
        } else {
            c::PANEL_HOVER
        })
        .into();
        fill = fill
            .lerp(&hovered, hover * 0.65)
            .lerp(&rgb(highlight).into(), press * 0.55);
        fill.a = opacity;
        let hover_id = id.clone();
        let down = id.clone();
        let up = id.clone();
        let label = text.into();
        gpui_kit::base::Button::new(SharedString::from(id))
            .role(Role::Button)
            .aria_label(label.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .min_w(px(32.))
            .h(px(32.))
            .px_2()
            .gap_1()
            .relative()
            .top(px(press))
            .when(style == ButtonStyle::Outline, |button| {
                button
                    .border_1()
                    .border_color(ui::cyan(0.85))
                    .rounded(px(5.))
            })
            .when(
                matches!(style, ButtonStyle::Accent | ButtonStyle::Danger),
                |button| button.rounded(px(5.)),
            )
            .when(style != ButtonStyle::Navigation(true), |button| {
                button.bg(fill)
            })
            .when(style == ButtonStyle::Navigation(true), |button| {
                button.child(ui::frame(Some(fill), None, 7.))
            })
            .text_color(rgb(if selected { c::ON_PRIMARY } else { c::TEXT }))
            .text_size(px(13.))
            .font_weight(FontWeight::BOLD)
            .cursor_pointer()
            .focus_visible(|s| s.border_2().border_color(rgb(c::FOCUS)))
            .on_hover(cx.listener(move |app, hovered, _, cx| {
                if *hovered {
                    app.hovered.insert(hover_id.clone());
                } else {
                    app.hovered.remove(&hover_id);
                    app.pressed.remove(&hover_id);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    app.pressed.insert(down.clone());
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    app.pressed.remove(&up);
                    cx.notify();
                }),
            )
            .when(!label.is_empty(), |button| button.child(label))
    }
    fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.stop.store(true, Ordering::Release);
        self.status = "Disconnecting…".into();
        self.stopping = true;
        self.otp_pending = false;
        self.password_pending = None;
        self.otp_sender = None;
        cx.notify();
    }
    fn close(&mut self, window: &mut Window) {
        self.persist_height();
        if self.tray.is_some() {
            crate::tray::hide(window);
        } else {
            window.minimize_window();
        }
    }

    fn persist_height(&mut self) {
        self.save_height_task.take();
        let _ = crate::window_settings::save_height(self.window_height);
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_height();
        if self.active.is_some() {
            self.quitting = true;
            self.disconnect(cx);
        } else {
            self.finish_exit(window, cx);
        }
    }

    fn finish_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tray.take();
        for handle in cx.windows() {
            let _ = handle.update(cx, |_, window, _| {
                crate::tray::hide(window);
                window.remove_window();
            });
        }
        // Deliver the focus loss while the Windows accessibility adapter is still alive.
        crate::tray::hide(window);
        window.remove_window();
    }
    fn connect(
        &mut self,
        index: usize,
        password: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.is_some() {
            return;
        }
        let Some(saved) = self.store.profiles.get(index).cloned() else {
            return;
        };
        match crate::elevation::relaunch_if_needed(saved.id) {
            Ok(true) => {
                self.persist_height();
                self.finish_exit(window, cx);
                return;
            }
            Ok(false) => {}
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
                return;
            }
        }
        let profile = match saved.profile.build() {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(e.to_string());
                cx.notify();
                return;
            }
        };
        let password = password.unwrap_or(saved.password.clone());
        if password.is_empty() {
            self.password_pending = Some(index);
            self.auth.update(cx, |s, cx| s.set_value("", window, cx));
            self.auth.read(cx).focus_handle(cx).focus(window, cx);
            cx.notify();
            return;
        }
        let dll = match fortifast_core::network::default_dll() {
            Ok(p) => p,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        self.stop = Arc::new(AtomicBool::new(false));
        self.active = Some(saved.id);
        self.connected = false;
        self.stopping = false;
        self.error = None;
        self.status = "Connecting…".into();
        self.sent = 0;
        self.received = 0;
        self.elapsed = Duration::ZERO;
        self.address.clear();
        let stop = self.stop.clone();
        let otp_stop = stop.clone();
        let verbose = self.verbose;
        let (tx, rx) = async_channel::bounded(2048);
        let (otp_tx, otp_rx) = std::sync::mpsc::sync_channel(1);
        self.otp_sender = Some(otp_tx);
        let sink = tx.clone();
        let prompt = tx.clone();
        std::thread::spawn(move || {
            let credentials = Credentials {
                config_password: String::new(),
                vpn_password: password,
                otp_uri: saved.otp_uri,
            };
            let options = ConnectOptions {
                stop,
                verbose,
                retry: RetryPolicy {
                    max_retries: if saved.auto_retry {
                        saved.max_retries
                    } else {
                        0
                    },
                },
                events: Arc::new(move |event| match event {
                    Event::Log(ref e) if e.level >= Level::Debug => {
                        let _ = sink.try_send(WorkerEvent::Session(event));
                    }
                    Event::Stats { .. } => {
                        let _ = sink.try_send(WorkerEvent::Session(event));
                    }
                    _ => {
                        let _ = sink.send_blocking(WorkerEvent::Session(event));
                    }
                }),
                manual_otp: Box::new(move || {
                    let _ = prompt.try_send(WorkerEvent::Otp);
                    loop {
                        if otp_stop.load(Ordering::Acquire) {
                            anyhow::bail!("OTP entry cancelled");
                        }
                        match otp_rx.recv_timeout(Duration::from_millis(100)) {
                            Ok(code) => {
                                anyhow::ensure!(
                                    (6..=8).contains(&code.len())
                                        && code.bytes().all(|b| b.is_ascii_digit()),
                                    "OTP must contain 6–8 digits"
                                );
                                return Ok(code);
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(_) => anyhow::bail!("OTP prompt closed"),
                        }
                    }
                }),
                ..Default::default()
            };
            let result = client::connect_with_options(&profile, &credentials, &dll, options)
                .map_err(|e| e.to_string());
            let _ = tx.send_blocking(WorkerEvent::Finished(result));
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                let done = matches!(event, WorkerEvent::Finished(_));
                if this
                    .update_in(cx, |app, window, cx| {
                        app.worker_event(event, window, cx);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                if done {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn worker_event(&mut self, event: WorkerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            WorkerEvent::Session(Event::Log(entry)) => {
                if self.logs.len() == 4000 {
                    self.logs.pop_front();
                }
                self.logs.push_back(entry);
                if self.follow_logs {
                    self.log_scroll.set_offset(point(px(0.), -px(1_000_000.)));
                }
            }
            WorkerEvent::Session(Event::Connecting { attempt }) => {
                self.connected = false;
                self.status = format!("Connecting… attempt {attempt}");
                self.sent = 0;
                self.received = 0;
                self.elapsed = Duration::ZERO;
                self.address.clear();
            }
            WorkerEvent::Session(Event::Retry { attempt, delay }) => {
                self.connected = false;
                self.status = format!("Retry {attempt} in {} ms", delay.as_millis());
            }
            WorkerEvent::Session(Event::Connected { address }) => {
                self.connected = true;
                self.status = "Connected".into();
                self.address = address.to_string();
            }
            WorkerEvent::Session(Event::Stats {
                elapsed,
                sent,
                received,
                ..
            }) => {
                self.elapsed = elapsed;
                self.sent = sent;
                self.received = received;
            }
            WorkerEvent::Session(Event::Disconnected) => {
                self.connected = false;
            }
            WorkerEvent::Otp => {
                self.otp_pending = true;
                self.auth.update(cx, |s, cx| s.set_value("", window, cx));
                self.auth.read(cx).focus_handle(cx).focus(window, cx);
            }
            WorkerEvent::Finished(result) => {
                self.active = None;
                self.connected = false;
                self.stopping = false;
                self.otp_sender = None;
                self.otp_pending = false;
                self.sent = 0;
                self.received = 0;
                self.elapsed = Duration::ZERO;
                self.address.clear();
                match result {
                    Ok(()) => {
                        self.status = "Disconnected".into();
                        self.log(Level::Info, "Disconnected; networking restored.");
                    }
                    Err(e) => {
                        self.status = "Connection failed".into();
                        self.error = Some(e.clone());
                        self.log(Level::Error, e);
                    }
                }
                if self.quitting {
                    self.finish_exit(window, cx);
                }
            }
        }
        self.update_tray();
    }
}
