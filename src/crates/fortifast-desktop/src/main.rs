#![cfg_attr(windows, windows_subsystem = "windows")]
extern crate gpui_kit as gpui;
mod elevation;
mod instance;
mod qr;
mod scanner;
mod screen;
mod store;
pub mod theme;
mod tray;
mod vertical;
mod view;
mod widgets;
mod window_settings;
use gpui_kit::*;
use std::borrow::Cow;
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let bytes: Option<&'static [u8]> = match path {
            "wordmark.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/branding/wordmark-dark.svg"
            )),
            "shield.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/branding/emblem.svg"
            )),
            "icons/check.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/check.svg"
            )),
            "icons/clock.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/clock.svg"
            )),
            "icons/close.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/close.svg"
            )),
            "icons/connect.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/connect.svg"
            )),
            "icons/delete.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/delete.svg"
            )),
            "icons/disconnect.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/disconnect.svg"
            )),
            "icons/download.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/download.svg"
            )),
            "icons/edit.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/edit.svg"
            )),
            "icons/ip.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/ip.svg"
            )),
            "icons/logs.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/logs.svg"
            )),
            "icons/maximize.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/maximize.svg"
            )),
            "icons/minus.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/minus.svg"
            )),
            "icons/plus.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/plus.svg"
            )),
            "icons/profiles.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/profiles.svg"
            )),
            "icons/settings.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/settings.svg"
            )),
            "icons/shield.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/shield.svg"
            )),
            "icons/upload.svg" => Some(include_bytes!(
                "../../../../fortifast-design-system/icons/ui/upload.svg"
            )),
            _ => None,
        };
        Ok(bytes.map(Cow::Borrowed))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
fn register_fonts(cx: &App) {
    let fonts = vec![
        Cow::Borrowed(include_bytes!("../assets/Rajdhani-SemiBold.ttf").as_slice()),
        Cow::Borrowed(include_bytes!("../assets/Rajdhani-Bold.ttf").as_slice()),
        Cow::Borrowed(
            include_bytes!("../assets/FantasqueSansMNerdFontMono-Regular.ttf").as_slice(),
        ),
    ];
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("Font registration failed: {error}");
    }
}
fn main_window_options(cx: &App, title: &'static str) -> WindowOptions {
    use theme::metric as m;
    let width = px(m::WINDOW_DEFAULT_WIDTH);
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(
            None,
            size(width, px(m::WINDOW_DEFAULT_HEIGHT)),
            cx,
        )),
        window_min_size: Some(size(width, px(m::WINDOW_MIN_HEIGHT))),
        window_background: WindowBackgroundAppearance::Transparent,
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        app_id: Some("FortiFast".into()),
        ..Default::default()
    }
}

fn configure_main_window(window: &Window) {
    if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
        && let raw_window_handle::RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        vertical::configure(handle.hwnd.get() as _);
    }
    configure_window_frame(window);
}

fn configure_window_frame(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as _;

    // SAFETY: The borrowed GPUI window owns the HWND. DWM reads one u32 per call.
    unsafe {
        let attributes = [
            (DWMWA_BORDER_COLOR, 0xffff_fffeu32),
            (DWMWA_WINDOW_CORNER_PREFERENCE, 1u32),
        ];
        for (attribute, value) in attributes {
            DwmSetWindowAttribute(
                hwnd,
                attribute as u32,
                (&value as *const u32).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
}

fn main() {
    let handoff = crate::elevation::is_elevated() && std::env::args().any(|arg| arg == "--connect");
    let mut instance = match instance::Instance::acquire(handoff) {
        Ok(Some(instance)) => instance,
        Ok(None) => return,
        Err(error) => {
            eprintln!("Cannot start FortiFast: {error}");
            return;
        }
    };
    let activations = match instance.activations() {
        Ok(activations) => activations,
        Err(error) => {
            eprintln!("Cannot listen for FortiFast activation: {error}");
            return;
        }
    };
    application().with_assets(Assets).run(move |cx| {
        init(cx);
        register_fonts(cx);
        let mut options = main_window_options(cx, "FortiFast");
        let max_height = cx
            .primary_display()
            .map(|display| display.bounds().size.height - px(56.))
            .unwrap_or(px(4096.))
            .max(px(theme::metric::WINDOW_MIN_HEIGHT));
        options.window_bounds = Some(WindowBounds::centered(
            None,
            size(
                px(theme::metric::WINDOW_DEFAULT_WIDTH),
                window_settings::load_height().min(max_height),
            ),
            cx,
        ));
        match open_window(options, cx, |window, cx| {
            configure_main_window(window);
            cx.new(|cx| view::FortiFast::new(window, cx))
        }) {
            Ok((window, _)) => cx
                .spawn(async move |cx| {
                    while activations.recv().await.is_ok() {
                        cx.update(|cx| {
                            let _ = window.update(cx, |_, window, _| tray::show(window));
                        });
                    }
                })
                .detach(),
            Err(error) => {
                eprintln!("Cannot open FortiFast: {error}");
                cx.quit();
            }
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
