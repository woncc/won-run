use super::*;
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
thread_local! {
static GDIP:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};
static DPI:std::cell::Cell<i32>=const{std::cell::Cell::new(96)};
static SKIN:RefCell<Ini>=RefCell::new(Ini::default());
static PATHS:RefCell<Vec<String>>=RefCell::new(vec![]);
static ICONS:RefCell<std::collections::HashMap<String,icons::Entry>>=RefCell::new(Default::default());
}
pub fn px(n: i32) -> i32 {
    (n * DPI.get() + 48) / 96
}
pub fn scale(n: i32) -> bool {
    DPI.replace(n) != n
}
pub const PATH_HEIGHT: i32 = 54;
pub fn adaptive() -> bool {
    SKIN.with_borrow(|s| {
        s.at("skinvalues", "resultlayout")
            .eq_ignore_ascii_case("auto")
    })
}
pub fn path_row(item: &Item) -> bool {
    item.from_everything && !item.path.starts_with("https://") && !item.path.starts_with("http://")
}
pub fn item_height(item: &Item) -> i32 {
    if path_row(item) {
        px(PATH_HEIGHT)
    } else {
        row()
    }
}
pub fn row() -> i32 {
    px(number("listrowheight", 34).clamp(22, 90))
}
pub fn skin(c: Ini) {
    SKIN.replace(c);
}
pub fn paths(a: &[Item]) {
    PATHS.replace(a.iter().map(|x| x.path.clone()).collect());
}
pub unsafe fn release() {
    DECOR.replace(Decor::default());
    clear_icons()
}
pub unsafe fn invalidate_icons(paths: &[std::path::PathBuf]) {
    ICONS.with_borrow_mut(|icons| {
        icons.retain(|key, _| {
            !paths
                .iter()
                .any(|p| Path::new(prefix(key).0).starts_with(p))
        })
    })
}
pub unsafe fn clear_icons() {
    ICONS.with_borrow_mut(|icons| icons.clear())
}
pub fn number(k: &str, d: i32) -> i32 {
    SKIN.with_borrow(|s| s.at("skinvalues", k).parse().unwrap_or(d))
}
pub fn color(k: &str, d: u32) -> u32 {
    SKIN.with_borrow(|s| {
        u32::from_str_radix(s.at("skinvalues", k).trim_start_matches('#'), 16)
            .map(|v| v.swap_bytes() >> 8)
            .unwrap_or(d)
    })
}
pub unsafe fn measure(b: isize) -> isize {
    let m = &mut *(b as *mut MEASUREITEMSTRUCT);
    m.itemHeight = row() as u32;
    1
}
pub unsafe fn draw(b: isize) -> isize {
    let d = &*(b as *const DRAWITEMSTRUCT);
    if d.itemID == u32::MAX {
        return 1;
    }
    let (fg, bg, _) = THEME.get();
    let on = d.itemState & ODS_SELECTED != 0;
    let mut r = d.rcItem;
    let brush = CreateSolidBrush(if on {
        color(
            "listfocusbgcolor",
            if bg < 0x888888 { 0x27394d } else { 0xdfeeff },
        )
    } else {
        bg
    });
    let pattern = DECOR.with_borrow(|x| x.list);
    FillRect(d.hDC, &r, if !on && pattern != 0 { pattern } else { brush });
    DeleteObject(brush);
    if on {
        let accent = CreateSolidBrush(if bg < 0x888888 { 0x50a4ff } else { 0x005aec });
        let mut stripe = r;
        stripe.right = stripe.left + px(4);
        stripe.top += px(4);
        stripe.bottom -= px(4);
        FillRect(d.hDC, &stripe, accent);
        DeleteObject(accent);
    }
    SetBkMode(d.hDC, TRANSPARENT as i32);
    SetTextColor(
        d.hDC,
        if on {
            color(
                "listfocustextcolor",
                if bg < 0x888888 { 0xffffff } else { 0x003489 },
            )
        } else {
            fg
        },
    );
    let i = d.itemID as usize;
    let n = SendMessageW(d.hwndItem, LB_GETTEXTLEN, i, 0);
    if n < 0 {
        return 1;
    }
    let mut buf = vec![0u16; n as usize + 1];
    SendMessageW(d.hwndItem, LB_GETTEXT, i, buf.as_mut_ptr() as isize);
    let top = SendMessageW(d.hwndItem, LB_GETTOPINDEX, 0, 0) as usize;
    let digit = (i.saturating_sub(top) + usize::from(number("indexfrom0to9", 0) == 0)) % 10;
    let num = w(&if i < top + 10 {
        digit.to_string()
    } else {
        String::new()
    });
    let (compact, stacked) = SKIN.with_borrow(|s| {
        let layout = s.at("skinvalues", "resultlayout");
        if layout.eq_ignore_ascii_case("auto") {
            let path = r.bottom - r.top >= px(48);
            (!path, path)
        } else {
            (
                layout.eq_ignore_ascii_case("compact"),
                layout.eq_ignore_ascii_case("paths") && r.bottom - r.top >= px(48),
            )
        }
    });
    let mut index = r;
    index.left = if compact {
        r.right - px(22)
    } else {
        r.left + px(10)
    };
    DrawTextW(
        d.hDC,
        num.as_ptr(),
        -1,
        &mut index,
        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
    );
    let path = PATHS.with_borrow(|v| v.get(i).cloned().unwrap_or_default());
    let icon = ICONS.with_borrow_mut(|icons| {
        if let Some(icon) = icons.get(&path) {
            return icon.get();
        }
        if icons.len() >= 256
            && let Some(key) = icons.keys().next().cloned()
        {
            icons.remove(&key);
        }
        icons
            .entry(path.clone())
            .or_insert_with(|| icons::Entry::load(&path, GetParent(d.hwndItem)))
            .get()
    });
    let icon = if icon == 0 {
        DECOR.with_borrow(|x| x.icon)
    } else {
        icon
    };
    let h = if icon == 0 {
        LoadIconW(GetModuleHandleW(null()), 1 as *const u16)
    } else {
        icon
    };
    DrawIconEx(
        d.hDC,
        r.left + px(if compact { 12 } else { 35 }),
        (r.top + r.bottom - px(18)) / 2,
        h,
        px(18),
        px(18),
        0,
        0,
        DI_NORMAL,
    );
    let label = str16(&buf);
    let mut parts = label.splitn(3, '\t');
    let text = parts.next().unwrap_or_default();
    let note = parts.next().unwrap_or_default();
    let source = parts.next().unwrap_or_default();
    r.left += px(if compact { 42 } else { 65 });
    let mut tag = r;
    tag.right -= px(if compact { 42 } else { 12 });
    tag.left = tag.right - px(46);
    let mut title = r;
    r.right = tag.left - px(8);
    if stacked {
        let middle = (r.top + r.bottom) / 2;
        title.right = r.right;
        title.bottom = middle;
        title.top += px(3);
        r.top = middle;
        r.bottom -= px(3);
    } else {
        title.right = r.left + px(if compact { 215 } else { 252 });
        r.left = title.right + px(10);
    }
    let flags = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    DrawTextW(
        d.hDC,
        w(text).as_ptr(),
        -1,
        &mut title,
        flags | DT_END_ELLIPSIS,
    );
    SetTextColor(d.hDC, if bg < 0x888888 { 0xd4cfc9 } else { 0x695e59 });
    DrawTextW(
        d.hDC,
        w(note).as_ptr(),
        -1,
        &mut r,
        flags | DT_PATH_ELLIPSIS,
    );
    if on {
        SetTextColor(d.hDC, if bg < 0x888888 { 0x7fbaff } else { 0x134598 });
    }
    DrawTextW(d.hDC, w(source).as_ptr(), -1, &mut tag, flags | DT_RIGHT);
    1
}

