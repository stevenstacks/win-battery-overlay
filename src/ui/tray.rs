//! Tray icon: drawing, tooltip, add and remove.

use super::theme;
use crate::model::Device;
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

const TIP_UNITS: usize = 127;
const IDLE_TIP: &str = "Battery overlay";

/// Text for the tray tooltip: the device with the lowest battery.
pub fn tooltip(devices: &[Device]) -> String {
    let lowest = devices
        .iter()
        .filter_map(|d| d.level.map(|level| (level, d)))
        .min_by_key(|(level, _)| *level);
    let Some((level, device)) = lowest else {
        return IDLE_TIP.to_string();
    };
    let suffix = format!(" {level}%");
    let room = TIP_UNITS.saturating_sub(suffix.encode_utf16().count());
    let mut name = String::new();
    let mut used = 0;
    for c in device.name.chars() {
        used += c.len_utf16();
        if used > room {
            break;
        }
        name.push(c);
    }
    name + &suffix
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    }
}

fn fill_tip(nid: &mut NOTIFYICONDATAW, tip: &str) {
    let units: Vec<u16> = tip.encode_utf16().take(TIP_UNITS).collect();
    nid.szTip = [0; 128];
    nid.szTip[..units.len()].copy_from_slice(&units);
}

pub fn add(hwnd: HWND, icon: HICON, tip: &str, callback: u32) {
    let mut nid = data(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = callback;
    nid.hIcon = icon;
    fill_tip(&mut nid, tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn set_tip(hwnd: HWND, tip: &str) {
    let mut nid = data(hwnd);
    nid.uFlags = NIF_TIP;
    fill_tip(&mut nid, tip);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(hwnd));
    }
}

/// Signed distance to a rounded rectangle. Negative means inside.
fn rounded_box(x: f32, y: f32, (l, t, r, b): (f32, f32, f32, f32), radius: f32) -> f32 {
    let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
    let (hx, hy) = ((r - l) / 2.0 - radius, (b - t) / 2.0 - radius);
    let (dx, dy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
}

/// Colour of one point of the icon, on a 32 by 32 grid. `None` is clear.
fn icon_color(x: f32, y: f32) -> Option<u32> {
    let body = (1.0, 8.0, 28.0, 24.0);
    let inner = (3.5, 10.5, 25.5, 21.5);
    let nub = (27.0, 13.0, 31.0, 19.0);
    let edge = rounded_box(x, y, body, 4.0) <= 0.0 || rounded_box(x, y, nub, 1.5) <= 0.0;
    if rounded_box(x, y, inner, 2.0) <= 0.0 {
        return Some(if x < 18.0 { theme::TRAY_FILL } else { theme::TRAY_EMPTY });
    }
    edge.then_some(theme::TRAY_EDGE)
}

/// Draws the icon in code, with a dark edge so it shows on any taskbar.
pub fn make_icon() -> Result<HICON> {
    const SAMPLES: u32 = 4;
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size as i32,
                biHeight: -(size as i32),
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (size * size) as usize);
        let step = 32.0 / size as f32;
        for py in 0..size {
            for px in 0..size {
                let (mut a, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32) * step;
                        let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32) * step;
                        if let Some(rgb) = icon_color(x, y) {
                            a += 255;
                            r += (rgb >> 16) & 0xFF;
                            g += (rgb >> 8) & 0xFF;
                            b += rgb & 0xFF;
                        }
                    }
                }
                let n = SAMPLES * SAMPLES;
                // Premultiplied: each colour is scaled by its coverage.
                pixels[(py * size + px) as usize] =
                    ((a / n) << 24) | ((r / n) << 16) | ((g / n) << 8) | (b / n);
            }
        }
        // Rows are 16-bit aligned. Zero means: use the alpha of the color bitmap.
        let empty = vec![0u16; (size.div_ceil(16) * size) as usize];
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, Some(empty.as_ptr().cast()));
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&icon_info);
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Kind, Link};

    fn device(name: &str, level: Option<u8>) -> Device {
        Device {
            id: name.into(),
            name: name.into(),
            kind: Kind::Mouse,
            link: Link::Dongle,
            level,
            charging: None,
            stale: false,
        }
    }

    #[test]
    fn shows_the_lowest_device() {
        let list = [device("Pad", Some(80)), device("Mouse", Some(40)), device("Keys", None)];
        assert_eq!(tooltip(&list), "Mouse 40%");
    }

    #[test]
    fn idle_text_without_levels() {
        assert_eq!(tooltip(&[]), IDLE_TIP);
        assert_eq!(tooltip(&[device("Keys", None)]), IDLE_TIP);
    }

    #[test]
    fn long_names_fit_in_127_units() {
        for name in ["x".repeat(300), "\u{1F3AE}".repeat(200), "é".repeat(126)] {
            let tip = tooltip(&[device(&name, Some(7))]);
            assert!(tip.encode_utf16().count() <= 127);
            assert!(tip.ends_with(" 7%"));
        }
    }
}
