// Adapted from the user-owned OtpApp vertical window behavior.
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            DeleteMenu, GWL_STYLE, GetSystemMenu, GetWindowLongPtrW, HTBOTTOM, HTBOTTOMLEFT,
            HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
            MF_BYCOMMAND, MINMAXINFO, SC_MAXIMIZE, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE,
            SWP_NOZORDER, SendMessageW, SetWindowLongPtrW, SetWindowPos, WINDOWPOS,
            WM_GETMINMAXINFO, WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_SYSCOMMAND,
            WM_WINDOWPOSCHANGING, WS_MAXIMIZEBOX,
        },
    },
};

pub(super) fn configure(hwnd: HWND) {
    // SAFETY: Called on the UI thread for the live main window. The subclass owns no data.
    unsafe {
        if SetWindowSubclass(hwnd, Some(vertical_window), 0, 0) == 0 {
            eprintln!("Could not configure FortiFast's vertical window resizing.");
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_MAXIMIZEBOX) as isize);
        let menu = GetSystemMenu(hwnd, 0);
        if !menu.is_null() {
            DeleteMenu(menu, SC_MAXIMIZE, MF_BYCOMMAND);
        }
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

unsafe extern "system" fn vertical_window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    subclass: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: Windows supplies the active subclass context and message-specific pointers.
    // The nested query is synchronous and uses a stack-owned MINMAXINFO.
    unsafe {
        match message {
            WM_GETMINMAXINFO => {
                DefSubclassProc(hwnd, message, wparam, lparam);
                let info = &mut *(lparam as *mut MINMAXINFO);
                // GPUI computes the minimum width, including the frame at the current DPI.
                info.ptMaxTrackSize.x = info.ptMinTrackSize.x;
                return 0;
            }
            WM_WINDOWPOSCHANGING => {
                let position = &mut *(lparam as *mut WINDOWPOS);
                if position.flags & SWP_NOSIZE == 0 {
                    let mut limits = MINMAXINFO::default();
                    SendMessageW(
                        hwnd,
                        WM_GETMINMAXINFO,
                        0,
                        (&mut limits as *mut MINMAXINFO) as LPARAM,
                    );
                    position.cx = limits.ptMinTrackSize.x;
                }
            }
            WM_NCHITTEST => {
                let hit = DefSubclassProc(hwnd, message, wparam, lparam);
                return match hit as u32 {
                    HTLEFT | HTRIGHT => HTCLIENT as LRESULT,
                    HTTOPLEFT | HTTOPRIGHT => HTTOP as LRESULT,
                    HTBOTTOMLEFT | HTBOTTOMRIGHT => HTBOTTOM as LRESULT,
                    _ => hit,
                };
            }
            WM_SYSCOMMAND if matches!(wparam as u32 & 0xfff0, SC_MAXIMIZE) => {
                return 0;
            }
            WM_NCLBUTTONDBLCLK if wparam as u32 == HTCAPTION => return 0,
            WM_NCDESTROY => {
                RemoveWindowSubclass(hwnd, Some(vertical_window), subclass);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }
}
