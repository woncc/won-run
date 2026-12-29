use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::*,
    UI::{HiDpi::*, Input::Ime::*},
};

pub struct Input {
    layout: isize,
    open: Option<i32>,
    conversion: Option<(u32, u32)>,
}
impl App {
    pub(super) unsafe fn english(&mut self, enable: bool) {
        let edit = self.ctrl(10);
        if enable {
            if edit == 0 || self.input.is_some() || !self.c.on("EnglishOnShow") {
                return;
            }
            let mut saved = Input {
                layout: GetKeyboardLayout(0),
                open: None,
                conversion: None,
            };
            let ctx = ImmGetContext(edit);
            if ctx != 0 {
                saved.open = Some(ImmGetOpenStatus(ctx));
                let (mut mode, mut sentence) = (0, 0);
                if ImmGetConversionStatus(ctx, &mut mode, &mut sentence) != 0 {
                    saved.conversion = Some((mode, sentence));
                    ImmSetConversionStatus(
                        ctx,
                        mode & !(IME_CMODE_NATIVE | IME_CMODE_FULLSHAPE),
                        sentence,
                    );
                }
                ImmSetOpenStatus(ctx, 0);
                ImmReleaseContext(edit, ctx);
            }
            let mut layouts = [0; 64];
            GetKeyboardLayoutList(64, layouts.as_mut_ptr());
            if let Some(layout) = layouts.into_iter().find(|v| v & 1023 == 9) {
                ActivateKeyboardLayout(layout, 0);
            }
            self.input = Some(saved)
        } else if let Some(saved) = self.input.take() {
            ActivateKeyboardLayout(saved.layout, 0);
            let ctx = ImmGetContext(edit);
            if ctx != 0 {
                if let Some(open) = saved.open {
                    ImmSetOpenStatus(ctx, open);
                }
                if let Some((mode, sentence)) = saved.conversion {
                    ImmSetConversionStatus(ctx, mode, sentence);
                }
                ImmReleaseContext(edit, ctx);
            }
        }
    }
    pub(super) unsafe fn appearance(&self, dark: bool) {
        let v = dark as u32;
        DwmSetWindowAttribute(self.h, 20, (&v as *const u32).cast(), 4);
        let opacity = self.c.num("Opacity").clamp(60, 100);
        let style = GetWindowLongW(self.h, GWL_EXSTYLE) as u32;
        if opacity < 100 {
            SetWindowLongW(self.h, GWL_EXSTYLE, (style | WS_EX_LAYERED) as i32);
            SetLayeredWindowAttributes(self.h, 0, (opacity * 255 / 100) as u8, LWA_ALPHA);
        } else if style & WS_EX_LAYERED != 0 {
            SetWindowLongW(self.h, GWL_EXSTYLE, (style & !WS_EX_LAYERED) as i32);
        }
    }
    pub(super) unsafe fn fit(&mut self, follow: bool, suggested: Option<RECT>) {
        if IsIconic(self.h) != 0 {
            return;
        }
        let mut r: RECT = zeroed();
        GetWindowRect(self.h, &mut r);
        if let Some(rect) = suggested {
            r = rect
        }
        let cursor = follow && self.c.on("FollowMonitor") && !self.c.on("SaveWinPos");
        let mon = if cursor {
            let mut pt = zeroed();
            GetCursorPos(&mut pt);
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST)
        };
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut info) == 0 {
            return;
        }
        let area = info.rcWork;
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let mut dpi = GetDpiForWindow(self.h).max(96);
        let mut dy = dpi;
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
        let (width, height) = self.dim;
        let frame = 56.max(56 * dpi as i32 / 96);
        let scale = (dpi as i32)
            .min(aw * 96 / width)
            .min((ah - frame) * 96 / (height - 56))
            .max(48);
        let changed = draw::scale(scale);
        let (w, h) = (
            draw::px(width).min(aw),
            (draw::px(height - 56) + frame).min(ah),
        );
        let (x, y) = if cursor {
            (area.left + (aw - w) / 2, area.top + (ah - h) / 2)
        } else {
            (
                r.left.clamp(area.left, area.right - w),
                r.top.clamp(area.top, area.bottom - h),
            )
        };
        if r.right - r.left != w
            || r.bottom - r.top != h
            || r.left != x
            || r.top != y
            || suggested.is_some()
        {
            SetWindowPos(self.h, 0, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
        if changed {
            let old = std::mem::take(&mut self.font);
            self.style();
            for (&child, &(x, y, cw, ch)) in self.controls.iter().zip(&self.layout) {
                MoveWindow(
                    child,
                    draw::px(x),
                    draw::px(y),
                    draw::px(cw),
                    draw::px(ch),
                    1,
                );
                SendMessageW(child, WM_SETFONT, self.font as usize, 1);
            }
            if old != 0 {
                DeleteObject(old);
            }
            if self.ctrl(10) != 0 {
                let list = self.ctrl(11);
                if draw::adaptive() {
                    for (i, item) in self.hits.iter().enumerate() {
                        SendMessageW(list, LB_SETITEMHEIGHT, i, draw::item_height(item) as isize);
                    }
                } else {
                    SendMessageW(list, LB_SETITEMHEIGHT, 0, draw::row() as isize);
                }
                draw::setup(self.ctrl(10), draw::px(width - 45), draw::px(height - 192));
            }
        }
        if self.c.on("RoundCorners") {
            let d = draw::px(22);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
            if region != 0 && SetWindowRgn(self.h, region, 1) == 0 {
                DeleteObject(region);
            }
        } else {
            SetWindowRgn(self.h, 0, 1);
        }
    }
}
