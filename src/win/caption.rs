// Leave frame geometry, hit testing, system menu and all buttons to USER32.
// Only repaint the caption background, icon and title inside the native frame.
use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::*,
    UI::{Accessibility::*, HiDpi::*},
};

thread_local! {
    static ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub unsafe fn configure(h: HWND) {
    let mut hc: HIGHCONTRASTW = zeroed();
    hc.cbSize = size_of::<HIGHCONTRASTW>() as u32;
    let enabled = SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        hc.cbSize,
        (&mut hc as *mut HIGHCONTRASTW).cast(),
        0,
    ) != 0
        && hc.dwFlags & HCF_HIGHCONTRASTON == 0;
    if ENABLED.replace(enabled) != enabled {
        let policy = if enabled {
            DWMNCRP_DISABLED
        } else {
            DWMNCRP_USEWINDOWSTYLE
        };
        DwmSetWindowAttribute(
            h,
            DWMWA_NCRENDERING_POLICY as u32,
            (&policy as *const i32).cast(),
            4,
        );
        RedrawWindow(h, null(), 0, RDW_INVALIDATE | RDW_FRAME);
    }
}

pub unsafe fn paint(h: HWND, print: Option<HDC>) {
    if !ENABLED.get() || IsIconic(h) != 0 || (print.is_none() && IsWindowVisible(h) == 0) {
        return;
    }
    let mut info: TITLEBARINFOEX = zeroed();
    info.cbSize = size_of::<TITLEBARINFOEX>() as u32;
    SendMessageW(
        h,
        WM_GETTITLEBARINFOEX,
        0,
        (&mut info as *mut TITLEBARINFOEX) as isize,
    );
    let mut win: RECT = zeroed();
    let mut origin: POINT = zeroed();
    if GetWindowRect(h, &mut win) == 0 || ClientToScreen(h, &mut origin) == 0 {
        return;
    }
    let mut r = info.rcTitleBar;
    r.left = origin.x;
    r.right = win.right - (origin.x - win.left);
    r.bottom = r.bottom.min(origin.y);
    if r.top < win.top || r.bottom <= r.top || info.rgrect[5].right <= r.left {
        return;
    }
    OffsetRect(&mut r, -win.left, -win.top);
    let dc = print.unwrap_or_else(|| GetWindowDC(h));
    if dc == 0 {
        return;
    }
    let saved = SaveDC(dc);
    if saved != 0 {
        let mut end = r.right;
        for button in &info.rgrect[2..] {
            if button.right > button.left && button.left > origin.x {
                end = end.min(button.left - win.left);
                ExcludeClipRect(
                    dc,
                    button.left - win.left,
                    button.top - win.top,
                    button.right - win.left,
                    button.bottom - win.top,
                );
            }
        }
        let vertices = [
            TRIVERTEX {
                x: r.left,
                y: r.top,
                Red: 0xff00,
                Green: 0xe100,
                Blue: 0xb300,
                Alpha: 0,
            },
            TRIVERTEX {
                x: r.right,
                y: r.bottom,
                Red: 0xff00,
                Green: 0x8300,
                Blue: 0x2800,
                Alpha: 0,
            },
        ];
        let fill = GRADIENT_RECT {
            UpperLeft: 0,
            LowerRight: 1,
        };
        if GdiGradientFill(
            dc,
            vertices.as_ptr(),
            2,
            (&fill as *const GRADIENT_RECT).cast(),
            1,
            GRADIENT_FILL_RECT_H,
        ) != 0
        {
            let dpi = GetDpiForWindow(h);
            let size = GetSystemMetricsForDpi(SM_CYSMICON, dpi).min(r.bottom - r.top);
            let pad = ((r.bottom - r.top - size) / 2).max(1);
            DrawIconEx(
                dc,
                r.left + pad,
                r.top + pad,
                GetClassLongPtrW(h, GCLP_HICON) as HICON,
                size,
                size,
                0,
                0,
                DI_NORMAL,
            );
            let mut metrics: NONCLIENTMETRICSW = zeroed();
            metrics.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
            let font = if SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS,
                metrics.cbSize,
                (&mut metrics as *mut NONCLIENTMETRICSW).cast(),
                0,
                dpi,
            ) != 0
            {
                CreateFontIndirectW(&metrics.lfCaptionFont)
            } else {
                0
            };
            let old = if font != 0 { SelectObject(dc, font) } else { 0 };
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x0e2138);
            let mut title = [0u16; 128];
            let n = GetWindowTextW(h, title.as_mut_ptr(), title.len() as i32);
            r.left += size + pad * 2;
            r.right = end - pad;
            DrawTextW(
                dc,
                title.as_ptr(),
                n,
                &mut r,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if font != 0 {
                SelectObject(dc, old);
                DeleteObject(font);
            }
        }
        RestoreDC(dc, saved);
    }
    if print.is_none() {
        ReleaseDC(h, dc);
    }
}
