use anyhow::Result;
use std::{fs, path::Path};
use won_run::model::*;
#[test]
fn migration_preserves_custom_delay_and_unknown_keys() {
    for (input, expected) in [
        ("", 120),
        ("[everything]\nDebounceMs=500", 120),
        ("[everything]\nDebounceMs=350", 350),
        ("ConfigVersion=2\n[everything]\nDebounceMs=500", 500),
    ] {
        let c = Ini::config(&format!("{input}\n[custom]\nkeep=hello"));
        assert_eq!(c.num("everything/DebounceMs"), expected);
        assert_eq!(Ini::config(&c.dump()).get("custom/keep"), "hello");
        assert_eq!(Ini::config(&c.dump()).dump(), c.dump());
    }
}
#[test]
fn unique_append_keeps_local_and_arguments() {
    let mut local = vec![Item::file(r#"@"C:\Tools\Demo.exe""#)];
    append_unique(
        &mut local,
        vec![
            Item::file("c:/tools/demo.EXE"),
            Item::file("D:/A"),
            Item::file("d:/a"),
        ],
    );
    assert_eq!(local.len(), 2);
    assert_eq!(local[1].path, "D:/A");
}
#[test]
fn stable_release_urls_only() {
    let base = "https://github.com/woncc/won-run/releases/tag/v";
    assert_eq!(release_version(&format!("{base}0.10.1")), Some([0, 10, 1]));
    for bad in ["0.2", "0.2.1-beta", "1.0.0.exe", "1.0.0/"] {
        assert!(release_version(&format!("{base}{bad}")).is_none())
    }
    assert_eq!(release_version("https://example.org/v1.0.0"), None);
}
#[test]
fn pin_alias_recency_and_full_pinyin() -> Result<()> {
    let mut db = Db::open(Path::new(":memory:"))?;
    let mut items = vec![Item::file("记事本"), Item::file("文档"), Item::file("文件")];
    items[0].alias = "memo|速记".into();
    items[0].pinned = true;
    assert_eq!(import(&export(&items)), items);
    db.save(&items)?;
    let mut items = db.load()?;
    db.rebuild(&mut items)?;
    let c = Ini::config("");
    items[1].count = 2;
    items[2].count = 1;
    items[2].last_run = timestamp() as i64;
    for q in ["memo", "速记", "jishiben", "jsb"] {
        assert_eq!(db.search(&items, q, &c, "", |_| None)?[0].name, "记事本");
    }
    let sorted = db.search(&items, "", &c, "", |_| None)?;
    assert!(sorted[0].pinned);
    assert_eq!(sorted[1].name, "文件");
    assert_eq!(
        db.search(&items, "", &Ini::config("SmartRank=0"), "", |_| None)?[1].name,
        "文档"
    );
    Ok(())
}
#[test]
fn incremental_rename_remove_and_fts_consistency() -> Result<()> {
    let root =
        std::env::temp_dir().join(format!("alm-index-{}-{}", std::process::id(), timestamp()));
    fs::create_dir_all(root.join("old"))?;
    fs::write(root.join("old/测试文件.cmd"), [])?;
    fs::write(root.join("skip.exe"), [])?;
    let rules = [Item {
        dir: true,
        path: format!("*{}", root.display()),
        inc: "*.cmd".into(),
        depth: -1,
        ..Item::default()
    }];
    let mut db = Db::open(Path::new(":memory:"))?;
    let c = Ini::config("");
    let mut files = index(&rules, &c);
    files.push(Item::file("保留命令"));
    db.rebuild(&mut files)?;
    assert_eq!(db.search(&files, "ceshi", &c, "", |_| None)?.len(), 1);
    fs::rename(root.join("old"), root.join("new"))?;
    fs::write(root.join("example.cmd"), [])?;
    let paths = [
        root.join("old"),
        root.join("new"),
        root.join("example.cmd"),
        root.join("skip.exe"),
    ];
    db.patch(&mut files, &paths, changed_files(&rules, &paths))?;
    assert_eq!(files.len(), 3);
    assert_eq!(
        db.search(&files, "xpl", &c, "", |_| None)?[0].name,
        "example.cmd"
    );
    assert!(
        db.search(&files, "测试文", &c, "", |_| None)?[0]
            .path
            .contains("new")
    );
    fs::remove_dir_all(&root)?;
    db.patch(&mut files, &paths, changed_files(&rules, &paths))?;
    assert_eq!(files.len(), 1);
    assert_eq!(db.search(&files, "保留命", &c, "", |_| None)?.len(), 1);
    for t in ["final_items_fts", "final_items_fts_abbr"] {
        db.0.execute_batch(&format!(
            "INSERT INTO {t}({t},rank) VALUES('integrity-check',1)"
        ))?;
    }
    Ok(())
}
#[test]
fn live_wal_backup_and_old_database() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "alm-snapshot-{}-{}",
        std::process::id(),
        timestamp()
    ));
    fs::create_dir_all(&dir)?;
    let p = dir.join("wonrun.db");
    let old = rusqlite::Connection::open(&p)?;
    old.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE items(id INTEGER PRIMARY KEY,kind INTEGER,sortId INTEGER,name TEXT,path TEXT,workdir TEXT,args TEXT,desc TEXT,abbr TEXT,hotkey TEXT,gesture TEXT,sub INTEGER,include TEXT,exclude TEXT); INSERT INTO items(id,kind,name) VALUES(1,0,'old')")?;
    fs::write(dir.join("WonRun.ini"), "old")?;
    backup(&dir, false)?;
    backup(&dir, false)?;
    drop(old);
    let mut copies = fs::read_dir(dir.join("backups"))?;
    let copy = copies.next().unwrap()?.path();
    assert!(copies.next().is_none());
    assert_eq!(read(copy.join("WonRun.ini"))?, "old");
    for p in [p, copy.join("wonrun.db")] {
        let db = Db::open(&p)?;
        let items = db.load()?;
        assert_eq!(items[0].name, "old");
        assert!(!items[0].pinned);
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn launcher_shortcuts_follow_almrun_without_replacing_saved_choices() {
    let defaults = Ini::config("");
    for (name, letter) in [
        ("HotKey", 'R'),
        ("LastItemHotKey", 'L'),
        ("ConfigHotKey", 'C'),
        ("CmdMgrHotKey", 'S'),
        ("ExitHotKey", 'X'),
    ] {
        assert_eq!(
            won_run::keys::win_key(defaults.get(name)),
            Some((1, letter as u32))
        );
    }
    let saved = Ini::config(
        "[Config]
HotKey=Ctrl+Space
LastItemHotKey=
",
    );
    assert_eq!(saved.get("HotKey"), "Ctrl+Space");
    assert_eq!(saved.get("LastItemHotKey"), "");
}

#[test]
fn user_selected_import_keeps_source_and_backs_up_destination() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "wonrun-import-{}-{}",
        std::process::id(),
        timestamp()
    ));
    let source = dir.join("old");
    let target = dir.join("new");
    fs::create_dir_all(&source)?;
    fs::create_dir_all(&target)?;
    let mut old = Db::open(&source.join("almrun.db"))?;
    old.save(&[Item {
        name: "自定义".into(),
        path: "notepad.exe".into(),
        alias: "笔记".into(),
        key: "Alt+R".into(),
        ..Default::default()
    }])?;
    drop(old);
    fs::write(
        source.join("ALMRun.ini"),
        "[Config]\nHotKey=Alt+R\nAutoRun=1\nOpacity=88",
    )?;
    let before = fs::read(source.join("almrun.db"))?;
    let mut current = Db::open(&target.join("wonrun.db"))?;
    current.save(&[Item::file("before.exe")])?;
    let before_command = current.load()?.remove(0);
    current.record(&before_command, "before", "", &Ini::config(""))?;
    // Import must not overwrite the user's chosen shortcut, even when the
    // two applications now ship with the same defaults.
    let mut existing = Ini::config("");
    existing.set("Config", "HotKey", "Ctrl+Alt+W");
    fs::write(target.join("WonRun.ini"), existing.dump())?;
    let cfg = import_legacy(&source, &target, &mut current, &existing)?;
    assert_eq!(cfg.get("HotKey"), "Ctrl+Alt+W");
    assert!(!cfg.on("AutoRun"));
    assert_eq!(cfg.num("Opacity"), 88);
    let command = current.load()?.remove(0);
    assert_ne!(before_command.id, command.id);
    let mut imported = vec![command.clone()];
    current.rebuild(&mut imported)?;
    assert_eq!(imported[0].count, 0);
    assert_eq!(command.alias, "笔记");
    assert!(command.key.is_empty());
    let backup = fs::read_dir(target.join("backups"))?
        .next()
        .unwrap()?
        .path();
    assert_eq!(
        Db::open(&backup.join("wonrun.db"))?.load()?[0].path,
        "before.exe"
    );
    assert_eq!(before, fs::read(source.join("almrun.db"))?);
    assert_eq!(fs::read_dir(source)?.count(), 2);
    drop(current);
    fs::remove_dir_all(dir)?;
    Ok(())
}