use windows_sys::Win32::Graphics::GdiPlus::*;
thread_local! {
static DECOR:RefCell<Decor>=RefCell::new(Decor::default());
}
#[derive(Default)]
struct Decor {
    input: isize,
    list: isize,
    font: isize,
    icon: isize,
}
impl Drop for Decor {
    fn drop(&mut self) {
        unsafe {
            for obj in [self.input, self.list, self.font] {
                if obj != 0 {
                    DeleteObject(obj);
                }
            }
            if self.icon != 0 {
                DestroyIcon(self.icon);
            }
        }
    }
}
unsafe fn init() -> usize {
    let mut token = 0;
    let startup = GdiplusStartupInput {
        GdiplusVersion: 1,
        SuppressExternalCodecs: 1,
        ..zeroed()
    };
    GdiplusStartup(&mut token, &startup, null_mut());
    token
}
pub unsafe fn end() {
    let token = GDIP.replace(0);
    if token != 0 {
        GdiplusShutdown(token)
    }
}
fn asset(file: &str) -> Option<std::path::PathBuf> {
    let mut parts = Path::new(file).components();
    if !matches!(parts.next(), Some(std::path::Component::Normal(_))) || parts.next().is_some() {
        return None;
    }
    let p = Path::new("config").join(file);
    if p.is_file() { Some(p) } else { None }
}
pub fn install(path: &str) -> Result<()> {
    let p = fs::canonicalize(path)?;
    let base = p.parent().unwrap();
    let ini = Ini::parse(&read(&p)?);
    anyhow::ensure!(
        ini.0
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("skinvalues")),
        "无效的皮肤文件"
    );
    for k in ["skintilepicture", "listtilepicture", "icondefault"] {
        let s = ini.at("skinvalues", k);
        if let Some(dst) = asset_path(s) {
            let source = base.join(s);
            if source.is_file()
                && !dst.exists()
                && matches!(
                    source
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "bmp" | "ico"
                )
            {
                fs::copy(source, dst)?;
            }
        }
    }
    if p != fs::canonicalize("config/skin.skn").unwrap_or_default() {
        fs::copy(p, "config/skin.skn")?;
    }
    Result::Ok(())
}
fn asset_path(s: &str) -> Option<std::path::PathBuf> {
    let path = Path::new(s);
    if path.file_name()?.to_str()? == s && !s.contains(':') {
        Some(Path::new("config").join(s))
    } else {
        None
    }
}
unsafe fn brush(s: &Ini, id: &str, width: i32, height: i32) -> isize {
    let Some(file) = asset(s.at("skinvalues", id)) else {
        return 0;
    };
    if GDIP.get() == 0 {
        GDIP.set(init());
        if GDIP.get() == 0 {
            return 0;
        }
    }
    let mut image = null_mut();
    if GdipLoadImageFromFile(w(&file.to_string_lossy()).as_ptr(), &mut image) != 0 {
        return 0;
    }
    let (mut x, mut y) = (0, 0);
    GdipGetImageWidth(image, &mut x);
    GdipGetImageHeight(image, &mut y);
    if x == 0 || y == 0 || x > 16384 || y > 16384 {
        GdipDisposeImage(image);
        return 0;
    }
    let screen = GetDC(0);
    let dc = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, width, height);
    let prev = SelectObject(dc, bmp);
    let (_, _, bg) = THEME.get();
    FillRect(
        dc,
        &RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        },
        bg,
    );
    let mut g = null_mut();
    if GdipCreateFromHDC(dc, &mut g) == 0 {
        let mode = s
            .at("skinvalues", &format!("{id}position"))
            .to_ascii_lowercase();
        let (x, y) = (x as i32, y as i32);
        if matches!(mode.as_str(), "cover" | "coverlist" | "center") {
            let scale = if mode == "center" {
                1.0
            } else {
                (width as f64 / x as f64).max(height as f64 / y as f64)
            };
            let (a, b) = ((x as f64 * scale) as i32, (y as f64 * scale) as i32);
            GdipDrawImageRectI(g, image, (width - a) / 2, (height - b) / 2, a, b);
        } else {
            for i in (0..width).step_by(x as usize) {
                for j in (0..height).step_by(y as usize) {
                    GdipDrawImageRectI(g, image, i, j, x, y);
                }
            }
        }
        GdipDeleteGraphics(g);
    }
    GdipDisposeImage(image);
    SelectObject(dc, prev);
    let result = CreatePatternBrush(bmp);
    DeleteObject(bmp);
    DeleteDC(dc);
    ReleaseDC(0, screen);
    result
}
pub unsafe fn setup(edit: HWND, width: i32, height: i32) {
    SKIN.with_borrow(|s| {
        let mut d = Decor::default();
        d.input = brush(s, "skintilepicture", width - px(90), px(34));
        d.list = brush(s, "listtilepicture", width, height);
        if let Some(p) = asset(s.at("skinvalues", "icondefault")) {
            d.icon = LoadImageW(
                0,
                w(&p.to_string_lossy()).as_ptr(),
                IMAGE_ICON,
                20,
                20,
                LR_LOADFROMFILE,
            )
        }
        let name = s.at("skinvalues", "fontname");
        d.font = CreateFontW(
            -px(number("fontsize", 22).clamp(12, 30)),
            0,
            0,
            0,
            if number("fontbold", 0) != 0 { 700 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w(if name.is_empty() {
                "Microsoft YaHei UI"
            } else {
                name
            })
            .as_ptr(),
        );
        SendMessageW(edit, WM_SETFONT, d.font as usize, 1);
        DECOR.replace(d);
    })
}
pub fn input_brush() -> isize {
    DECOR.with_borrow(|d| d.input)
}
