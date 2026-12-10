//! Native DirectX rendering acceptance, with synthetic profiles and no network access.
use super::*;
use anyhow::{Result, ensure};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn preview_profiles() -> Vec<SavedProfile> {
    [
        ("Work VPN", "vpn.example.com"),
        ("Office VPN", "office.example.com"),
        ("Remote Access", "remote.example.com"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (name, gateway))| SavedProfile {
        id: index as u64 + 1,
        profile: ManualProfile {
            name: name.into(),
            gateway: gateway.into(),
            username: "demo-user".into(),
            preshared_key: "demo-psk".into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .collect()
}

fn preview_connected(app: &mut FortiFast) {
    app.active = Some(1);
    app.connected = true;
    app.status = "Connected".into();
    app.address = "10.10.50.12".into();
    app.sent = 24_800_000;
    app.received = 128_400_000;
    app.elapsed = Duration::from_secs(5_076);
}

#[::core::prelude::v1::test]
#[ignore = "opens a synthetic profile fixture for Windows Computer Use"]
fn computer_use_preview() {
    application().with_assets(crate::Assets).run(|cx| {
        init(cx);
        crate::register_fonts(cx);
        let tray_preview = std::env::var_os("FORTIFAST_VISUAL_TRAY").is_some();
        let (handle, app) = open_window(
            crate::main_window_options(cx, "FortiFast visual fixture"),
            cx,
            |window, cx| {
                crate::configure_main_window(window);
                cx.new(|cx| {
                    let mut app = FortiFast::with_store(
                        window,
                        cx,
                        Ok(Store {
                            profiles: preview_profiles(),
                        }),
                        tray_preview,
                    );
                    app.store_ok = false;
                    if !tray_preview {
                        preview_connected(&mut app);
                    }
                    for number in 1..=30 {
                        app.log(
                            Level::Debug,
                            format!("Sample DNS entry {number} · vpn.example.test"),
                        );
                    }
                    app
                })
            },
        )
        .unwrap();
        cx.activate(true);
        cx.spawn(async move |cx| {
            if tray_preview {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                cx.update(|cx| {
                    app.read_with(cx, |app, _| {
                        app.tray.as_ref().unwrap().test_context_click().unwrap();
                    })
                });
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(360);
            while std::time::Instant::now() < deadline
                && !cx.update(|cx| app.read_with(cx, |app, _| app.quitting))
            {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                cx.quit();
            });
        })
        .detach();
    });
}

#[::core::prelude::v1::test]
#[ignore = "opens native DirectX windows and writes PNG evidence"]
fn native_screens_and_vertical_window() {
    let output = std::path::PathBuf::from(
        std::env::var_os("FORTIFAST_VISUAL_OUTPUT").expect("set FORTIFAST_VISUAL_OUTPUT"),
    );
    std::fs::create_dir_all(&output).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    application().with_assets(crate::Assets).run(move|cx| {
        init(cx);crate::register_fonts(cx);
        let profiles = preview_profiles();
        let (handle,app)=open_window(crate::main_window_options(cx, "FortiFast visual verification"),cx,move|window,cx| {
            crate::configure_main_window(window);
            cx.new(|cx|FortiFast::with_store(window,cx,Ok(Store{profiles}),false))
        }).unwrap();
        cx.spawn(async move|cx| {
            let result:Result<()> = async {
                for (page,name) in [(Page::Vpn,"vpn"),(Page::Vpn,"vpn-connected"),(Page::Profiles,"profiles"),(Page::Logs,"logs"),(Page::Settings,"settings"),(Page::Editor,"editor"),(Page::Editor,"import")] {
                    cx.update(|cx|handle.update(cx,|_,w,cx|app.update(cx,|app,cx| {
                        if page==Page::Editor {app.edit(Some(0),w,cx);app.import_mode=name=="import";}
                        if name=="vpn-connected" {preview_connected(app);}
                        else {app.active=None;app.connected=false;}
                        app.page=page;app.opacity=1.;app.next_page=None;
                        if page==Page::Logs {
                            app.log(Level::Info,"Synthetic connection established; no live VPN in this rendering test.");
                            app.log(Level::Debug,"Request TCP → 192.0.2.20:443");
                            app.log(Level::Warn,"Synthetic retry in 500 ms");
                            app.log(Level::Error,"Synthetic gateway unreachable");
                            for i in 0..60 {app.log(Level::Debug,format!("Synthetic DNS request test-{i}.example.test → 192.0.2.53:53"));}
                        }
                        cx.notify();
                    })))?;
                    cx.background_executor().timer(Duration::from_millis(200)).await;
                    let image=cx.update(|cx|handle.update(cx,|_,w,cx| {
                        w.refresh();
                        w.draw(cx).clear(cx);
                        w.render_to_image()
                    }))??;
                    ensure!(image.width()>=780 && image.height()>=306,"Native viewport too small");
                    ensure!(image.pixels().any(|p|p.0[..3]==[0,217,252]),"Missing primary cyan");
                    ensure!(image.pixels().any(|p|p.0[..3]==[9,19,30]),"Missing dark foundation");
                    image.save(output.join(format!("{name}.png")))?;
                    if matches!(page, Page::Editor | Page::Logs) {
                        cx.update(|cx|app.read_with(cx,|app,_| {
                            let h=if page==Page::Logs{&app.log_scroll}else{&app.scroll};
                            ensure!(h.max_offset().y>px(0.),"Overflow did not create a scroll range");
                            h.set_offset(point(px(0.),-px(500.)));Ok(())
                        }))?;
                        let image=cx.update(|cx|handle.update(cx,|_,w,cx|{w.draw(cx).clear(cx);w.render_to_image()}))??;
                        image.save(output.join(format!("{name}-scrolled.png")))?;
                    }
                }
                crate::tray::verify_layout(cx, &output).await?;
                // Real screen-pixel capture of a synthetic QR fixture, decoded locally.
                let mut encoded=std::io::Cursor::new(Vec::new());
                image::DynamicImage::ImageLuma8(crate::qr::tests::fixture()).write_to(&mut encoded,image::ImageFormat::Png)?;
                let qr_image=std::sync::Arc::new(Image::from_bytes(ImageFormat::Png,encoded.into_inner()));
                let fixture: AnyWindowHandle=cx.update(|cx|cx.open_window(WindowOptions {
                    window_bounds:Some(WindowBounds::centered(None,size(px(380.),px(380.)),cx)),titlebar:None,..Default::default()
                }, move |window,cx| {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{HWND_TOPMOST, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos};
                    if let Ok(handle) = HasWindowHandle::window_handle(window)
                        && let RawWindowHandle::Win32(handle) = handle.as_raw()
                    {
                        // SAFETY: The fixture owns this live HWND. Only its z-order changes.
                        unsafe { SetWindowPos(handle.hwnd.get() as _, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE); }
                    }
                    cx.new(|_|QrFixture(qr_image))
                }))?.into();
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let region=cx.update(|cx|fixture.update(cx,|_,w,cx|{w.draw(cx).clear(cx);crate::screen::marked_region(w,px(0.),px(0.))}))??;
                let decoded=cx.background_executor().spawn(async move{crate::screen::capture(region).and_then(crate::qr::pixels)}).await?;
                ensure!(decoded==crate::qr::tests::URI,"Screen QR capture did not decode the fixture");
                cx.update(|cx|fixture.update(cx,|_,w,_|w.remove_window()))?;
                cx.update(|cx|handle.update(cx,|_,window,_|native_window_checks(window)))??;
                // Exercise in/out transitions and sample their actual targets without changing network state.
                cx.update(|cx|handle.update(cx,|_,w,cx|app.update(cx,|app,cx|app.go(Page::Vpn,w,cx))))?;
                cx.background_executor().timer(Duration::from_millis(220)).await;
                cx.update(|cx|app.read_with(cx,|app,_|{ensure!(app.page==Page::Vpn && app.opacity==1.,"Page transition did not finish");Ok(())}))?;
                Ok(())
            }.await;
            if let Err(e)=&result {eprintln!("Native verification failed: {e:#}");}
            let _=tx.send(result);
            cx.update(|cx|{for h in cx.windows(){let _=h.update(cx,|_,w,_|w.remove_window());}cx.quit();});
        }).detach();
    });
    rx.recv().unwrap().unwrap();
}
fn native_window_checks(window: &Window) -> Result<()> {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::WindowsAndMessaging::*,
    };
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window)
        .map_err(|_| anyhow::anyhow!("Missing native window handle"))?
        .as_raw()
    else {
        anyhow::bail!("Not a Win32 window");
    };
    let hwnd = h.hwnd.get() as _;
    let mut rect = RECT::default();
    let mut origin = POINT::default();
    let mut limits = MINMAXINFO::default();
    // SAFETY: Queries and messages target the live test window; output pointers are stack-owned.
    unsafe {
        ensure!(GetWindowRect(hwnd, &mut rect) != 0 && ClientToScreen(hwnd, &mut origin) != 0);
        SendMessageW(
            hwnd,
            WM_GETMINMAXINFO,
            0,
            (&mut limits as *mut MINMAXINFO) as isize,
        );
        ensure!(
            limits.ptMinTrackSize.x == limits.ptMaxTrackSize.x,
            "Window width is resizable"
        );
        ensure!(
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_MAXIMIZEBOX == 0,
            "Maximize style remains enabled"
        );
        let hit = |x: i32, y: i32| {
            SendMessageW(
                hwnd,
                WM_NCHITTEST,
                0,
                ((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize,
            ) as u32
        };
        ensure!(
            hit(rect.left + 1, (rect.top + rect.bottom) / 2) == HTCLIENT,
            "Left edge still resizes"
        );
        ensure!(
            hit(rect.right - 1, (rect.top + rect.bottom) / 2) == HTCLIENT,
            "Right edge still resizes"
        );
        ensure!(
            hit((rect.left + rect.right) / 2, rect.bottom - 1) == HTBOTTOM,
            "Bottom edge does not resize vertically"
        );
        SendMessageW(hwnd, WM_SYSCOMMAND, SC_MAXIMIZE as usize, 0);
        ensure!(
            IsZoomed(hwnd) == 0,
            "Native maximize command remains enabled"
        );
        ensure!(
            (origin.y - rect.top) as f32 / window.scale_factor() <= 12.,
            "Native caption is visible above custom titlebar"
        );
    }
    Ok(())
}

struct QrFixture(std::sync::Arc<Image>);
impl Render for QrFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .flex()
            .items_center()
            .justify_center()
            .child(img(self.0.clone()).size(px(340.)))
    }
}

#[::core::prelude::v1::test]
#[ignore = "requires elevation and the explicitly configured live VPN; disconnects after HTTPS checks"]
fn live_desktop_connection() {
    use std::net::{SocketAddr, ToSocketAddrs};
    fortifast_core::network::require_admin().expect("Run this opt-in test elevated");
    let root = std::path::PathBuf::from(
        std::env::var_os("FORTIFAST_LIVE_ROOT").expect("set FORTIFAST_LIVE_ROOT"),
    );
    let output = root.join("analysis/desktop-screens");
    std::fs::create_dir_all(&output).unwrap();
    let credentials = Credentials::load(&root.join("config.toml")).unwrap();
    let imported = Profile::load(
        &std::path::PathBuf::from(
            std::env::var_os("FORTIFAST_TEST_CONFIG").expect("set FORTIFAST_TEST_CONFIG"),
        ),
        &credentials.config_password,
        None,
    )
    .unwrap();
    let saved = SavedProfile {
        id: 42,
        profile: ManualProfile::from_import(&imported),
        password: credentials.vpn_password.clone(),
        otp_uri: credentials.otp_uri.clone(),
        auto_retry: false,
        ..Default::default()
    };
    let hosts = std::env::var("FORTIFAST_TEST_TARGETS")
        .expect("set comma-separated FORTIFAST_TEST_TARGETS");
    let targets = hosts
        .split(',')
        .map(str::trim)
        .map(|host| {
            let ip = (host, 443)
                .to_socket_addrs()
                .unwrap()
                .find_map(|a| {
                    if let SocketAddr::V4(a) = a {
                        Some(*a.ip())
                    } else {
                        None
                    }
                })
                .unwrap();
            (host.to_owned(), ip)
        })
        .collect::<Vec<_>>();
    let snapshot = || {
        fortifast_core::network::powershell("Get-NetRoute -AddressFamily IPv4 | Select-Object DestinationPrefix,InterfaceIndex,NextHop,RouteMetric | Sort-Object DestinationPrefix,InterfaceIndex,NextHop,RouteMetric | ConvertTo-Csv -NoTypeInformation").unwrap()
    };
    let before = snapshot();
    let (tx, rx) = std::sync::mpsc::channel();
    application().with_assets(crate::Assets).run(move |cx| {
        init(cx);
        crate::register_fonts(cx);
        let (handle, app) = open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(780.), px(480.)), cx)),
                window_min_size: Some(size(px(780.), px(330.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("FortiFast live verification".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            cx,
            move |w, cx| {
                cx.new(|cx| {
                    FortiFast::with_store(
                        w,
                        cx,
                        Ok(Store {
                            profiles: vec![saved],
                        }),
                        false,
                    )
                })
            },
        )
        .unwrap();
        let dll = root.join("dist/wintun.dll");
        // The test executable lives in target/debug/deps; place the pinned DLL beside it for the ordinary UI path.
        std::fs::copy(
            dll,
            std::env::current_exe()
                .unwrap()
                .parent()
                .unwrap()
                .join("wintun.dll"),
        )
        .unwrap();
        cx.spawn(async move |cx| {
            let result: Result<()> = async {
                cx.update(|cx| {
                    handle.update(cx, |_, w, cx| {
                        app.update(cx, |a, cx| a.connect(0, None, w, cx))
                    })
                })?;
                let deadline = std::time::Instant::now() + Duration::from_secs(55);
                loop {
                    let connected = cx.update(|cx| app.read_with(cx, |a, _| a.connected));
                    if connected {
                        break;
                    }
                    ensure!(
                        std::time::Instant::now() < deadline,
                        "Desktop did not establish the live VPN"
                    );
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                }
                cx.update(|cx| {
                    handle.update(cx, |_, w, cx| {
                        w.draw(cx).clear(cx);
                        w.render_to_image()
                    })
                })??
                .save(output.join("vpn-live.png"))?;
                let requests = cx
                    .background_executor()
                    .spawn(async move {
                        use std::os::windows::process::CommandExt;
                        for (host, ip) in targets {
                            let response = std::process::Command::new("curl.exe")
                                .args([
                                    "--silent",
                                    "--show-error",
                                    "--location",
                                    "--noproxy",
                                    "*",
                                    "--max-time",
                                    "12",
                                    "--resolve",
                                    &format!("{host}:443:{ip}"),
                                    "--output",
                                    "NUL",
                                    "--write-out",
                                    "%{http_code}",
                                    &format!("https://{host}/"),
                                ])
                                .creation_flags(0x08000000)
                                .output()?;
                            ensure!(
                                response.status.success() && response.stdout == b"200",
                                "Live desktop HTTPS check failed for {host}"
                            );
                            println!("Desktop HTTPS: {host} HTTP 200");
                        }
                        Ok::<_, anyhow::Error>(())
                    })
                    .await;
                requests?;
                cx.background_executor().timer(Duration::from_secs(1)).await;
                cx.update(|cx| {
                    app.read_with(cx, |a, _| {
                        ensure!(
                            a.connected && !a.address.is_empty() && a.sent > 0 && a.received > 0,
                            "Desktop did not expose live tunnel statistics"
                        );
                        Ok(())
                    })
                })?;
                Ok(())
            }
            .await;
            cx.update(|cx| app.update(cx, |a, cx| a.disconnect(cx)));
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            while cx.update(|cx| app.read_with(cx, |a, _| a.active.is_some()))
                && std::time::Instant::now() < deadline
            {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let clean = cx.update(|cx| app.read_with(cx, |a, _| a.active.is_none()));
            let result = result.and_then(|_| {
                ensure!(clean, "Desktop did not complete disconnect");
                Ok(())
            });
            let _ = tx.send(result);
            cx.update(|cx| {
                for h in cx.windows() {
                    let _ = h.update(cx, |_, w, _| w.remove_window());
                }
                cx.quit();
            });
        })
        .detach();
    });
    rx.recv().unwrap().unwrap();
    assert_eq!(
        before,
        snapshot(),
        "Live desktop test changed IPv4 routes after disconnect"
    );
    let residue=fortifast_core::network::powershell("$a=@(Get-NetAdapter | Where-Object Name -Like 'FH-*'); $f=@(Get-NetFirewallRule -Name 'FHV-IPv6-*' -PolicyStore ActiveStore -ErrorAction SilentlyContinue); if ($a.Count -or $f.Count) {throw 'Temporary networking objects remain'}; 'clean'").unwrap();
    assert_eq!(residue, "clean");
    println!("Desktop disconnect restored routes, removed Wintun and temporary firewall rules.");
}
