use anyhow::Result;
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};
pub const DEFAULT: &str = "[Config]
HotKey=Ctrl+Alt+W
LastItemHotKey=Ctrl+Alt+L
ConfigHotKey=Ctrl+Alt+C
CmdMgrHotKey=Ctrl+Alt+S
ExitHotKey=Ctrl+Alt+X
AutoRun=0
FastLogin=0
EnglishOnShow=1
DarkMode=0
RoundCorners=1
Opacity=100
FollowMonitor=1
FuzzySearch=1
SmartRank=1
CheckUpdates=1
AutoBackup=1
HideOnStart=0
HideOnDeactivate=1
FollowSystemTheme=1
ShowTrayIcon=1
StayOnTop=0
ExecuteIfOnlyOne=0
ShowTopTen=0
CompareMode=0
OrderByPre=1
OrderByFrequency=1
IndexFrom0to9=0
ParamHistoryLimit=50
SpaceKey=0
SaveWinPos=0
DuplicateCMD=0
ExpandEnvVars=1
DisableWow64FsRedirection=0
AddToSendTo=0
ShowCommandLine=1
PlayPopupNotify=0
RememberFavourite=0
UseCustomSkin=0
SkinFile=
ScanInterval=3600

[Files]
Mode=normal
Roots=%Desktop%
Live=1
Drives=
Exclude=
Pinyin=1
Folders=1
MatchPath=0

