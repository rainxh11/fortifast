// Local GDI QR capture adapted from the user-owned OtpApp; pixels never leave this process.
use anyhow::{Context, Result, ensure};
use gpui_kit::{Pixels, Window};
use image::GrayImage;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{mem::size_of, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen,
        CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush,
        GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
    },
    UI::WindowsAndMessaging::{
        GetClientRect, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    },
};

pub struct Region {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

pub fn marked_region(window: &Window, header: Pixels, border: Pixels) -> Result<Region> {
    let Ok(RawWindowHandle::Win32(handle)) =
        HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        anyhow::bail!("Could not locate the scan frame.");
    };
    let handle = handle.hwnd.get() as _;
    let mut client = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: The borrowed window owns the HWND, and both outputs are writable.
    ensure!(
        unsafe {
            GetClientRect(handle, &mut client) != 0 && ClientToScreen(handle, &mut origin) != 0
        },
        "Could not locate the scan frame."
    );
    let border = (border.as_f32() * window.scale_factor()).ceil() as i32;
    let header = (header.as_f32() * window.scale_factor()).ceil() as i32;
    // SAFETY: These indices query the current virtual desktop rectangle.
    let desktop = unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        RECT {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    };
    let left = (origin.x + border).max(desktop.left);
    let top = (origin.y + header + border).max(desktop.top);
    let right = (origin.x + client.right - border).min(desktop.right);
    let bottom = (origin.y + client.bottom - border).min(desktop.bottom);
    let width = right - left;
    let height = bottom - top;
    ensure!(
        width > 0 && height > 0 && i64::from(width) * i64::from(height) <= 48_000_000,
        "Keep the scan frame on screen or open a QR image instead."
    );
    Ok(Region {
        x: left,
        y: top,
        width,
        height,
    })
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: This wrapper owns the desktop DC from GetDC.
        unsafe {
            ReleaseDC(null_mut(), self.0);
        }
    }
}

struct MemoryDc(HDC);
impl Drop for MemoryDc {
    fn drop(&mut self) {
        // SAFETY: This wrapper owns a DC from CreateCompatibleDC.
        unsafe {
            DeleteDC(self.0);
        }
    }
}

struct SelectedDib {
    dc: HDC,
    original: HGDIOBJ,
    dib: HBITMAP,
}
impl Drop for SelectedDib {
    fn drop(&mut self) {
        // SAFETY: The DC outlives this guard. Restore its original object before deleting our DIB.
        unsafe {
            if !self.original.is_null() {
                SelectObject(self.dc, self.original);
            }
            DeleteObject(self.dib);
        }
    }
}

pub fn capture(region: Region) -> Result<GrayImage> {
    let Region {
        x,
        y,
        width,
        height,
    } = region;
    // SAFETY: GDI calls use DC/bitmap handles created in this scope. The DIB allocation
    // stays live while the byte slice is read. Pixels are decoded locally in memory.
    unsafe {
        let screen = GetDC(null_mut());
        ensure!(!screen.is_null(), "Could not access the desktop.");
        let screen = ScreenDc(screen);
        let memory = CreateCompatibleDC(screen.0);
        ensure!(!memory.is_null(), "Could not create the screen capture.");
        let memory = MemoryDc(memory);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = null_mut();
        let dib = CreateDIBSection(memory.0, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
        ensure!(!dib.is_null(), "Could not allocate the screen capture.");
        let dib = SelectedDib {
            dc: memory.0,
            original: SelectObject(memory.0, dib),
            dib,
        };
        ensure!(
            !pixels.is_null() && !dib.original.is_null(),
            "Could not prepare the screen capture."
        );
        ensure!(
            BitBlt(
                memory.0,
                0,
                0,
                width,
                height,
                screen.0,
                x,
                y,
                SRCCOPY | CAPTUREBLT
            ) != 0
                && GdiFlush() != 0,
            "Could not capture the screen."
        );
        let pixels =
            std::slice::from_raw_parts(pixels.cast::<u8>(), width as usize * height as usize * 4);
        let grayscale = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                ((u32::from(p[0]) * 29 + u32::from(p[1]) * 150 + u32::from(p[2]) * 77) >> 8) as u8
            })
            .collect();
        GrayImage::from_raw(width as u32, height as u32, grayscale)
            .context("Could not decode screen pixels.")
    }
}
