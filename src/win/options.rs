use super::*;
const OPTIONS: &[(&str, &str)] = &[
    ("HideOnStart", "启动时隐藏"),
    ("HideOnDeactivate", "失去焦点时隐藏"),
    ("ShowTrayIcon", "显示托盘图标"),
    ("StayOnTop", "窗口置顶"),
    ("AutoRun", "随系统启动"),
    ("AddToSendTo", "添加到发送到菜单"),
    ("PlayPopupNotify", "唤出提示音"),
    ("FollowSystemTheme", "跟随系统主题"),
    ("SaveWinPos", "记住窗口位置"),
    ("ShowCommandLine", "显示命令行"),
    ("ExecuteIfOnlyOne", "唯一命中立即运行"),
    ("ShowTopTen", "仅显示前十项"),
    ("OrderByPre", "优先前缀匹配"),
    ("OrderByFrequency", "优先常用命令"),
    ("RememberFavourite", "记住收藏匹配"),
    ("SpaceKey", "空格键运行"),
    ("IndexFrom0to9", "编号从零开始"),
    ("DuplicateCMD", "允许重名"),
    ("ExpandEnvVars", "展开环境变量"),
    ("UseCustomSkin", "自定义皮肤"),
    ("EnglishOnShow", "唤出切英文"),
    ("FastLogin", "快速模式（随系统启动）"),
    ("FollowMonitor", "跟随鼠标所在屏"),
    ("RoundCorners", "圆角"),
    ("DarkMode", "暗色（关闭跟随后）"),
    ("SmartRank", "近期使用加权"),
    ("FuzzySearch", "文件模糊搜索"),
    ("CheckUpdates", "自动检查更新"),
    ("AutoBackup", "自动备份"),
];
impl App {
    pub(super) unsafe fn options(&mut self, advanced: bool, c: Ini) {
        self.begin(1, "WonRun · 参数配置", 585);
        let raw = self.add(
            20,
            "EDIT",
            "",
            12,
            46,
            655,
            425,
            WS_BORDER
                | WS_VSCROLL
                | WS_TABSTOP
                | (ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32,
        );
        SendMessageW(raw, 0xc5, 1048576, 0);
        set(raw, &c.dump());
        if advanced {
            self.label(
                0,
                "高级配置    1 开启 / 0 关闭    目录与命令请从命令管理器导入",
                14,
                12,
                654,
            );
        } else {
            ShowWindow(raw, SW_HIDE);
            let hint = self.shortcut_notice().map_or_else(
                || "快捷键    点击输入框后按组合键，退格清除".to_owned(),
                |reason| format!("快捷键    {reason}。释放后可重新保存"),
            );
            self.label(0, &hint, 14, 10, 650);
            for (i, n) in KEYS.iter().enumerate() {
                let x = 12 + i as i32 * 132;
                self.label(
                    0,
                    ["唤出", "上次运行", "配置", "管理", "退出"][i],
                    x,
                    46,
                    125,
                );
                self.add(
                    200 + i as isize,
                    "EDIT",
                    c.get(n),
                    x,
                    72,
                    123,
                    29,
                    WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                );
            }
            for (i, (k, s)) in OPTIONS.iter().enumerate() {
                let x = 14 + i as i32 % 3 * 219;
                let y = 120 + i as i32 / 3 * 32;
                let h = self.add(
                    220 + i as isize,
                    "BUTTON",
                    s,
                    x,
                    y,
                    215,
                    32,
                    BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
                );
                SendMessageW(h, BM_SETCHECK, c.on(k) as usize, 0);
            }
            self.label(0, "匹配方式    0 任意位置    1 前缀    2 Lua", 14, 449, 365);
            self.add(
                250,
                "EDIT",
                c.get("CompareMode"),
                377,
                446,
                72,
                30,
                WS_BORDER | WS_TABSTOP,
            );
            self.label(0, "不透明度 %", 460, 449, 115);
            self.add(
                251,
                "EDIT",
                c.get("Opacity"),
                578,
                446,
                80,
                30,
                WS_BORDER | WS_TABSTOP | ES_NUMBER as u32,
            );
        }
        self.buttons(
            486,
            &[
                (40, "保存"),
                (41, "取消"),
                (42, "皮肤"),
                (70, "文件搜索"),
                (43, "默认值"),
                (54, if advanced { "常规" } else { "高级" }),
            ],
        );
        self.show(true);
        SetFocus(if advanced { raw } else { self.ctrl(200) });
    }
    pub(super) unsafe fn values(&self) -> Ini {
        let mut c = Ini::config(&title(self.ctrl(20)));
        if self.ctrl(200) != 0 {
            for (i, k) in KEYS.iter().enumerate() {
                c.set("Config", k, &title(self.ctrl(200 + i as i32)))
            }
            for (i, (k, _)) in OPTIONS.iter().enumerate() {
                let (sec, k) = k.split_once('/').unwrap_or(("Config", *k));
                let on = SendMessageW(self.ctrl(220 + i as i32), BM_GETCHECK, 0, 0) != 0;
                c.set(sec, k, if on { "1" } else { "0" })
            }
            c.set("Config", "Opacity", &title(self.ctrl(251)));
            c.set("Config", "CompareMode", &title(self.ctrl(250)))
        }
        c
    }
    pub(super) unsafe fn capture(&self, k: usize, mods: usize) -> bool {
        let h = GetFocus();
        let id = GetDlgCtrlID(h);
        if !(self.page == 1 && (200..205).contains(&id)
            || self.page == 3 && id == 24 && !self.draft[self.editing].dir)
        {
            return false;
        }
        if k == 8 || k == 46 {
            set(h, "");
            return true;
        }
        if matches!(k, 16..=18 | 91 | 92) {
            return true;
        }
        let name = match k {
            48..=57 | 65..=90 => (k as u8 as char).to_string(),
            112..=135 => format!("F{}", k - 111),
            96..=105 => format!("NUMPAD{}", k - 96),
            27 | 9 if mods == 0 => return false,
            32 => "Space".into(),
            13 => "Enter".into(),
            _ => format!("Key{k}"),
        };
        let mut out = String::new();
        for (bit, p) in [(2, "Ctrl+"), (1, "Alt+"), (4, "Shift+"), (8, "Win+")] {
            if mods & bit != 0 {
                out += p
            }
        }
        out += &name;
        set(h, &out);
        true
    }
}