[everything]
Search=0
MinLen=4
DebounceMs=120
LocalLimit=4
Prefix=e:
DefaultFilter=ext:exe;lnk;bat;cmd
MatchPath=0
IconCount=10
";
pub fn read(p: impl AsRef<Path>) -> Result<String> {
    let b = fs::read(p)?;
    let s = if b.starts_with(&[255, 254]) {
        encoding_rs::UTF_16LE.decode(&b).0.into_owned()
    } else {
        std::str::from_utf8(&b)
            .map(str::to_owned)
            .unwrap_or_else(|_| encoding_rs::GBK.decode(&b).0.into_owned())
    };
    Ok(s.trim_start_matches('\u{feff}').to_owned())
}
#[derive(Default, Clone)]
pub struct Ini(pub Vec<(String, Vec<(String, String)>)>);
impl Ini {
    pub fn parse(s: &str) -> Self {
        let mut i = Self::default();
        let mut sec = "Config";
        for l in s.lines().map(str::trim) {
            if l.starts_with('[') && l.ends_with(']') {
                sec = &l[1..l.len() - 1]
            } else if !l.starts_with([';', '#']) {
                if let Some((k, v)) = l.split_once('=') {
                    i.set(sec, k.trim(), v.trim())
                }
            }
        }
        i
    }
    pub fn config(s: &str) -> Self {
        let mut i = Self::parse(DEFAULT);
        let saved = Self::parse(s);
        let legacy = saved.get("ConfigVersion").is_empty();
        for (sec, pairs) in saved.0 {
            for (k, v) in pairs {
                i.set(&sec, &k, &v)
            }
        }
        if legacy && i.num("everything/DebounceMs") == 500 {
            i.set("everything", "DebounceMs", "120");
        }
        if i.get("ConfigVersion").is_empty() {
            i.set("Config", "ConfigVersion", "2");
        }
        if i.on("RememberFavouratMatch") && !s.to_lowercase().contains("rememberfavourite=") {
            i.set("Config", "RememberFavourite", "1")
        }
        i
    }
    pub fn set(&mut self, s: &str, k: &str, v: &str) {
        let idx = self
            .0
            .iter()
            .position(|p| p.0.eq_ignore_ascii_case(s))
            .unwrap_or_else(|| {
                self.0.push((s.into(), vec![]));
                self.0.len() - 1
            });
        let a = &mut self.0[idx].1;
        if let Some(x) = a.iter_mut().find(|p| p.0.eq_ignore_ascii_case(k)) {
            x.1 = v.into()
        } else {
            a.push((k.into(), v.into()))
        }
    }
    pub fn at(&self, s: &str, k: &str) -> &str {
        self.0
            .iter()
            .find(|p| p.0.eq_ignore_ascii_case(s))
            .and_then(|p| p.1.iter().find(|x| x.0.eq_ignore_ascii_case(k)))
            .map_or("", |x| x.1.as_str())
    }
    pub fn get(&self, k: &str) -> &str {
        let (s, k) = k.split_once('/').unwrap_or(("Config", k));
        self.at(s, k)
    }
    pub fn num(&self, k: &str) -> i32 {
        self.get(k).parse().unwrap_or(0)
    }
    pub fn on(&self, k: &str) -> bool {
        self.num(k) != 0
    }
    pub fn dump(&self) -> String {
        let mut r = String::new();
        for (s, a) in &self.0 {
            r += &format!("[{s}]\r\n");
            for (k, v) in a {
                r += &format!("{k}={v}\r\n")
            }
            r += "\r\n"
        }
        r
    }
}
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Item {
    pub id: i64,
    pub name: String,
    pub path: String,
    pub args: String,
    pub work: String,
    pub key: String,
    pub gesture: String,
    pub desc: String,
    pub dir: bool,
    pub inc: String,
    pub exc: String,
    pub depth: i32,
    pub lua: i32,
    pub plugin: String,
    pub callback: String,
    pub alias: String,
    pub pinned: bool,
    pub indexed: bool,
    pub last_run: i64,
    pub count: i64,
    pub from_everything: bool,
}
impl Item {
    pub fn file(p: &str) -> Self {
        Self {
            path: p.into(),
            name: p.rsplit(['/', '\\']).next().unwrap_or(p).into(),
            ..Self::default()
        }
    }
    pub fn launch_args(&self, query: &str, locked_input: Option<&str>) -> String {
        let param = match locked_input {
            Some(input) => input.split_once(">>"),
            // Spaces in an Everything query separate search terms, not program arguments.
            None if self.from_everything => None,
            None => query.split_once(' '),
        };
        param
            .map(|(_, value)| value.trim().to_owned())
            .unwrap_or_default()
    }
    pub fn stat(&self) -> String {
        if self.id > 0 {
            format!("i{}", self.id)
        } else if self.path.is_empty() {
            format!("n{}", self.name.to_ascii_lowercase())
        } else {
            format!("p{} {}", self.path, self.args).to_ascii_lowercase()
        }
    }
    pub fn required(&self) -> bool {
        prefix(&self.path).1.contains('+')
            || self.path.contains("{%p+}")
            || self.args.contains("{%p+}")
    }
    pub fn prepare(&self, p: &str, c: &str, t: &str, h: isize) -> (String, String, String) {
        let (path, flags) = prefix(&self.path);
        let sub = |s: &str| {
            s.replace("{%p+}", p)
                .replace("{%p}", p)
                .replace("{%c}", c)
                .replace("{%wt}", t)
                .replace("{%wd}", &h.to_string())
        };
        let mut args = sub(&self.args);
        if !p.is_empty() && !path.contains("{%p") && !self.args.contains("{%p") {
            if !args.is_empty() {
                args.push(' ')
            }
            args += p
        }
        (sub(path.trim_matches('"')), args, flags)
    }
}
pub fn prefix(s: &str) -> (&str, String) {
    let mut path = s.trim_start();
    let mut flags = String::new();
    while let Some(x) = path
        .chars()
        .next()
        .filter(|x| "?@*>+|\x01\x02".contains(*x))
    {
        path = &path[1..];
        flags.push(x);
        if x == '|' {
            break;
        }
        path = path.trim_start()
    }
    (path, flags)
}
pub fn split(s: &str) -> (String, String) {
    let s = s.trim();
    let pair = |a: &str, b: &str| (a.trim().trim_matches('"').into(), b.trim().into());
    if s.to_ascii_lowercase().starts_with("--lua") {
        return pair(s, "");
    }
    if let Some((a, b)) = s.split_once(":::") {
        return pair(a, b);
    }
    if s.contains("://") {
        return (s.into(), String::new());
    }
    if let Some((a, b)) = s.strip_prefix('"').and_then(|x| x.split_once('"')) {
        return pair(a, b);
    }
    if !Path::new(s).exists() {
        for (i, _) in s.match_indices(' ') {
            let (a, b) = s.split_at(i);
            let p = expand(a.trim_start_matches(['?', '@', '>', '*', '+', '|']));
            if Path::new(&p).exists()
                || (!p.contains(['/', '\\'])
                    && std::env::var_os("PATH").is_some_and(|path| {
                        std::env::split_paths(&path)
                            .any(|d| d.join(&p).is_file() || d.join(format!("{p}.exe")).is_file())
                    }))
            {
                return pair(a, b);
            }
        }
        for (i, _) in s.match_indices(' ') {
            let (a, b) = s.split_at(i);
            if b[1..].starts_with(['-', '/', '|'])
                && b[2..].chars().next().is_some_and(char::is_alphabetic)
            {
                return pair(a, b);
            }
        }
        for (i, _) in s.match_indices(' ') {
            let (a, b) = s.split_at(i);
            if a.contains('.') {
                return pair(a, b);
            }
        }
    }
    pair(s, "")
}
pub fn import(s: &str) -> Vec<Item> {
    let ini = Ini::parse(s);
    let mut items = vec![];
    for (sec, _) in &ini.0 {
        let n = sec.to_lowercase();
        let dir = n.starts_with("dirs/");
        if !dir && !n.starts_with("cmds/") && !n.starts_with("item") {
            continue;
        }
        let get = |k: &str| {
            let v = ini.at(sec, k);
            if dir && v.is_empty() {
                ini.at("dirs", k)
            } else {
                v
            }
        };
        let (path, mut args) = if !get("cmd").is_empty() {
            split(get("cmd"))
        } else {
            (get("path").into(), String::new())
        };
        if path.is_empty() {
            continue;
        }
        if !get("args").is_empty() {
            args = get("args").into()
        }
        let mut a = Item::file(&path);
        if !get("name").is_empty() {
            a.name = get("name").into()
        }
        a.args = args;
        a.key = if get("key").is_empty() {
            get("hotkey")
        } else {
            get("key")
        }
        .into();
        a.alias = get("alias").into();
        a.pinned = get("pinned") == "1";
        a.desc = get("desc").into();
        a.work = get("workDir").into();
        a.gesture = get("gesture").into();
        a.dir = dir;
        a.inc = get("include").into();
        a.exc = get("exclude").into();
        a.depth = get("sub").parse().unwrap_or(0);
        items.push(a)
    }
    if ini.0.is_empty() || !s.contains('[') {
        for l in s.lines().filter(|x| !x.starts_with('#')) {
            let a: Vec<_> = l.splitn(5, '|').map(str::trim).collect();
            if a.len() == 5 && !a[4].is_empty() {
                let (path, args) = split(a[4]);
                items.push(Item {
                    name: a[2].into(),
                    desc: a[3].into(),
                    path,
                    args,
                    ..Item::default()
                })
            }
        }
    }
    items
}
pub fn export(items: &[Item]) -> String {
    let mut ini = Ini::default();
    let (mut c, mut d) = (0, 0);
    for a in items {
        let s = if a.dir {
            d += 1;
            format!("dirs/{d}")
        } else {
            c += 1;
            format!("cmds/{c}")
        };
        for (k, v) in [
            ("name", &a.name),
            ("path", &a.path),
            ("args", &a.args),
            ("workDir", &a.work),
            ("key", &a.key),
            ("gesture", &a.gesture),
            ("desc", &a.desc),
            ("alias", &a.alias),
            ("include", &a.inc),
            ("exclude", &a.exc),
        ] {
            ini.set(&s, k, v)
        }
        ini.set(&s, "pinned", if a.pinned { "1" } else { "0" });
        if a.dir {
            ini.set(&s, "sub", &a.depth.to_string())
        } else {
            ini.set(
                &s,
                "cmd",
                &if a.args.is_empty() {
                    a.path.clone()
                } else {
                    format!("{}:::{}", a.path, a.args)
                },
            )
        }
    }
    ini.dump()
}
pub fn expand(s: &str) -> String {
    let mut r = s.to_owned();
    for k in s.split('%').skip(1).step_by(2) {
        if !k.is_empty() {
            if let Ok(v) = std::env::var(k) {
                r = r.replace(&format!("%{k}%"), &v)
            }
        }
    }
    r
}
fn wildcard(n: &str, m: &str) -> bool {
    let n: Vec<_> = n.encode_utf16().collect();
    let m: Vec<_> = m.encode_utf16().collect();
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while i < n.len() {
        if j < m.len() && (m[j] == 63 || m[j] == n[i]) {
            i += 1;
            j += 1
        } else if j < m.len() && m[j] == 42 {
            star = Some(j);
            mark = i;
            j += 1
        } else if let Some(k) = star {
            j = k + 1;
            mark += 1;
            i = mark
        } else {
            return false;
        }
    }
    m[j..].iter().all(|x| *x == 42)
}
pub fn mask(n: &str, m: &str) -> bool {
    m.split('|')
        .any(|x| !x.trim().is_empty() && wildcard(n, x.trim()))
}
pub fn scan(p: &Path, rule: &Item, d: i32, out: &mut Vec<Item>) {
    let Ok(list) = fs::read_dir(p) else { return };
    for e in list.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if n.starts_with('.') {
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            if d != 0 {
                scan(&e.path(), rule, if d < 0 { -1 } else { d - 1 }, out)
            }
        } else if t.is_file()
            && (rule.inc.is_empty() || mask(&n, &rule.inc))
            && !mask(&n, &rule.exc)
        {
            out.push(Item {
                indexed: true,
                ..Item::file(&e.path().to_string_lossy())
            })
        }
    }
}
pub fn index(items: &[Item], _cfg: &Ini) -> Vec<Item> {
    let mut list = vec![];
    let mut files = vec![];
    let mut seen = HashSet::new();
    for a in items {
        if a.dir {
            for p in a.path.split('|') {
                let s = expand(p.trim().trim_start_matches('*').trim());
                if !s.is_empty() {
                    scan(Path::new(&s), a, a.depth, &mut files)
                }
            }
        } else {
            let mut b = a.clone();
            if !b.path.to_ascii_lowercase().starts_with("--lua") {
                b.path = expand(&b.path)
            }
            if b.name.is_empty() {
                b.name = Item::file(&b.path).name
            }
            list.push(b)
        }
    }
    list.extend(files.into_iter().filter(|x| seen.insert(path_key(&x.path))));
    list
}
pub struct Db(pub Connection);
impl Db {
    pub fn open(p: &Path) -> Result<Self> {
        let mut db = Connection::open(p)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;PRAGMA busy_timeout=1000;",
        )?;
        let tx = db.transaction()?;
        for (table, fields) in [
            (
                "items",
                "sortId:INTEGER workdir:TEXT gesture:TEXT alias:TEXT pinned:INTEGER",
            ),
            (
                "final_items",
                "iconIdx:INTEGER luaRef:INTEGER workdir:TEXT extPlugin:TEXT extCmdId:TEXT",
            ),
        ] {
            let cols: Vec<String> = tx
                .prepare(&format!("PRAGMA table_info({table})"))?
                .query_map([], |r| r.get(1))?
                .collect::<rusqlite::Result<_>>()?;
            if !cols.is_empty() {
                for field in fields.split_whitespace() {
                    let (k, t) = field.split_once(':').unwrap();
                    if !cols.iter().any(|v| v.eq_ignore_ascii_case(k)) {
                        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {k} {t}"))?;
                        if k == "sortId" {
                            tx.execute_batch("UPDATE items SET sortId=seq")?
                        }
                    }
                }
            }
        }
        tx.execute_batch(include_str!("schema.sql"))?;
        if tx
            .prepare("PRAGMA table_info(items)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .flatten()
            .any(|s| s == "seq")
        {
            tx.execute_batch(
                "ALTER TABLE items RENAME TO items_legacy_seq;DROP INDEX IF EXISTS idx_items_kind;",
            )?;
            tx.execute_batch(include_str!("schema.sql"))?;
            tx.execute_batch("INSERT INTO items(id,sortId,kind,name,abbr,path,args,hotkey,desc,workdir,include,exclude,sub,gesture) SELECT id,sortId,kind,name,abbr,path,args,hotkey,desc,workdir,include,exclude,sub,gesture FROM items_legacy_seq")?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS param_history (value TEXT PRIMARY KEY,stamp INTEGER);",
        )?;
        tx.commit()?;
        Ok(Self(db))
    }
    pub fn load(&self) -> Result<Vec<Item>> {
        let mut st=self.0.prepare("SELECT id,kind,name,path,args,workdir,hotkey,gesture,desc,include,exclude,sub,alias,pinned FROM items WHERE kind IN (0,1) ORDER BY sortId,id")?;
        Ok(st
            .query_map([], |r| {
                let s = |i: usize| r.get::<_, String>(i).unwrap_or_default();
                Ok(Item {
                    id: r.get(0)?,
                    dir: r.get(1)?,
                    name: s(2),
                    path: s(3),
                    args: s(4),
                    work: s(5),
                    key: s(6),
                    gesture: s(7),
                    desc: s(8),
                    inc: s(9),
                    exc: s(10),
                    depth: r.get(11).unwrap_or(0),
                    alias: s(12),
                    pinned: r.get(13).unwrap_or(false),
                    ..Item::default()
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn save(&mut self, a: &[Item]) -> Result<()> {
        let tx = self.0.transaction()?;
        let mut next:i64=tx.query_row("select max(coalesce(max(id),0),coalesce((select max(cast(substr(key,2) as integer)) from cmd_stats where key glob 'i[0-9]*'),0))+1 from items",[],|r|r.get(0))?;
        tx.execute("DELETE FROM items WHERE kind IN (0,1)", [])?;
        for (i, b) in a.iter().enumerate() {
            let id = if b.id > 0 {
                b.id
            } else {
                next += 1;
                next - 1
            };
            tx.execute("INSERT INTO items(id,sortId,kind,name,abbr,path,args,workdir,hotkey,gesture,desc,include,exclude,sub,alias,pinned) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",params![id,i,b.dir,b.name,crate::build_tokens(&b.name).join(" "),b.path,b.args,b.work,b.key,b.gesture,b.desc,b.inc,b.exc,b.depth,b.alias,b.pinned])?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn rebuild(&mut self, list: &mut [Item]) -> Result<()> {
        let tx = self.0.transaction()?;
        let stats: HashMap<String, (i64, i64)> = tx
            .prepare("SELECT key,count,coalesce(last_run,0) FROM cmd_stats")?
            .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<rusqlite::Result<_>>()?;
        tx.execute("DELETE FROM final_items", [])?;
        for (i, b) in list.iter_mut().enumerate() {
            (b.count, b.last_run) = stats.get(&b.stat()).copied().unwrap_or_default();
            tx.execute("INSERT INTO final_items(id,name,abbr,path,args,workdir,hotkey,desc,kind,srcId,luaRef,extPlugin,extCmdId) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",params![i+1,b.name,keywords(b),b.path,b.args,b.work,b.key,b.desc,(b.id==0)as i32,b.id,b.lua,b.plugin,b.callback])?;
        }
        for index in ["final_items_fts", "final_items_fts_abbr"] {
            tx.execute(
                &format!("INSERT INTO {index}({index}) VALUES('rebuild')"),
                [],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    pub fn record(&mut self, b: &Item, q: &str, p: &str, c: &Ini) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute("INSERT INTO cmd_stats VALUES(?,1,unixepoch()) ON CONFLICT(key) DO UPDATE SET count=count+1,last_run=unixepoch()",[b.stat()])?;
        if c.on("RememberFavourite") && !q.is_empty() {
            tx.execute(
                "INSERT OR REPLACE INTO favourites VALUES(?,?)",
                params![q.chars().take(1).collect::<String>(), b.name],
            )?;
        }
        if !p.is_empty() {
            tx.execute(
                "INSERT OR REPLACE INTO param_history VALUES(?,unixepoch())",
                [p],
            )?;
            tx.execute("DELETE FROM param_history WHERE rowid NOT IN (SELECT rowid FROM param_history ORDER BY rowid DESC LIMIT ?)",[c.num("ParamHistoryLimit").max(0)])?;
        }
        tx.commit()?;
        Ok(())
    }
}
impl Db {
    pub fn search(
        &self,
        all: &[Item],
        q: &str,
        c: &Ini,
        fav: &str,
        custom: impl Fn(&Item) -> Option<bool>,
    ) -> Result<Vec<Item>> {
        let mode = c.num("CompareMode");
        let mut v: Vec<Item> = if q.is_empty() {
            all.to_vec()
        } else if mode == 2 {
            all.iter()
                .filter(|a| custom(a).unwrap_or(false))
                .cloned()
                .collect()
        } else {
            let quote = |x: &str| x.replace('"', "\"\"");
            let escape = |x: &str| {
                x.replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            };
            let (sql, arg) = if q.is_ascii() {
                let s = q.replace([' ', '\t'], "").to_ascii_lowercase();
                if mode == 1 {
                    (
                        "SELECT rowid FROM final_items_fts_abbr WHERE final_items_fts_abbr MATCH ? ORDER BY rowid",
                        format!("abbr:\"{}\"*", quote(&s)),
                    )
                } else {
                    (
                        "SELECT id FROM final_items WHERE abbr LIKE ? ESCAPE '\\' ORDER BY id",
                        format!("%{}%", escape(&s)),
                    )
                }
            } else if mode == 1 || q.chars().count() < 3 {
                (
                    "SELECT id FROM final_items WHERE name LIKE ?1 ESCAPE '\\' OR path LIKE ?1 ESCAPE '\\' ORDER BY id",
                    format!("{}{}%", if mode == 1 { "" } else { "%" }, escape(q)),
                )
            } else {
                (
                    "SELECT rowid FROM final_items_fts WHERE final_items_fts MATCH ? ORDER BY rowid",
                    format!("\"{}\"", quote(q)),
                )
            };
            let mut st = self.0.prepare(sql)?;
            let mut out = vec![];
            for id in st.query_map([arg], |r| r.get::<_, usize>(0))? {
                if let Some(x) = all.get(id?.wrapping_sub(1)) {
                    out.push(x.clone())
                }
            }
            let fuzzy = mode == 0
                && c.on("FuzzySearch")
                && q.chars().count() >= 3
                && !q.contains([' ', ':', '/', '\\']);
            let needle = q.to_lowercase();
            let mut seen = out.iter().map(Item::stat).collect::<HashSet<_>>();
            for x in all {
                if !x.alias.is_empty()
                    && x.alias.split('|').any(|v| {
                        if mode == 1 {
                            v.trim().to_lowercase().starts_with(&needle)
                        } else {
                            v.to_lowercase().contains(&needle)
                        }
                    })
                    && seen.insert(x.stat())
                {
                    out.push(x.clone())
                }
            }
            if fuzzy {
                for x in all {
                    if ((x.indexed && subsequence(&x.name.to_lowercase(), &needle))
                        || (!x.name.is_ascii()
                            && keywords(x)
                                .split_whitespace()
                                .any(|token| subsequence(token, &needle))))
                        && seen.insert(x.stat())
                    {
                        out.push(x.clone());
                    }
                }
            }
            out
        };
        if !fav.is_empty() {
            if let Some(i) = v.iter().position(|a| a.name == fav) {
                let a = v.remove(i);
                v.insert(0, a)
            }
        }
        let now = timestamp() as i64;
        let smart = c.on("SmartRank") && c.on("OrderByFrequency");
        v.sort_by_cached_key(|a| {
            (
                !a.pinned,
                !a.alias
                    .split('|')
                    .any(|v| !q.is_empty() && v.trim().eq_ignore_ascii_case(q)),
                c.on("OrderByPre")
                    && !q.is_empty()
                    && !crate::matches(&a.name, q, 1)
                    && !crate::matches(&a.path, q, 1),
                std::cmp::Reverse(if smart {
                    a.count
                        .saturating_add(match now.saturating_sub(a.last_run) {
                            ..=86400 => 3,
                            86401..=604800 => 1,
                            _ => 0,
                        })
                } else if c.on("OrderByFrequency") {
                    a.count
                } else {
                    0
                }),
                std::cmp::Reverse(if smart { a.last_run } else { 0 }),
            )
        });
        Ok(v)
    }
}
pub fn gesture(s: &str) -> String {
    s.to_ascii_uppercase()
        .chars()
        .filter_map(|x| match x {
            '↑' | 'U' => Some('U'),
            '↓' | 'D' => Some('D'),
            '←' | 'L' => Some('L'),
            '→' | 'R' => Some('R'),
            _ => None,
        })
        .take(8)
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persistence() {
        let mut db = Db::open(Path::new(":memory:")).unwrap();
        let cfg = Ini::config("RememberFavourite=1");
        let a = import(
            "[cmds/1]\nname=记事本\ncmd=notepad.exe:::hello\nkey=A-R\n[dirs/2]\npath=test\nsub=-1",
        );
        assert_eq!(a, import(&export(&a)));
        db.save(&a).unwrap();
        let mut v = db.load().unwrap();
        assert_eq!(v.len(), 2);
        db.rebuild(&mut v).unwrap();
        db.record(&v[0], "jsb", "test", &cfg).unwrap();
        db.rebuild(&mut v).unwrap();
        assert_eq!(v[0].count, 1);
        assert_eq!(
            db.0.query_row(
                "SELECT count(*) FROM final_items_fts_abbr WHERE final_items_fts_abbr MATCH 'jsb'",
                [],
                |r| r.get::<_, i32>(0)
            )
            .unwrap(),
            1
        );
    }
    #[test]
    fn everything_search_terms_are_not_launch_arguments() {
        let mut item = Item::file("ALM Space3617.cmd");
        assert_eq!(item.launch_args("cmd one two", None), "one two");
        item.from_everything = true;
        for query in ["e:ALM Space3617.cmd", "ALM Space3617"] {
            let args = item.launch_args(query, None);
            assert_eq!(item.prepare(&args, "", "", 0).1, "");
        }
        assert_eq!(
            item.launch_args("", Some("ALM Space3617.cmd>> one two")),
            "one two"
        );
    }
    #[test]
    fn prep() {
        let a = Item {
            path: "?@>+|a.exe".into(),
            args: "{%p+} {%wt} {%wd} {%c}".into(),
            ..Item::default()
        };
        assert!(a.required());
        assert_eq!(
            a.prepare("p", "c", "t", 9),
            ("a.exe".into(), "p t 9 c".into(), "?@>+|".into())
        )
    }
}

pub fn key(s: &str) -> Option<(u32, u32)> {
    let s = s.to_ascii_uppercase();
    let mut a: Vec<_> = s
        .split(['+', '-'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .take(8)
        .collect();
    let k = a.pop()?;
    let mut m = 0;
    for x in a {
        m |= match x {
            "CTRL" | "C" | "CONTROL" => 2,
            "A" | "ALT" => 1,
            "WIN" | "W" | "M" => 8,
            "SHIFT" | "S" => 4,
            _ => return None,
        }
    }
    let vk = match k {
        "SPACE" => 32,
        "ENTER" | "RETURN" => 13,
        "ESC" | "ESCAPE" => 27,
        "TAB" => 9,
        "BACK" | "BACKSPACE" => 8,
        "DEL" | "DELETE" => 46,
        "HOME" => 36,
        "END" => 35,
        "PAGEUP" | "PGUP" => 33,
        "PAGEDOWN" | "PGDN" => 34,
        "LEFT" | "←" => 37,
        "UP" | "↑" => 38,
        "RIGHT" | "→" => 39,
        "DOWN" | "↓" => 40,
        "INS" | "INSERT" => 45,
        "SNAPSHOT" | "PRINTSCREEN" => 44,
        "PAUSE" => 19,
        "NUMLOCK" => 144,
        "CAPSLOCK" => 20,
        x if x.len() == 1 && x.as_bytes()[0].is_ascii_alphanumeric() => x.as_bytes()[0] as u32,
        x if x.starts_with('F') => {
            111 + x[1..]
                .parse::<u32>()
                .ok()
                .filter(|x| (1..=24).contains(x))?
        }
        x if x.starts_with("NUMPAD") => 96 + x[6..].parse::<u32>().ok().filter(|x| *x < 10)?,
        x => x.strip_prefix("KEY")?.parse().ok()?,
    };
    Some((m, vk))
}
#[cfg(test)]
mod regressions {
    use super::*;
    #[test]
    fn indexed_search_and_sort() -> Result<()> {
        let mut db = Db::open(Path::new(":memory:"))?;
        let mut a = vec![
            Item::file("我的记事本"),
            Item::file("记事本"),
            Item::file("记事本二"),
            Item::file("工具箱"),
        ];
        a[3].path = "中文目录/工具箱".into();
        db.save(&a)?;
        let mut a = db.load()?;
        db.rebuild(&mut a)?;
        let c = Ini::config("RememberFavourite=1\nParamHistoryLimit=2");
        for s in ["aaa", "bbb", "ccc"] {
            db.record(&a[0], "jsb", s, &c)?;
        }
        db.record(&a[2], "jsb", "bbb", &c)?;
        db.rebuild(&mut a)?;
        assert_eq!(
            db.search(&a, "jsb", &c, "", |_| None)?
                .iter()
                .map(|x| x.name.as_str())
                .collect::<Vec<_>>(),
            ["记事本二", "记事本", "我的记事本"]
        );
        assert_eq!(db.search(&a, "记事本", &c, "", |_| None)?.len(), 3);
        assert_eq!(db.search(&a, "目录", &c, "", |_| None)?.len(), 1);
        assert_eq!(
            db.search(&a, "jsb", &Ini::config("CompareMode=1"), "", |_| None)?
                .len(),
            2
        );
        assert_eq!(
            db.search(&a, "!", &Ini::config("CompareMode=2"), "", |x| Some(
                x.name == "工具箱"
            ))?
            .len(),
            1
        );
        assert_eq!(db.search(&a, "%", &c, "", |_| None)?.len(), 0);
        assert_eq!(
            db.0.query_row("SELECT count(*) FROM param_history", [], |r| r
                .get::<_, u32>(0))?,
            2
        );
        assert_eq!(
            db.0.query_row("SELECT name FROM favourites WHERE prefix='j'", [], |r| {
                r.get::<_, String>(0)
            })?,
            "记事本二"
        );
        Ok(())
    }
    #[test]
    fn rollback_and_ids() -> Result<()> {
        let mut db = Db::open(Path::new(":memory:"))?;
        db.save(&[Item::file("1"), Item::file("2")])?;
        let mut a = db.load()?;
        assert!(db.save(&[a[0].clone(), a[0].clone()]).is_err());
        assert_eq!(a, db.load()?);
        a.reverse();
        db.save(&a)?;
        assert_eq!(a, db.load()?);
        db.record(&a[0], "", "", &Ini::config(""))?;
        db.save(&[])?;
        db.save(&[Item::file("3")])?;
        assert!(db.load()?[0].id > a[0].id);
        Ok(())
    }
    #[test]
    fn legacy() {
        let v = import(
            "[dirs]\nsub=-1\ninclude=*.exe|*.cmd\n[dirs/0]\npath=*%Programs%|%Desktop%\n[cmds/1]\ncmd=\"C:\\Program Files\\tool.exe\" -foo\nname=工具",
        );
        assert_eq!(v[0].depth, -1);
        assert_eq!(v[1].args, "-foo");
        assert_eq!(v, import(&export(&v)));
        assert_eq!(
            import("0||例子|测试|cmd.exe /c echo 1")[0].args,
            "/c echo 1"
        );
        assert_eq!(split("https://example.invalid/file name").1, "");
    }
    #[test]
    fn directory() -> Result<()> {
        let d = std::env::temp_dir().join(format!("alm-test-{}", std::process::id()));
        fs::create_dir_all(d.join("child"))?;
        for p in ["a.cmd", "b.cmd", "child/c.exe", "child/d.txt"] {
            fs::write(d.join(p), [])?
        }
        let rule = Item {
            dir: true,
            depth: -1,
            inc: "*.cmd|*.exe".into(),
            exc: "b*".into(),
            path: format!("*{}|{}", d.display(), d.display()),
            ..Item::default()
        };
        let mut names: Vec<_> = index(&[rule], &Ini::config(""))
            .into_iter()
            .map(|x| x.name)
            .collect();
        names.sort();
        assert_eq!(names, ["a.cmd", "c.exe"]);
        Ok(())
    }
}

pub fn timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub(crate) fn keywords(a: &Item) -> String {
    use pinyin::ToPinyin;
    let mut keys = crate::build_tokens(&a.name);
    for text in std::iter::once(a.name.as_str()).chain(a.alias.split('|').filter(|s| !s.is_empty()))
    {
        let mut full = String::new();
        for ch in text.chars() {
            if let Some(p) = ch.to_pinyin() {
                full.push_str(p.plain())
            } else if ch.is_alphanumeric() {
                full.push(ch.to_ascii_lowercase())
            }
        }
        if !full.is_empty() && !keys.contains(&full) {
            keys.push(full)
        }
        if text != a.name {
            keys.extend(crate::build_tokens(text))
        }
    }
    keys.join(" ")
}
fn subsequence(s: &str, q: &str) -> bool {
    let mut chars = s.chars();
    q.chars().all(|ch| chars.any(|v| v == ch))
}
pub fn path_key(s: &str) -> String {
    let s = prefix(s)
        .0
        .trim_matches('"')
        .replace('/', "\\")
        .to_lowercase();
    s.trim_start_matches(r"\\?\")
        .trim_end_matches('\\')
        .to_owned()
}
pub fn append_unique(items: &mut Vec<Item>, more: Vec<Item>) {
    let mut paths: HashSet<_> = items.iter().map(|x| path_key(&x.path)).collect();
    items.extend(more.into_iter().filter(|x| paths.insert(path_key(&x.path))))
}

// Re-evaluate only changed paths, including descendants of renamed directories.
pub fn changed_files(rules: &[Item], changes: &[std::path::PathBuf]) -> Vec<Item> {
    let mut files = vec![];
    for rule in rules.iter().filter(|x| x.dir) {
        for part in rule.path.split('|') {
            let root = expand(part.trim().trim_start_matches('*').trim());
            if root.is_empty() {
                continue;
            }
            for path in changes {
                let Ok(rel) = path.strip_prefix(&root) else {
                    continue;
                };
                let depth = rel.components().count() as i32;
                if depth == 0
                    || rel
                        .components()
                        .any(|x| x.as_os_str().to_string_lossy().starts_with('.'))
                {
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(path) else {
                    continue;
                };
                if meta.is_dir() && (rule.depth < 0 || depth <= rule.depth) {
                    scan(
                        path,
                        rule,
                        if rule.depth < 0 {
                            -1
                        } else {
                            rule.depth - depth
                        },
                        &mut files,
                    )
                } else if meta.is_file() && (rule.depth < 0 || depth <= rule.depth + 1) {
                    let mut a = Item::file(&path.to_string_lossy());
                    if (rule.inc.is_empty() || mask(&a.name, &rule.inc))
                        && !mask(&a.name, &rule.exc)
                    {
                        a.indexed = true;
                        files.push(a)
                    }
                }
            }
        }
    }
    files
}
impl Db {
    // Keep rowid = vector index + 1. Only rewrite removed slots and the moved tail.
    pub fn patch(
        &mut self,
        all: &mut Vec<Item>,
        changes: &[std::path::PathBuf],
        additions: Vec<Item>,
    ) -> Result<()> {
        let mut dirty = std::collections::BTreeSet::new();
        // Stage only the slots affected by swap_remove. Apply after SQLite commits.
        let mut next = HashMap::new();
        let mut len = all.len();
        let mut seen = HashSet::new();
        let keys: HashSet<_> = changes
            .iter()
            .map(|p| path_key(&p.to_string_lossy()))
            .collect();
        for i in (0..len).rev() {
            if !all[i].indexed {
                continue;
            }
            let key = path_key(&all[i].path);
            if keys.contains(&key)
                || key
                    .match_indices('\\')
                    .any(|(j, _)| keys.contains(&key[..j]))
            {
                dirty.insert(i);
                len -= 1;
                dirty.insert(len);
                if len != i {
                    let tail = next.remove(&len).unwrap_or_else(|| all[len].clone());
                    next.insert(i, tail);
                }
            } else {
                seen.insert(key);
            }
        }
        for x in additions {
            if seen.insert(path_key(&x.path)) {
                dirty.insert(len);
                next.insert(len, x);
                len += 1;
            }
        }
        let tx = self.0.transaction()?;
        for i in dirty {
            let id = i + 1;
            if i < all.len() {
                tx.execute("INSERT INTO final_items_fts(final_items_fts,rowid,name) SELECT 'delete',id,name FROM final_items WHERE id=?",[id])?;
                tx.execute("INSERT INTO final_items_fts_abbr(final_items_fts_abbr,rowid,abbr) SELECT 'delete',id,abbr FROM final_items WHERE id=?",[id])?;
                tx.execute("DELETE FROM final_items WHERE id=?", [id])?;
            }
            if let Some(b) = next.get_mut(&i) {
                (b.count, b.last_run) = tx
                    .query_row(
                        "SELECT count,coalesce(last_run,0) FROM cmd_stats WHERE key=?",
                        [b.stat()],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap_or_default();
                let abbr = keywords(b);
                tx.execute("INSERT INTO final_items(id,name,abbr,path,args,workdir,hotkey,desc,kind,srcId,luaRef,extPlugin,extCmdId) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",params![id,b.name,abbr,b.path,b.args,b.work,b.key,b.desc,(b.id==0)as i32,b.id,b.lua,b.plugin,b.callback])?;
                tx.execute(
                    "INSERT INTO final_items_fts(rowid,name) VALUES(?,?)",
                    params![id, b.name],
                )?;
                tx.execute(
                    "INSERT INTO final_items_fts_abbr(rowid,abbr) VALUES(?,?)",
                    params![id, abbr],
                )?;
            }
        }
        tx.commit()?;
        all.resize_with(len, Item::default);
        for (i, item) in next {
            all[i] = item;
        }
        Ok(())
    }
}

// VACUUM INTO captures committed WAL changes without copying live journal files.
pub fn backup(dir: &Path, manual: bool) -> Result<()> {
    let root = dir.join("backups");
    fs::create_dir_all(&root)?;
    let now = timestamp();
    let mut copies: Vec<_> = fs::read_dir(&root)?
        .flatten()
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_dir() {
                return None;
            }
            let name = entry.file_name().into_string().ok()?;
            let stamp = name.strip_prefix("auto-")?.parse::<u64>().ok()?;
            entry
                .path()
                .join(".complete")
                .is_file()
                .then_some((stamp, entry.path()))
        })
        .collect();
    copies.sort();
    if !manual
        && copies
            .last()
            .is_some_and(|(stamp, _)| now.saturating_sub(*stamp) < 86400)
    {
        return Ok(());
    }
    let uid = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let dest = root.join(if manual {
        format!("manual-{uid}")
    } else {
        format!("auto-{now}")
    });
    let tmp = root.join(format!(".pending-{uid}"));
    fs::create_dir(&tmp)?;
    for file in fs::read_dir(dir)? {
        let file = file?;
        let p = file.path();
        if file.file_type()?.is_file()
            && !p
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
                .starts_with("wonrun.db")
            && !p.ends_with("WonRun.ini.new")
        {
            fs::copy(&p, tmp.join(file.file_name()))?;
        }
    }
    let db = dir.join("wonrun.db");
    if db.exists() {
        let source = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        source.execute(
            "VACUUM INTO ?",
            [tmp.join("wonrun.db").to_string_lossy().as_ref()],
        )?;
    }
    fs::write(tmp.join(".complete"), b"WonRun v2")?;
    fs::rename(tmp, dest)?;
    if !manual {
        for (_, p) in copies.iter().rev().skip(6) {
            if fs::read(p.join(".complete")).ok().as_deref() == Some(b"WonRun v2") {
                for f in fs::read_dir(p)?.flatten() {
                    if f.file_type()?.is_file() {
                        fs::remove_file(f.path())?;
                    }
                }
                let _ = fs::remove_dir(p);
            }
        }
    }
    Ok(())
}
pub fn release_version(url: &str) -> Option<[u32; 3]> {
    let tag = url
        .strip_prefix("https://github.com")
        .unwrap_or(url)
        .strip_prefix("/woncc/won-run/releases/tag/v")?;
    if !tag.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    tag.split('.')
        .map(str::parse)
        .collect::<Result<Vec<_>, _>>()
        .ok()?
        .try_into()
        .ok()
}

/// Import from a closed v0.2.0 installation. Work on a private database copy
/// so SQLite never creates or changes the source's shared memory or journal.
pub fn import_legacy(src: &Path, dir: &Path, db: &mut Db, current: &Ini) -> Result<Ini> {
    let config = Ini::config(&read(src.join("ALMRun.ini"))?);
    anyhow::ensure!(
        !src.join("almrun.db-wal")
            .metadata()
            .is_ok_and(|m| m.len() != 0),
        "请正常退出旧程序再导入"
    );
    let bytes = fs::read(src.join("almrun.db"))?;
    backup(dir, true)?;
    let tmp = dir.join(format!("import-{}-{}.db", std::process::id(), timestamp()));
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    let result = (|| -> Result<Vec<Item>> {
        std::io::Write::write_all(&mut f, &bytes)?;
        drop(f);
        let copy = Db(Connection::open_with_flags(
            &tmp,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?);
        copy.load()
    })();
    fs::remove_file(&tmp)?;
    let mut items = result?;
    for x in &mut items {
        x.id = 0;
        x.key.clear();
    }
    let mut next = current.clone();
    for (k, v) in &config.0.iter().find(|(s, _)| s == "Config").unwrap().1 {
        if !k.ends_with("HotKey")
            && !matches!(
                k.as_str(),
                "AutoRun" | "FastLogin" | "AddToSendTo" | "UseCustomSkin" | "SkinFile"
            )
        {
            next.set("Config", k, v);
        }
    }
    db.save(&items)?;
    Ok(next)
}
