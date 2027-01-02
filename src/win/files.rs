use super::*;
use std::sync::Arc;
use won_run::search::{Scope, split_query};

const MODES: [(&str, &str); 4] = [
    ("normal", "普通目录"),
    ("fast", "高速 NTFS"),
    ("everything", "外部 Everything"),
    ("off", "关闭"),
];
const FLAGS: [(&str, &str); 4] = [
    ("Pinyin", "中文拼音"),
    ("Folders", "包含文件夹"),
    ("MatchPath", "匹配路径"),
    ("Live", "监听普通目录"),
];
impl App {
    pub(super) unsafe fn file_page(&mut self) {
        self.begin(7, "WonRun  ·  文件搜索", 568);
        self.label(
            0,
            "普通目录和高速 NTFS 均为内置搜索，无需安装 Everything。",
            16,
            14,
            645,
        );
        for (i, (v, t)) in MODES.iter().enumerate() {
            let b = self.add(
                300 + i as isize,
                "BUTTON",
                t,
                16 + i as i32 * 161,
                49,
                154,
                32,
                BS_AUTORADIOBUTTON as u32 | WS_TABSTOP | if i == 0 { WS_GROUP } else { 0 },
            );
            SendMessageW(b, BM_SETCHECK, (self.c.get("Files/Mode") == *v) as usize, 0);
        }
        for (i, (v, t)) in FLAGS.iter().enumerate() {
            let b = self.add(
                310 + i as isize,
                "BUTTON",
                t,
                16 + i as i32 * 161,
                94,
                159,
                32,
                BS_AUTOCHECKBOX as u32 | WS_TABSTOP | if i == 0 { WS_GROUP } else { 0 },
            );
            SendMessageW(b, BM_SETCHECK, self.c.on(&format!("Files/{v}")) as usize, 0);
        }
        for (i, (key, label)) in [
            ("Roots", "普通目录  ·  可补充高速搜索，用 | 分隔"),
            ("Exclude", "排除路径  ·  从文件结果隐藏，用 | 分隔"),
            ("Drives", "高速磁盘  ·  填 CD 等盘符，留空自动选择本地 NTFS"),
        ]
        .iter()
        .enumerate()
        {
            let y = 142 + i as i32 * 72;
            self.label(0, label, 16, y, 645);
            self.add(
                320 + i as isize,
                "EDIT",
                &self.c.get(&format!("Files/{key}")).to_owned(),
                16,
                y + 28,
                if i < 2 { 535 } else { 645 },
                31,
                WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            );
            if i < 2 {
                self.add(
                    330 + i as isize,
                    "BUTTON",
                    "浏览…",
                    562,
                    y + 27,
                    99,
                    33,
                    WS_TABSTOP,
                );
            }
        }
        self.label(325, "正在读取索引状态…", 16, 362, 650);
        self.label(
            0,
            "仅高速模式需要安装服务。安装或更新需管理员权限，更改盘符后请更新。",
            16,
            398,
            651,
        );
        self.buttons(
            433,
            &[
                (340, "安装 / 更新"),
                (341, "重建索引"),
                (342, "停用服务"),
                (343, "卸载服务"),
            ],
        );
        self.buttons(
            480,
            &[
                (344, "保存"),
                (345, "刷新状态"),
                (347, "高速详情"),
                (346, "导入旧数据"),
                (41, "返回"),
            ],
        );
        self.show(true);
        self.filter(false).ok();
    }
    pub(super) unsafe fn file_action(&mut self, id: usize) -> Result<()> {
        if self.page != 7 {
            return Ok(());
        }
        match id {
            330 | 331 => {
                if let Some(dir) = choose_dir(self.h) {
                    let h = self.ctrl(id as i32 - 10);
                    let mut old = title(h);
                    if !old.is_empty() {
                        old.push('|')
                    }
                    old.push_str(&dir);
                    set(h, &old);
                }
            }
            340..=343 => {
                let drives = title(self.ctrl(322));
                anyhow::ensure!(
                    drives.chars().all(|c| c.is_ascii_alphabetic()),
                    "请只填写盘符字母，例如 CD"
                );
                if id == 341 && self.c.get("Files/Mode") == "normal" {
                    self.search = search_worker(self.h, &self.c);
                    self.filter(false)?;
                } else {
                    let op = ["--install", "--rebuild", "--stop", "--uninstall"][id - 340];
                    let path = std::env::current_exe()?.with_file_name("WonRunService.exe");
                    shell(
                        &path.to_string_lossy(),
                        &format!("{op} {drives}"),
                        "",
                        SW_HIDE,
                        true,
                    )?;
                    set(self.ctrl(325), "已发起管理操作，完成后请刷新状态");
                }
            }
            344 => {
                let mut c = self.c.clone();
                let checked = |i| SendMessageW(self.ctrl(i), BM_GETCHECK, 0, 0) != 0;
                for (i, (v, _)) in MODES.iter().enumerate() {
                    if checked(300 + i as i32) {
                        c.set("Files", "Mode", v)
                    }
                }
                for (i, (v, _)) in FLAGS.iter().enumerate() {
                    c.set("Files", v, if checked(310 + i as i32) { "1" } else { "0" })
                }
                for (i, key) in ["Roots", "Exclude", "Drives"].iter().enumerate() {
                    c.set("Files", key, title(self.ctrl(320 + i as i32)).trim())
                }
                anyhow::ensure!(
                    c.get("Files/Drives")
                        .chars()
                        .all(|v| v.is_ascii_alphabetic()),
                    "磁盘仅填字母"
                );
                let ev = c.get("Files/Mode") == "everything";
                c.set("everything", "Search", if ev { "1" } else { "0" });
                let leaving = self.c.get("Files/Mode") == "fast" && c.get("Files/Mode") != "fast";
                persist(&c)?;
                if leaving
                    && matches!(
                        goz_winfs::service_state(won_run::search::SERVICE),
                        Ok(goz_winfs::ServiceState::Running)
                    )
                {
                    let text = "同时停止这台电脑的高速索引服务并取消自动启动？这会影响其他使用者。选择“否”仅切换当前启动器。";
                    if MessageBoxW(
                        self.h,
                        w(text).as_ptr(),
                        w("WonRun").as_ptr(),
                        MB_YESNO | MB_ICONQUESTION,
                    ) == IDYES
                    {
                        let path = std::env::current_exe()?.with_file_name("WonRunService.exe");
                        if let Err(e) = shell(&path.to_string_lossy(), "--stop", "", SW_HIDE, true)
                        {
                            error(&format!("服务未停止：{e}"))
                        }
                    }
                }
                self.home();
                self.reload()?;
                self.filter(false)?;
            }
            345 => self.filter(false)?,
            347 => shell(
                &std::env::current_exe()?
                    .with_file_name("WonRunService.exe")
                    .to_string_lossy(),
                "--status",
                "",
                SW_SHOW,
                true,
            )?,

            346 => {
                if let Some(dir) = choose_dir(self.h) {
                    let root = Path::new(&dir);
                    let src = if root.join("config").is_dir() {
                        root.join("config")
                    } else {
                        root.into()
                    };
                    let msg = "将备份 WonRun，替换命令和界面偏好。请先退出源程序，仅导入可信目录。保留本机热键、自启和索引设置。";
                    if MessageBoxW(
                        self.h,
                        w(msg).as_ptr(),
                        w("从 ALMRun-rs v0.2.0 导入").as_ptr(),
                        MB_OKCANCEL | MB_ICONINFORMATION,
                    ) == IDOK
                    {
                        let next = import_legacy(&src, Path::new("config"), &mut self.db, &self.c)?;
                        persist(&next)?;
                        self.home();
                        self.reload()?;
                        self.filter(false)?;
                    }
                }
            }
            _ => (),
        }
        Ok(())
    }
    pub(super) unsafe fn filter(&mut self, auto: bool) -> Result<()> {
        if self.lock.is_some() || !matches!(self.page, 0 | 7) {
            return Ok(());
        }
        let settings = self.page == 7;
        let text = if settings {
            String::new()
        } else {
            title(self.ctrl(10))
        };
        let (scope, q) = split_query(&text);
        let mut extra = vec![];
        if !settings
            && won_run::search_providers::split(&self.c, &text).is_none()
            && !matches!(scope, Scope::Files | Scope::Dirs)
        {
            if self.c.num("CompareMode") == 2 {
                extra.extend(
                    self.all
                        .iter()
                        .filter(|x| q.is_empty() || self.lua.compare(&x.name, q) == Some(true))
                        .cloned(),
                );
            }
            if scope == Scope::All {
                extra.extend(self.lua.query(q)?);
                extra.extend(plugins::items(&self.plugins, Some(q)));
            }
        }
        self.request = self.request.wrapping_add(1);
        KillTimer(self.h, 1);
        self.query = text.clone();
        self.search.submit(worker::Work {
            seq: self.request,
            text,
            all: Arc::clone(&self.all),
            config: self.c.clone(),
            extra,
            auto,
            settings,
        });
        Ok(())
    }
    pub(super) unsafe fn complete(&mut self) -> Result<()> {
        while let Ok(b) = self.search.rx.try_recv() {
            if b.seq != self.request || self.lock.is_some() {
                continue;
            }
            if self.page == 7 {
                set(self.ctrl(325), &b.note);
                continue;
            }
            if self.page != 0 || self.query != title(self.ctrl(10)) {
                continue;
            }
            let start = if b.append {
                self.hits.len()
            } else {
                self.hits.clear();
                0
            };
            if b.append {
                won_run::quick::append(&mut self.hits, self.quick.as_ref(), b.hits)
            } else {
                self.quick = b.quick;
                self.hits = b.hits
            }
            self.displayed = self.request;
            self.render_from(start);
            if self.quick.is_none() && !b.note.is_empty() && self.hits.is_empty() {
                set(self.ctrl(12), &format!("没有匹配项    {}", b.note))
            }
            if let Some(q) = b.everything {
                self.ev = q;
                SetTimer(
                    self.h,
                    1,
                    self.c.num("everything/DebounceMs").clamp(50, 5000) as u32,
                    None,
                );
            }
            if self.quick.is_none()
                && self.hits.len() == 1
                && b.auto
                && !self.query.is_empty()
                && self.c.on("ExecuteIfOnlyOne")
            {
                self.run(self.hits[0].clone(), false)?
            }
        }
        Ok(())
    }
}
