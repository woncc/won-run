use super::*;
use won_run::layout::{DEFAULT_SKIN, expand_results, path_row};
impl App {
    pub(super) unsafe fn ctrl(&self, id: i32) -> HWND {
        GetDlgItem(self.h, id)
    }
    pub(super) unsafe fn clear(&mut self) {
        if self.lua_test.take().is_some() {
            KillTimer(self.h, 4);
        }
        self.english(false);
        self.layout.clear();
        for h in self.controls.drain(..) {
            DestroyWindow(h);
        }
        draw::release();
        if self.font != 0 {
            DeleteObject(self.font);
            self.font = 0
        }
        let (_, _, brush) = THEME.replace((0, 0, 0));
        if brush != 0 {
            DeleteObject(brush);
        }
    }
    pub(super) unsafe fn style(&mut self) {
        let mut skin = if self.c.on("UseCustomSkin") {
            Ini::parse(
                &read("config/skin.skn")
                    .or_else(|_| read("skin.skn"))
                    .unwrap_or_default(),
            )
        } else {
            Ini::parse(DEFAULT_SKIN)
        };
        skin.set("skinvalues", "indexfrom0to9", self.c.get("IndexFrom0to9"));
        let mut light = u32::from(!self.c.on("DarkMode"));
        let mut len = 4;
        use windows_sys::Win32::System::Registry::*;
        if self.c.on("FollowSystemTheme") {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize").as_ptr(),
                w("AppsUseLightTheme").as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&mut light as *mut u32).cast(),
                &mut len,
            );
        }
        self.appearance(light == 0);
        let color = |k, def| {
            u32::from_str_radix(skin.at("skinvalues", k).trim_start_matches('#'), 16)
                .map(|x| x.swap_bytes() >> 8)
                .unwrap_or(def)
        };
        let bg = color(
            "textbackcolor",
            if light == 0 { 0x28221e } else { 0xfcfcfd },
        );
        let fg = color(
            "listtextcolor",
            if light == 0 { 0xf8f6f4 } else { 0x2d2723 },
        );
        let (_, _, old) = THEME.replace((fg, bg, CreateSolidBrush(bg)));
        if old != 0 {
            DeleteObject(old);
        }
        if self.font == 0 {
            let name = skin.at("skinvalues", "listfontname");
            let size = skin
                .at("skinvalues", "listfontsize")
                .parse::<i32>()
                .unwrap_or(16)
                .clamp(12, 24);
            self.font = CreateFontW(
                -draw::px(size),
                0,
                0,
                0,
                400,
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
            )
        }
        draw::skin(skin);
        InvalidateRect(self.h, null(), 1);
    }
    pub(super) unsafe fn begin(&mut self, page: usize, t: &str, height: i32) {
        self.clear();
        self.page = page;
        self.lock = None;
        self.style();
        set(self.h, t);
        self.dim = (700, height);
        self.fit(false, None);
    }
    pub(super) unsafe fn add(
        &mut self,
        id: isize,
        class: &str,
        s: &str,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        style: u32,
    ) -> HWND {
        let h = CreateWindowExW(
            0,
            w(class).as_ptr(),
            w(s).as_ptr(),
            WS_VISIBLE | WS_CHILD | style,
            draw::px(x),
            draw::px(y),
            draw::px(width),
            draw::px(height),
            self.h,
            id,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(h, WM_SETFONT, self.font as usize, 1);
        self.layout.push((x, y, width, height));
        self.controls.push(h);
        h
    }
    unsafe fn button(&mut self, id: isize, name: &str, x: i32, y: i32, width: i32) {
        self.add(id, "BUTTON", name, x, y, width, 34, WS_TABSTOP);
    }
    pub(super) unsafe fn label(&mut self, id: isize, s: &str, x: i32, y: i32, width: i32) {
        self.add(id, "STATIC", s, x, y, width, 26, 0x80 | 0x4000);
    }
    pub(super) unsafe fn buttons(&mut self, y: i32, buttons: &[(isize, &str)]) {
        let width = 660 / buttons.len() as i32;
        for (i, (id, s)) in buttons.iter().enumerate() {
            self.button(*id, s, 12 + i as i32 * width, y, width - 4)
        }
    }
    pub(super) unsafe fn home_if_needed(&mut self) {
        if self.page != 0 {
            self.home()
        }
    }
    pub(super) unsafe fn home(&mut self) {
        self.begin(0, "WonRun", 462);
        self.quick = None;
        self.query.clear();
        let width = draw::number("minimumwidth", 700).clamp(700, GetSystemMetrics(0).max(700));
        let height = Self::results_height(false);
        self.dim = (width, height + 192);
        self.fit(false, None);
        self.add(
            10,
            "EDIT",
            "",
            12,
            12,
            width - 135,
            34,
            WS_BORDER | ES_AUTOHSCROLL as u32 | WS_TABSTOP,
        );
        SendMessageW(
            self.ctrl(10),
            0x1501,
            1,
            w("搜索应用、命令或文件     e: 文件    d: 文件夹").as_ptr() as isize,
        );
        SendMessageW(self.ctrl(10), 0x00d3, 1, draw::px(8) as isize);
        self.button(13, "运行", width - 115, 12, 82);
        draw::setup(self.ctrl(10), draw::px(width - 45), draw::px(height));
        let owner_draw = if draw::adaptive() {
            LBS_OWNERDRAWVARIABLE
        } else {
            LBS_OWNERDRAWFIXED
        };
        self.add(
            11,
            "LISTBOX",
            "",
            12,
            56,
            width - 45,
            height,
            WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | owner_draw | LBS_HASSTRINGS) as u32,
        );
        self.add(
            12,
            "STATIC",
            "",
            12,
            height + 65,
            width - 45,
            26,
            0x80 | 0x8000,
        );
        self.buttons(
            height + 98,
            &[
                (30, "添加"),
                (31, "编辑"),
                (32, "管理"),
                (33, "配置"),
                (34, "插件"),
                (70, "文件搜索"),
                (36, "退出"),
            ],
        );
        if IsWindowVisible(self.h) != 0
            && let Err(e) = self.filter(false)
        {
            error(&e.to_string())
        }
        SetFocus(self.ctrl(10));
        if IsWindowVisible(self.h) != 0 {
            self.english(true)
        }
    }
    unsafe fn results_height(files: bool) -> i32 {
        let rows = draw::number("listitems", 8).clamp(1, 50)
            * draw::number("listrowheight", 34).clamp(22, 90);
        let height = if files {
            rows.max(5 * draw::PATH_HEIGHT)
        } else {
            rows
        };
        height.min((GetSystemMetrics(1) - 215).max(50))
    }
    // Keep the input and list alive across keystrokes. An asynchronous file
    // batch must not change the frame when a local command is already first.
    unsafe fn fit_results(&mut self) {
        let files = expand_results(&self.query, self.hits.first());
        let height = Self::results_height(files);
        let delta = height + 192 - self.dim.1;
        if delta == 0 {
            return;
        }
        self.dim.1 += delta;
        let list = self.ctrl(11);
        for (&child, rect) in self.controls.iter().zip(&mut self.layout) {
            if child == list {
                rect.3 = height;
            } else if rect.1 > 56 {
                rect.1 += delta;
            }
        }
        self.fit(false, None);
        for (&child, &(x, y, w, h)) in self.controls.iter().zip(&self.layout) {
            if y >= 56 {
                MoveWindow(child, draw::px(x), draw::px(y), draw::px(w), draw::px(h), 1);
            }
        }
    }
    // LB_ERR (-1) represents slot selection. List indexes always refer to hits.
    unsafe fn slot_text(&self) {
        if let Some(action) = &self.quick {
            let active = SendMessageW(self.ctrl(11), LB_GETCURSEL, 0, 0) < 0;
            set(
                self.ctrl(14),
                &format!("{} {}", if active { "▶" } else { "  " }, action.label()),
            );
        }
    }
    unsafe fn place_slot(&mut self) {
        let slot = if self.ctrl(14) == 0 && self.quick.is_some() {
            self.add(
                14,
                "STATIC",
                "",
                12,
                56,
                self.dim.0 - 45,
                32,
                0x100 | 0x80 | 0x200 | 0x4000,
            )
        } else {
            self.ctrl(14)
        };
        if slot == 0 {
            return;
        }
        let list = self.ctrl(11);
        let space = if self.quick.is_some() { 34 } else { 0 };
        let height = (self.dim.1 - 192 - space).max(1);
        if let Some(i) = self.controls.iter().position(|&h| h == list) {
            let r = &mut self.layout[i];
            if r.1 != 56 + space || r.3 != height {
                r.1 = 56 + space;
                r.3 = height;
                MoveWindow(
                    list,
                    draw::px(r.0),
                    draw::px(r.1),
                    draw::px(r.2),
                    draw::px(r.3),
                    1,
                );
            }
        }
        ShowWindow(slot, if space > 0 { SW_SHOWNA } else { SW_HIDE });
    }
    unsafe fn execute_quick(&mut self) -> Result<()> {
        if self.displayed != self.request || self.query != title(self.ctrl(10)) {
            return Ok(());
        }
        match self.quick.clone() {
            Some(QuickAction::Alias(a)) => return self.run(*a, false),
            Some(QuickAction::Copy(v)) => {
                clip(self.h, Some(&v));
            }
            Some(QuickAction::Open(v) | QuickAction::Web(_, v)) => {
                shell(&v, "", "", SW_SHOW, false)?
            }
            _ => return Ok(()),
        }
        self.show(false);
        Ok(())
    }
    pub(super) unsafe fn render(&mut self) {
        self.render_from(0)
    }
    pub(super) unsafe fn render_from(&mut self, start: usize) {
        let adaptive = draw::adaptive();
        if adaptive && start == 0 {
            self.fit_results();
        }
        if start == 0 {
            self.place_slot()
        }
        let list = self.ctrl(11);
        let selected = SendMessageW(list, LB_GETCURSEL, 0, 0);
        let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        if start == 0 {
            SendMessageW(list, LB_RESETCONTENT, 0, 0);
        }
        draw::paths(&self.hits);
        for x in &self.hits[start..] {
            let kind = if x.remote {
                "文档"
            } else if x.from_everything {
                if x.name.starts_with("[E] ") {
                    "外部"
                } else if self.c.get("Files/Mode") == "fast" {
                    "文件"
                } else {
                    "目录"
                }
            } else if !x.plugin.is_empty() {
                "插件"
            } else if x.lua != 0 || x.id < 0 {
                "Lua"
            } else if x.indexed {
                "应用"
            } else {
                "命令"
            };
            let detail = if !x.alias.is_empty() || !x.key.is_empty() {
                format!("{}    {}", x.alias, x.key)
            } else if x.from_everything {
                Path::new(&x.path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            } else if !x.desc.is_empty() {
                x.desc.clone()
            } else {
                x.path.clone()
            };
            let s = format!(
                "{}{}\t{}\t{}",
                if x.pinned { "★ " } else { "" },
                x.name.replace('\t', " "),
                detail.replace('\t', " "),
                kind
            );
            let index = SendMessageW(list, LB_ADDSTRING, 0, w(&s).as_ptr() as isize);
            if index >= 0 && (x.remote || (adaptive && path_row(x))) {
                // LBS_HASSTRINGS leaves itemData available for the owner-draw path flag.
                SendMessageW(list, LB_SETITEMDATA, index as usize, 1);
                SendMessageW(
                    list,
                    LB_SETITEMHEIGHT,
                    index as usize,
                    draw::px(draw::PATH_HEIGHT) as isize,
                );
            }
        }
        SendMessageW(
            list,
            LB_SETCURSEL,
            if start == 0 {
                if self.quick.is_some() { usize::MAX } else { 0 }
            } else {
                selected as usize
            },
            0,
        );
        if start != 0 {
            SendMessageW(list, LB_SETTOPINDEX, top as usize, 0);
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
        self.status()
    }
    unsafe fn status(&self) {
        self.slot_text();
        if self.quick.is_some() && SendMessageW(self.ctrl(11), LB_GETCURSEL, 0, 0) < 0 {
            set(self.ctrl(12), "Enter 确认快捷操作    ↓ 选择普通结果");
            return;
        }
        if self.lock.is_some() {
            return;
        }
        let mut s = format!("{} 项    ", self.hits.len());
        if self.hits.is_empty() {
            s += "没有匹配项    Insert 添加命令    F5 刷新"
        } else if self.c.on("ShowCommandLine") {
            if let Some(a) = self.selected() {
                s += &format!("{} {}", a.path, a.args)
            }
        }
        set(self.ctrl(12), &s)
    }
    pub(super) unsafe fn config(&mut self) {
        if self.page == 1 {
            self.show(true);
            return;
        }
        self.options(
            false,
            Ini::config(&read(CFG).unwrap_or_else(|_| self.c.dump())),
        )
    }
    pub(super) unsafe fn manager(&mut self) {
        if self.page == 2 {
            self.show(true);
            return;
        }
        self.draft = self.items.clone();
        self.begin(2, "WonRun · 命令管理器", 560);
        self.label(
            0,
            "命令与目录    Ctrl / Shift 多选    保存后生效",
            12,
            12,
            655,
        );
        let list = self.add(
            20,
            "LISTBOX",
            "",
            12,
            42,
            655,
            350,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (LBS_EXTENDEDSEL | LBS_NOINTEGRALHEIGHT | LBS_NOTIFY) as u32,
        );
        SetWindowSubclass(list, Some(drag), 1, usize::MAX);
        self.buttons(
            404,
            &[
                (30, "添加"),
                (44, "目录"),
                (31, "编辑"),
                (45, "删除"),
                (46, "上移"),
                (47, "下移"),
            ],
        );
        self.buttons(
            451,
            &[
                (48, "导入"),
                (49, "导出"),
                (37, "定位"),
                (40, "保存"),
                (41, "取消"),
            ],
        );
        self.populate();
        self.show(true)
    }
    pub(super) unsafe fn populate(&self) {
        let h = self.ctrl(20);
        SendMessageW(h, LB_RESETCONTENT, 0, 0);
        for x in &self.draft {
            let s = format!(
                "{}  {}    {}    {}    {}",
                if x.dir { "[目录]" } else { "•" },
                x.name,
                x.key,
                x.gesture,
                x.path
            );
            SendMessageW(h, LB_ADDSTRING, 0, w(&s).as_ptr() as isize);
        }
    }
    unsafe fn selected_rows(&self) -> Vec<usize> {
        let h = self.ctrl(20);
        (0..self.draft.len())
            .filter(|i| SendMessageW(h, LB_GETSEL, *i, 0) > 0)
            .collect()
    }
    pub(super) unsafe fn edit(&mut self, i: usize, back: usize) {
        self.editing = i;
        self.back = back;
        let a = self.draft.get(i).cloned().unwrap_or_default();
        self.begin(
            3,
            if a.dir {
                "WonRun · 目录规则"
            } else {
                "WonRun · 命令属性"
            },
            if a.dir { 545 } else { 600 },
        );
        let depth = a.depth.to_string();
        let fields = if a.dir {
            vec![
                ("名称", &a.name),
                ("目录", &a.path),
                ("包含", &a.inc),
                ("排除", &a.exc),
                ("层数", &depth),
            ]
        } else {
            vec![
                ("名称", &a.name),
                ("命令", &a.path),
                ("参数", &a.args),
                ("工作目录", &a.work),
                ("热键", &a.key),
                ("手势", &a.gesture),
                ("描述", &a.desc),
                ("别名 | 分隔", &a.alias),
            ]
        };
        for (j, (k, v)) in fields.iter().enumerate() {
            let y = 14 + j as i32 * 51;
            self.label(0, k, 14, y + 4, 105);
            let lua = j == 1 && !a.dir && v.to_ascii_lowercase().starts_with("--lua");
            self.add(
                20 + j as isize,
                "EDIT",
                v,
                120,
                y,
                545,
                if lua { 46 } else { 33 },
                WS_BORDER
                    | WS_TABSTOP
                    | if lua {
                        WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32
                    } else {
                        ES_AUTOHSCROLL as u32
                    },
            );
        }
        self.label(
            0,
            if a.dir {
                "多目录用 | 分隔，* 前缀监测变化，-1 递归所有层"
            } else {
                "Tab 输入参数   {%p+} 必填    手势可输入 ↑→↓ 或 URD"
            },
            12,
            if a.dir { 377 } else { 420 },
            if a.dir { 654 } else { 530 },
        );
        if a.dir {
            self.buttons(430, &[(40, "确定"), (41, "取消"), (50, "浏览")]);
        } else {
            let pin = self.add(
                28,
                "BUTTON",
                "置顶",
                555,
                418,
                105,
                30,
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
            );
            SendMessageW(pin, BM_SETCHECK, a.pinned as usize, 0);
            self.buttons(
                470,
                &[
                    (40, "确定"),
                    (41, "取消"),
                    (50, "浏览"),
                    (51, "录制手势"),
                    (55, "Lua 编辑"),
                ],
            );
        }
        self.show(true)
    }
    unsafe fn lua_edit(&mut self) {
        let mut a = self.draft[self.editing].clone();
        a.name = title(self.ctrl(20));
        a.path = title(self.ctrl(21));
        a.args = title(self.ctrl(22));
        a.work = title(self.ctrl(23));
        a.key = title(self.ctrl(24));
        a.gesture = title(self.ctrl(25));
        a.desc = title(self.ctrl(26));
        a.alias = title(self.ctrl(27));
        a.pinned = SendMessageW(self.ctrl(28), BM_GETCHECK, 0, 0) != 0;
        self.draft[self.editing] = a.clone();
        self.begin(5, "WonRun · Lua", 570);
        self.label(0, "LuaJIT 脚本    可使用 args 和 cmdID", 12, 12, 650);
        self.add(
            20,
            "EDIT",
            if a.path.to_ascii_lowercase().starts_with("--lua") {
                &a.path[5..]
            } else {
                ""
            },
            12,
            48,
            654,
            352,
            WS_TABSTOP
                | WS_VSCROLL
                | WS_BORDER
                | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
        );
        self.label(59, "", 12, 408, 654);
        self.buttons(446, &[(56, "应用"), (57, "执行测试"), (41, "取消")]);
        self.show(true)
    }
    unsafe fn return_list(&mut self) {
        if self.back == 2 {
            let a = std::mem::take(&mut self.draft);
            self.manager();
            self.draft = a;
            self.populate();
            SendMessageW(self.ctrl(20), LB_SETSEL, 1, self.editing as isize);
        } else {
            self.home()
        }
    }
    pub(super) unsafe fn cancel(&mut self) {
        if self.page == 5 {
            self.edit(self.editing, self.back);
            return;
        }
        if self.page == 3 {
            if self.editing < self.draft.len() && self.draft[self.editing].path.is_empty() {
                self.draft.remove(self.editing);
            }
            self.return_list()
        } else {
            self.home()
        }
    }
    unsafe fn save(&mut self) -> Result<()> {
        match self.page {
            1 => {
                let text = title(self.ctrl(20));
                anyhow::ensure!(text.to_lowercase().contains("[config]"), "缺少 [Config]");
                let c = self.values();
                for k in KEYS {
                    anyhow::ensure!(
                        c.get(k).is_empty() || key(c.get(k)).is_some(),
                        "无效热键 {k}"
                    )
                }
                if c.on("UseCustomSkin")
                    && c.get("SkinFile") != self.c.get("SkinFile")
                    && !c.get("SkinFile").is_empty()
                {
                    let path = c.get("SkinFile");
                    draw::install(path)?;
                }
                anyhow::ensure!(
                    (60..=100).contains(&c.num("Opacity")),
                    "不透明度范围 60 到 100"
                );
                integration::apply(&self.c, &c)?;
                if let Err(e) = persist(&c) {
                    integration::apply(&c, &self.c)?;
                    return Err(e);
                }
                self.plugins.clear();
            }
            2 => self.db.save(&self.draft)?,
            3 => {
                let val = |i| title(self.ctrl(20 + i));
                let mut a = self.draft[self.editing].clone();
                a.name = val(0);
                a.path = val(1);
                anyhow::ensure!(!a.path.trim().is_empty(), "请输入路径");
                if a.name.is_empty() {
                    a.name = Item::file(&a.path).name
                }
                if a.dir {
                    a.inc = val(2);
                    a.exc = val(3);
                    a.depth = val(4).parse()?;
                    anyhow::ensure!(a.depth >= -1, "层数至少为 -1")
                } else {
                    a.args = val(2);
                    a.work = val(3);
                    a.key = val(4);
                    a.gesture = gesture(&val(5));
                    a.desc = val(6);
                    a.alias = val(7);
                    a.pinned = SendMessageW(self.ctrl(28), BM_GETCHECK, 0, 0) != 0;
                    anyhow::ensure!(a.key.is_empty() || key(&a.key).is_some(), "热键格式错误")
                }
                for (i, x) in self.draft.iter().enumerate() {
                    if i == self.editing || x.dir || a.dir {
                        continue;
                    }
                    anyhow::ensure!(
                        self.c.on("DuplicateCMD") || !a.name.eq_ignore_ascii_case(&x.name),
                        "命令名称重复"
                    );
                    anyhow::ensure!(a.key.is_empty() || key(&a.key) != key(&x.key), "快捷键重复");
                    anyhow::ensure!(
                        a.gesture.is_empty() || a.gesture != gesture(&x.gesture),
                        "手势重复"
                    );
                }
                self.draft[self.editing] = a;
                if self.back == 2 {
                    self.return_list();
                    return Ok(());
                }
                self.db.save(&self.draft)?
            }
            _ => {}
        }
        self.reload()?;
        self.home();
        Ok(())
    }
    unsafe fn plugin_page(&mut self) {
        self.begin(4, "WonRun · 插件", 575);
        self.label(
            0,
            if self.safe {
                "安全模式 · 已跳过插件"
            } else {
                "插件配置   •   选择插件打开设置"
            },
            12,
            10,
            650,
        );
        let names: Vec<_> = self
            .plugins
            .iter()
            .map(|p| abi::string((*p.api).display))
            .collect();
        for (i, n) in names.iter().enumerate() {
            self.button(
                100 + i as isize,
                n,
                12 + (i % 4) as i32 * 165,
                42 + (i / 4) as i32 * 40,
                158,
            )
        }
        self.button(41, "返回", 12, 483, 120);
        self.button(58, "启用 / 禁用插件", 150, 483, 190);
        self.show(true)
    }
    unsafe fn current(&self) -> Option<Item> {
        if self.page == 2 {
            self.selected_rows().first().map(|i| self.draft[*i].clone())
        } else {
            self.selected()
        }
    }
    pub(super) unsafe fn refresh(&mut self) -> Result<()> {
        self.home_if_needed();
        let next = script::Engine::new(self.h, self.safe)?;
        self.lua = next;
        self.lock = None;
        self.last = None;
        self.plugins.clear();
        self.reload()?;
        self.filter(false)
    }
    pub(super) unsafe fn menu(&mut self) -> Result<()> {
        let m = CreatePopupMenu();
        for (id, t) in [
            (38, "显示 / 隐藏"),
            (13, "运行"),
            (39, "以管理员身份运行"),
            (37, "打开所在目录"),
            (71, "复制路径"),
            (72, "复制文件名"),
            (70, "文件搜索"),
            (73, "创建开始菜单快捷方式"),
            (30, "添加命令"),
            (31, "编辑命令"),
            (32, "命令管理器"),
            (33, "参数配置"),
            (34, "插件"),
            (35, "刷新"),
            (62, "打开版本下载页"),
            (60, "检查更新"),
            (61, "立即备份"),
            (52, "关于"),
            (36, "退出"),
        ] {
            AppendMenuW(m, MF_STRING, id, w(t).as_ptr());
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        SetForegroundWindow(self.h);
        let id = TrackPopupMenu(
            m,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            0,
            self.h,
            null(),
        );
        DestroyMenu(m);
        if id > 0 {
            self.action(id as usize, 0, 0)?
        }
        Ok(())
    }
    pub(super) unsafe fn action(&mut self, id: usize, code: usize, sender: isize) -> Result<()> {
        if sender != 0 && sender != self.ctrl(id as i32) {
            return Ok(());
        }
        match id {
            70 => self.file_page(),
            71 | 72 => {
                if let Some(a) = self.selected() {
                    let name = Item::file(&a.path).name;
                    clip(self.h, Some(if id == 71 { &a.path } else { &name }));
                }
            }
            73 => integration::shortcut()?,
            330..=347 => self.file_action(id)?,
            62 => shell(update::LATEST, "", "", SW_SHOW, false)?,
            60 => self.check_update(true),
            61 => {
                backup(Path::new("config"), true)?;
                shell(
                    "explorer.exe",
                    &format!(
                        r#""{}""#,
                        std::env::current_dir()?.join("config/backups").display()
                    ),
                    "",
                    SW_SHOW,
                    false,
                )?;
            }
            10 if code == EN_CHANGE as usize => {
                if self.lock.is_some() && !title(self.ctrl(10)).contains(">>") {
                    self.lock = None
                }
                self.filter(true)?
            }
            11 if code == 1 => self.status(),
            11 if code == 2 => {
                if let Some(x) = self.selected() {
                    self.run(x, false)?
                }
            }
            14 if self.page == 0 => self.execute_quick()?,
            13 if self.quick.is_some() && SendMessageW(self.ctrl(11), LB_GETCURSEL, 0, 0) < 0 => {
                self.execute_quick()?
            }
            13 | 39 => {
                if let Some(x) = self.selected() {
                    self.run(x, id == 39)?
                }
            }
            20 if self.page == 2 && code == 2 => {
                if let Some(i) = self.selected_rows().first() {
                    self.edit(*i, 2)
                }
            }
            30 | 44 => {
                let back = self.page;
                if back != 2 {
                    self.draft = self.items.clone()
                }
                self.draft.push(Item {
                    dir: id == 44,
                    inc: if id == 44 {
                        "*.exe|*.lnk|*.bat|*.cmd".into()
                    } else {
                        String::new()
                    },
                    depth: -1,
                    ..Item::default()
                });
                self.edit(self.draft.len() - 1, back)
            }
            31 => {
                if let Some(a) = self.current() {
                    let back = self.page;
                    if back != 2 {
                        self.draft = self.items.clone()
                    }
                    let i = if back == 2 {
                        self.selected_rows()[0]
                    } else if let Some(i) = self.draft.iter().position(|b| b.id == a.id && a.id > 0)
                    {
                        i
                    } else {
                        self.draft.push(Item { id: 0, ..a });
                        self.draft.len() - 1
                    };
                    self.edit(i, back)
                }
            }
            32 => self.manager(),
            33 => self.config(),
            34 => self.plugin_page(),
            35 => self.refresh()?,
            36 => self.quit = true,
            37 => {
                if let Some(a) = self.current() {
                    shell(
                        "explorer.exe",
                        &format!(
                            "/select,\"{}\"",
                            if GetKeyState(18) < 0 {
                                expand(&a.path)
                            } else {
                                integration::resolve(&expand(&a.path))
                            }
                        ),
                        "",
                        1,
                        false,
                    )?
                }
            }
            38 => self.toggle(),
            40 => self.save()?,
            41 => self.cancel(),
            42 => {
                if let Some(path) = dialog(self.h, false) {
                    let mut c = self.values();
                    c.set("Config", "UseCustomSkin", "1");
                    c.set("Config", "SkinFile", &path);
                    self.options(self.ctrl(200) == 0, c);
                }
            }
            43 => self.options(false, Ini::config("")),
            54 => self.options(self.ctrl(200) != 0, self.values()),
            45 => {
                let rows = self.selected_rows();
                for i in rows.into_iter().rev() {
                    self.draft.remove(i);
                }
                self.populate()
            }
            46 | 47 => {
                if let Some(&i) = self.selected_rows().first() {
                    let j = if id == 46 {
                        i.saturating_sub(1)
                    } else {
                        (i + 1).min(self.draft.len() - 1)
                    };
                    self.draft.swap(i, j);
                    self.populate();
                    SendMessageW(self.ctrl(20), LB_SETSEL, 1, j as isize);
                }
            }
            48 => {
                if let Some(p) = dialog(self.h, false) {
                    let a = import(&read(p)?);
                    anyhow::ensure!(!a.is_empty(), "没有可导入的命令");
                    self.draft.extend(a);
                    self.populate()
                }
            }
            49 => {
                if let Some(p) = dialog(self.h, true) {
                    fs::write(p, export(&self.draft))?
                }
            }
            50 => {
                if let Some(p) = if self.draft[self.editing].dir {
                    choose_dir(self.h)
                } else {
                    dialog(self.h, false)
                } {
                    set(self.ctrl(21), &p)
                }
            }
            51 => {
                for p in &self.plugins {
                    if let Some(f) = (*p.api).record {
                        let mut b = [0; 32];
                        if f(self.h, b.as_mut_ptr(), 32) != 0 {
                            set(self.ctrl(25), &str16(&b))
                        }
                        break;
                    }
                }
            }
            55 => self.lua_edit(),
            56 | 57 => {
                let s = title(self.ctrl(20));
                mlua::Lua::new()
                    .load(&s)
                    .into_function()
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
                if id == 56 {
                    self.draft[self.editing].path = format!("--LUA{s}");
                    self.edit(self.editing, self.back)
                } else {
                    if self.lua_test.is_some() {
                        return Ok(());
                    }
                    anyhow::ensure!(!s.trim().is_empty(), "请先输入 Lua 代码");
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::Builder::new().spawn(move || {
                        let result = match script::test_code(&s) {
                            Ok(()) => "Lua 代码执行成功".to_string(),
                            Err(e) => format!("测试失败 {e}"),
                        };
                        let _ = tx.send(result);
                    })?;
                    self.lua_test = Some(rx);
                    EnableWindow(self.ctrl(57), 0);
                    set(self.ctrl(59), "测试中…");
                    SetTimer(self.h, 4, 80, None);
                }
            }
            58 => {
                self.begin(6, "WonRun · 插件管理", 545);
                self.label(0, "勾选后保存并重新加载", 12, 8, 650);
                for (i, (name, _)) in plugins::stamp().iter().enumerate() {
                    let desc = self
                        .plugins
                        .iter()
                        .find(|p| p.name == *name)
                        .map(|p| {
                            let api = &*p.api;
                            format!(
                                "{}  v{}  / API {}   {}",
                                abi::string(api.display),
                                api.version,
                                api.ver,
                                [(2, "手势"), (4, "命令"), (8, "查询"), (16, "配置页")]
                                    .iter()
                                    .filter(|(bit, _)| api.kinds & bit != 0)
                                    .map(|x| x.1)
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            )
                        })
                        .unwrap_or_else(|| "未加载".into());
                    let h = self.add(
                        500 + i as isize,
                        "BUTTON",
                        &format!("{name}     {desc}"),
                        12,
                        44 + 34 * i as i32,
                        650,
                        32,
                        BS_AUTOCHECKBOX as u32,
                    );
                    SendMessageW(
                        h,
                        BM_SETCHECK,
                        usize::from(self.c.at("plugins", name) != "0"),
                        0,
                    );
                }
                self.buttons(434, &[(59, "保存"), (34, "返回")])
            }
            59 => {
                let mut c = Ini::config(&read(CFG)?);
                for (i, (name, _)) in plugins::stamp().iter().enumerate() {
                    let h = self.ctrl(500 + i as i32);
                    if h != 0 && title(h).starts_with(&format!("{name}     ")) {
                        c.set(
                            "plugins",
                            name,
                            if SendMessageW(h, BM_GETCHECK, 0, 0) != 0 {
                                "1"
                            } else {
                                "0"
                            },
                        )
                    }
                }
                persist(&c)?;
                self.plugins.clear();
                self.reload()?;
                self.plugin_page()
            }
            52 => {
                MessageBoxW(
                    self.h,
                    w(concat!(
                        "WonRun ",
                        env!("CARGO_PKG_VERSION"),
                        " · Windows x64\n\n启动应用、执行命令、查找文件。\n内置文件搜索，无需安装 Everything。\n\nNTFS · LuaJIT · SQLite FTS5"
                    ))
                    .as_ptr(),
                    w("关于 WonRun").as_ptr(),
                    0,
                );
            }
            100.. if self.page == 4 => {
                self.plugin_page();
                let host = self.add(80, "STATIC", "", 10, 96, 658, 380, 0);
                if let Some(p) = self.plugins.get(id - 100) {
                    let api = &*p.api;
                    if let Some(f) = api.page {
                        f(host, [0xfafafa, 0xffffff, 0x202020, 0x808080].as_ptr());
                    } else if let Some(f) = api.show {
                        f(self.h)
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) unsafe fn keydown(&mut self, k: usize) -> Result<bool> {
        let ctrl = GetKeyState(17) < 0;
        let mods = usize::from(GetKeyState(18) < 0)
            + 2 * usize::from(ctrl)
            + 4 * usize::from(GetKeyState(16) < 0)
            + 8 * usize::from(GetKeyState(91) < 0 || GetKeyState(92) < 0);
        if self.capture(k, mods) {
            return Ok(true);
        }
        for (i, n) in KEYS[2..].iter().enumerate() {
            if key(self.c.get(n)) == Some((mods as u32, k as u32)) {
                self.action([33, 32, 36][i], 0, 0)?;
                return Ok(true);
            }
        }

        let text = title(self.ctrl(10));
        let remote = self.page == 0
            && self.lock.is_none()
            && won_run::search_providers::split(&self.c, &text).is_some();
        if remote {
            if k == 27 {
                self.show(false);
                return Ok(true);
            }
            if k == 32 {
                return Ok(false);
            }
            if k == 9 {
                return Ok(true);
            }
            if ctrl
                && k == 67
                && let Some(a) = self.selected().filter(|a| a.remote)
            {
                clip(
                    self.h,
                    Some(if mods & 4 != 0 || a.desc.is_empty() {
                        &a.path
                    } else {
                        &a.desc
                    }),
                );
                return Ok(true);
            }
        }
        if self.page == 0 && k == 32 && !self.c.at("search_providers", &text).is_empty() {
            return Ok(false);
        }
        if k == 27 {
            if self.page != 0 {
                self.cancel()
            } else if self.lock.is_some() {
                self.lock = None;
                set(self.ctrl(10), "");
                self.filter(false)?
            } else if !title(self.ctrl(10)).is_empty() {
                set(self.ctrl(10), "")
            } else {
                self.show(false)
            }
            return Ok(true);
        }
        if self.page != 0 {
            if ctrl && k == 83 {
                if self.page == 5 {
                    self.action(56, 0, 0)?
                } else if self.page <= 3 {
                    self.save()?
                }
                return Ok(true);
            }
            if self.page == 2 && k == 46 {
                self.action(45, 0, 0)?;
                return Ok(true);
            }
            if self.page == 3 && k == 13 && GetFocus() != self.ctrl(21) {
                self.save()?;
                return Ok(true);
            }
            return Ok(false);
        }
        let action = match k {
            13 => 13,
            32 if self.c.on("SpaceKey") && self.lock.is_none() && self.quick.is_none() => 13,
            112 => 52,
            113 => 31,
            116 => 35,
            45 => 30,
            68 if ctrl => 37,
            9 => {
                if let Some(a) = self.selected() {
                    self.param(a)
                }
                return Ok(true);
            }
            38 | 40 => {
                if let Some(locked) = &self.lock {
                    if k == 40 {
                        self.history = self.history.saturating_sub(1)
                    } else {
                        self.history += 1
                    }
                    let s: String = if self.history == 0 {
                        String::new()
                    } else {
                        self
                        .db
                        .0
                        .query_row(
                            "SELECT value FROM param_history ORDER BY rowid DESC LIMIT 1 OFFSET ?",
                            [self.history.saturating_sub(1)],
                            |r| r.get(0),
                        )
                        .unwrap_or_default()
                    };
                    self.set_param_text(&locked.name, &s)
                } else if !self.hits.is_empty() {
                    let h = self.ctrl(11);
                    let i = SendMessageW(h, LB_GETCURSEL, 0, 0);
                    let offset = isize::from(self.quick.is_some());
                    let n = self.hits.len() as isize + offset;
                    SendMessageW(
                        h,
                        LB_SETCURSEL,
                        ((i + offset + if k == 38 { -1 } else { 1 }).rem_euclid(n) - offset)
                            as usize,
                        0,
                    );
                    self.status()
                }
                return Ok(true);
            }
            48..=57 | 96..=105
                if ctrl
                    || (remote
                        && mods == 0
                        && self.displayed == self.request
                        && !self.hits.is_empty()
                        && k % 16 != 0) =>
            {
                if self.displayed != self.request || self.query != title(self.ctrl(10)) {
                    return Ok(true);
                }
                let i = (k % 16 + if self.c.on("IndexFrom0to9") { 0 } else { 9 }) % 10;
                if let Some(x) = self
                    .hits
                    .get(i + SendMessageW(self.ctrl(11), LB_GETTOPINDEX, 0, 0) as usize)
                    .cloned()
                {
                    self.run(x, false)?
                }
                return Ok(true);
            }
            _ => return Ok(false),
        };
        self.action(action, 0, 0)?;
        Ok(true)
    }
}

unsafe extern "system" fn drag(
    h: HWND,
    m: u32,
    a: usize,
    b: isize,
    id: usize,
    origin: usize,
) -> isize {
    if matches!(m, WM_LBUTTONDOWN | WM_LBUTTONUP) {
        let pos = SendMessageW(h, LB_ITEMFROMPOINT, 0, b) as usize;
        if m == WM_LBUTTONDOWN {
            SetWindowSubclass(
                h,
                Some(drag),
                id,
                if a & 12 == 0 && pos < 65536 {
                    pos
                } else {
                    usize::MAX
                },
            );
        } else if origin != usize::MAX && pos < 65536 && origin != pos {
            PostMessageW(GetParent(h), WM_APP + 20, origin, pos as isize);
            SetWindowSubclass(h, Some(drag), id, usize::MAX);
        }
    } else if m == WM_NCDESTROY {
        RemoveWindowSubclass(h, Some(drag), id);
    }
    DefSubclassProc(h, m, a, b)
}
