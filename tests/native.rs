use won_run::{keys::*, model::*, quick::*};
#[test]
fn hotkeys() {
    assert_eq!(mac_key("Option+R"), Some((1, 15)));
    assert_eq!(mac_key("alt+l"), Some((1, 37)));
    assert_eq!(win_key("ALT+R"), Some((1, 82)));
}
#[cfg(target_os = "macos")]
#[test]
fn packages_and_local() -> anyhow::Result<()> {
    use std::{fs, time::Duration};
    use won_run::{local::Local, search::*};
    let root = std::env::temp_dir().join(format!("wr-{}-{}", std::process::id(), timestamp()));
    let bundle = root.join("Demo.app/Contents/Resources/zh-Hans.lproj");
    fs::create_dir_all(&bundle)?;
    fs::write(
        bundle.join("InfoPlist.strings"),
        r#""CFBundleDisplayName" = "计算工具";"#,
    )?;
    fs::create_dir_all(root.join("Test.prefPane/Contents"))?;
    std::os::unix::fs::symlink(&root, root.join("loop"))?;
    let mut list = vec![];
    scan(&root, &Item::default(), -1, &mut list);
    assert_eq!(list.len(), 2);
    let demo = list.iter_mut().find(|x| x.name == "计算工具").unwrap();
    demo.alias.push_str("|gg|ff");
    let mut pin = Item::file("gg-tool");
    pin.pinned = true;
    list.push(pin);
    let mut db = Db::open(&root.join("test.db"))?;
    db.rebuild(&mut list)?;
    let c = Ini::config("");
    for q in ["计算工具", "jsgj", "Demo", "Gg", "FF"] {
        let mut v = db.search(&list, q, &c, "", |_| None)?;
        assert_eq!(v[0].name, "计算工具", "{q}");
        if q == "Gg" {
            assert!(matches!(choose(q, &c, &mut v), Some(QuickAction::Alias(_))));
            assert_eq!(v[0].name, "gg-tool")
        }
    }
    assert_eq!(expand("~/Public"), expand("$HOME/Public"));
    let mut c = c;
    c.set("Files", "Roots", root.to_str().unwrap());
    let local = Local::start(&c)?;
    let file = root.join("folder/wrnew012.txt");
    fs::create_dir_all(file.parent().unwrap())?;
    let find = |term: &str| -> anyhow::Result<Vec<String>> {
        let mut reply = Reply::default();
        local.search(&Request::new(term, false, &c), &mut reply)?;
        Ok(reply.paths)
    };
    std::thread::sleep(Duration::from_millis(400));
    fs::write(&file, "sample")?;
    for _ in 0..60 {
        if !find("wrnew012")?.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100))
    }
    assert_eq!(find("wrnew012")?, [file.canonicalize()?.to_string_lossy()]);
    assert!(find("InfoPlist")?.is_empty());
    drop(local);
    drop(db);
    fs::remove_dir_all(root)?;
    Ok(())
}
