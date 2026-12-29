mod volume;
use anyhow::{Result, bail, ensure};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Path, PathBuf},
    sync::{Arc, RwLock, mpsc},
    thread,
    time::Duration,
};
use volume::Slot;
use windows_service::{
    define_windows_service,
    service::*,
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::*,
};
use windows_sys::Win32::{
    Foundation::*, Security::RevertToSelf, Storage::FileSystem::*, System::Pipes::*,
};
use won_run::{pipe, search::*};

fn home() -> Result<PathBuf> {
    Ok(goz_winfs::program_files_dir()?.join("WonRunIndex"))
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn run() -> Result<()> {
    let op = std::env::args().nth(1).unwrap_or_default();
    if op.is_empty() {
        return Ok(service_dispatcher::start(SERVICE, entry)?);
    }
    ensure!(
        goz_winfs::current_process_is_elevated_admin()?,
        "请以管理员身份管理 WonRun 索引服务"
    );
    if op == "--status" {
        let r = pipe::query(&Request::default())?;
        let age = won_run::model::timestamp().saturating_sub(r.updated);
        let text = if r.updated == 0 {
            r.state
        } else {
            format!(
                "{}\n{} 项 · 最近更新 {} 秒前\n快照 {:.2} MiB",
                r.state,
                r.entries,
                age,
                r.bytes as f64 / 1048576.
            )
        };
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                0,
                wide(&text).as_ptr(),
                wide("WonRun · 高速索引详情").as_ptr(),
                64,
            );
        }
        return Ok(());
    }
    ensure!(
        matches!(
            op.as_str(),
            "--install" | "--uninstall" | "--rebuild" | "--stop" | "--start"
        ),
        "未知操作"
    );
    let dir = home()?;
    let bin = dir.join("WonRunService.exe");
    let cache = dir.join("index");
    let mgr = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let access = ServiceAccess::QUERY_CONFIG
        | ServiceAccess::QUERY_STATUS
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::DELETE
        | ServiceAccess::CHANGE_CONFIG;
    let existing = match mgr.open_service(SERVICE, access) {
        Ok(service) => Some(service),
        Err(windows_service::Error::Winapi(e))
            if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) =>
        {
            None
        }
        Err(e) => return Err(e.into()),
    };
    if let Some(s) = &existing {
        let config = s.query_config()?;
        ensure!(
            Path::new(config.executable_path.to_string_lossy().trim_matches('"')) == bin,
            "同名服务的路径不匹配"
        );
    }
    let info = |start_type| ServiceInfo {
        name: SERVICE.into(),
        display_name: "WonRun · NTFS 文件索引".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type,
        error_control: ServiceErrorControl::Normal,
        executable_path: bin.clone(),
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    };
    if !dir.try_exists()? {
        if op == "--uninstall" && existing.is_none() {
            return Ok(());
        }
        ensure!(op == "--install", "尚未安装服务");
        fs::create_dir(&dir)?;
    }
    check_node(&dir)?;
    if existing.is_none() {
        ensure!(
            matches!(op.as_str(), "--install" | "--uninstall"),
            "尚未安装服务"
        );
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            ensure!(
                matches!(
                    entry.file_name().to_str(),
                    Some("WonRunService.exe" | "index" | "next.exe" | "drives" | "drives.new")
                ),
                "服务目录包含未知文件"
            );
        }
    }
    protect(&dir)?;
    if cache.try_exists()? {
        check_node(&cache)?;
        protect(&cache)?;
        for entry in fs::read_dir(&cache)? {
            let path = entry?.path();
            check_node(&path)?;
            ensure!(matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("wri" | "partial")
            ));
            protect(&path)?;
        }
    }
    let next = dir.join("next.exe");
    let drives = dir.join("drives");
    let tmp = dir.join("drives.new");
    for p in [&bin, &next, &drives, &tmp] {
        if p.symlink_metadata().is_ok() {
            check_node(p)?;
        }
    }
    if let Some(s) = &existing {
        if op == "--start" {
            s.change_config(&info(ServiceStartType::AutoStart))?;
            s.start::<&str>(&[])?;
            return Ok(());
        }
        let before = s.query_status()?;
        if before.current_state != ServiceState::Stopped {
            // SCM can report STOPPED while Windows still maps the executable.
            // Wait for this exact process before replacing or removing its image.
            use std::os::windows::io::OwnedHandle;
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
            };
            let pid = before
                .process_id
                .ok_or_else(|| anyhow::anyhow!("服务正在切换状态，请稍后重试"))?;
            let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            if raw == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let process = unsafe { OwnedHandle::from_raw_handle(raw as _) };
            if before.current_state != ServiceState::StopPending {
                s.stop()?;
            }
            for _ in 0..100 {
                if s.query_status()?.current_state == ServiceState::Stopped {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
            ensure!(
                s.query_status()?.current_state == ServiceState::Stopped,
                "服务仍在停止"
            );
            {
                ensure!(
                    unsafe { WaitForSingleObject(process.as_raw_handle() as isize, 5000) }
                        == WAIT_OBJECT_0,
                    "请等待旧进程退出后重试"
                );
            }
        }
        if op == "--stop" {
            s.change_config(&info(ServiceStartType::OnDemand))?;
            return Ok(());
        }
    }
    if op == "--uninstall" || op == "--rebuild" {
        if cache.try_exists()? {
            for f in fs::read_dir(&cache)? {
                fs::remove_file(f?.path())?;
            }
        }
        if op == "--uninstall" {
            for p in [&bin, &next, &drives, &tmp] {
                if p.try_exists()? {
                    fs::remove_file(p)?;
                }
            }
            if cache.try_exists()? {
                fs::remove_dir(cache)?
            }
            if let Some(s) = existing {
                s.delete()?
            }
            fs::remove_dir(dir)?;
            return Ok(());
        }
    }
    if !cache.try_exists()? {
        fs::create_dir(&cache)?;
        protect(&cache)?
    }
    if op == "--install" {
        for p in [&next, &tmp] {
            if p.try_exists()? {
                fs::remove_file(p)?;
            }
        }
        let letters = std::env::args().nth(2).unwrap_or_default();
        ensure!(
            letters.chars().all(|x| x.is_ascii_alphabetic()),
            "盘符格式错误"
        );
        fs::write(&tmp, letters.to_ascii_uppercase())?;
        let mut from = File::open(std::env::current_exe()?)?;
        let mut to = File::create_new(&next)?;
        std::io::copy(&mut from, &mut to)?;
        to.sync_all()?;
        drop(to);
        protect(&next)?;
        fs::rename(&next, &bin)?;
        fs::rename(tmp, drives)?;
    }
    let s = if let Some(s) = existing {
        if op == "--install" {
            s.change_config(&info(ServiceStartType::AutoStart))?;
        }
        s
    } else {
        mgr.create_service(&info(ServiceStartType::AutoStart), access)?
    };
    s.update_failure_actions(ServiceFailureActions {
        reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(3600)),
        reboot_msg: None,
        command: None,
        actions: Some(vec![
            ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(3),
            },
            ServiceAction {
                action_type: ServiceActionType::None,
                delay: Duration::ZERO,
            },
        ]),
    })?;
    s.start::<&str>(&[])?;
    Ok(())
}

fn check_node(p: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(p)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "拒绝重解析点"
    );
    Ok(())
}
fn protect(path: &Path) -> Result<()> {
    use windows_sys::Win32::Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, *,
    };
    let mut sd = std::ptr::null_mut();
    unsafe {
        ensure!(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)").as_ptr(),
                1,
                &mut sd,
                std::ptr::null_mut()
            ) != 0
        );
        let ok = SetFileSecurityW(
            wide(&path.to_string_lossy()).as_ptr(),
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            sd,
        );
        let error = std::io::Error::last_os_error();
        LocalFree(sd as _);
        if ok == 0 {
            return Err(error.into());
        }
    }
    Ok(())
}
define_windows_service!(entry, service_main);
fn service_main(_: Vec<OsString>) {
    let (tx, rx) = mpsc::channel();
    let Ok(handle) = service_control_handler::register(SERVICE, move |event| {
        match event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = tx.send(());
            }
            ServiceControl::Interrogate => (),
            _ => return ServiceControlHandlerResult::NotImplemented,
        }
        ServiceControlHandlerResult::NoError
    }) else {
        return;
    };
    let mut status = ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    };
    if let Err(_err) = serve() {
        status.exit_code = ServiceExitCode::Win32(1)
    } else {
        let _ = handle.set_service_status(status.clone());
        let _ = rx.recv();
    }
    status.current_state = ServiceState::Stopped;
    status.controls_accepted = ServiceControlAccept::empty();
    let _ = handle.set_service_status(status);
}
fn serve() -> Result<()> {
    goz_winfs::enable_volume_privileges()?;
    // Only in the SCM callback. The installer resolves Program Files via
    // Known Folders, protects the directory and registers the exact image.
    // Do not use the working directory, arguments or an environment override.
    let image = std::env::current_exe()?;
    let dir = image
        .parent()
        .ok_or_else(|| anyhow::anyhow!("服务目录无效"))?;
    ensure!(
        image.is_absolute()
            && image.file_name() == Some("WonRunService.exe".as_ref())
            && dir.file_name() == Some("WonRunIndex".as_ref()),
        "服务映像位置无效"
    );
    let drives_path = dir.join("drives");
    let cache = dir.join("index");
    for node in [dir, &image, &drives_path, &cache] {
        check_node(node)?;
    }
    let drives = fs::read_to_string(drives_path)?;
    let mut slots = vec![];
    for v in goz_winfs::enumerate_volumes()?
        .into_iter()
        .filter(|v| v.is_fixed && v.is_ntfs)
    {
        let Some(root) = v
            .mounts
            .iter()
            .find(|m| m.len() == 3 && (drives.is_empty() || drives.contains(&m[..1])))
            .cloned()
        else {
            continue;
        };
        let slot = Arc::new(RwLock::new(Err(format!("{root} 正在建立索引"))));
        slots.push(slot.clone());
        let cache = cache.clone();
        thread::spawn(move || volume::watch(v, root, slot, &cache));
    }
    let security = goz_winfs::build_pipe_security()?;
    for i in 0..4 {
        let h = unsafe {
            CreateNamedPipeW(
                wide(PIPE).as_ptr(),
                PIPE_ACCESS_DUPLEX
                    | if i == 0 {
                        FILE_FLAG_FIRST_PIPE_INSTANCE
                    } else {
                        0
                    },
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                65536,
                16384,
                1000,
                security.attributes_ptr().cast(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            bail!(std::io::Error::last_os_error())
        }
        let mut file = unsafe { File::from_raw_handle(h as _) };
        let slots = slots.clone();
        thread::spawn(move || {
            let Ok(io) = goz_winfs::current_thread_io_handle() else {
                return;
            };
            let (started, rx) = mpsc::channel::<()>();
            let (finished, done) = mpsc::channel::<()>();
            thread::spawn(move || {
                while rx.recv().is_ok() {
                    while matches!(
                        done.recv_timeout(Duration::from_secs(4)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        let _ = goz_winfs::cancel_synchronous_io(&io);
                    }
                }
            });
            loop {
                if unsafe {
                    ConnectNamedPipe(h, std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                } {
                    let _ = started.send(());
                    let _ = respond(&mut file, &slots);
                    let _ = finished.send(());
                }
                unsafe {
                    DisconnectNamedPipe(h);
                }
            }
        });
    }
    Ok(())
}
struct Impersonation;
impl Drop for Impersonation {
    fn drop(&mut self) {
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort()
        }
    }
}
fn respond(f: &mut File, slots: &[Slot]) -> Result<()> {
    let q: Request = pipe::receive(f, 12288)?;
    ensure!(q.text.len() <= 1024 && q.exclude.len() <= 128);
    use std::os::windows::io::AsHandle;
    let admin = goz_winfs::pipe_client_is_elevated_admin(f.as_handle()).unwrap_or(false);
    ensure!(unsafe { ImpersonateNamedPipeClient(f.as_raw_handle() as isize) } != 0);
    let guard = Impersonation;
    let mut out = Reply::default();
    let mut states = vec![];
    let mut dirs = std::collections::HashMap::new();
    for slot in slots {
        let state = slot.read().unwrap();
        match &*state {
            Ok(db) => {
                states.push(format!(
                    "{} {}",
                    db.root,
                    if db.restored {
                        "增量恢复"
                    } else {
                        "正常"
                    }
                ));
                if let Err(e) = db.search(&q, &mut out, |path, id, _| {
                    readable(path, id, &mut dirs).is_ok()
                }) {
                    states.push(e.to_string())
                }
            }
            Err(e) => states.push(e.clone()),
        }
    }
    if slots.is_empty() {
        states.push("没有可用的 NTFS 卷，请选普通模式".into())
    }
    out.state = states.join(" · ");
    drop(dirs);
    drop(guard);
    if !admin {
        out.entries = 0;
        out.updated = 0;
        out.bytes = 0;
    }
    pipe::send(f, &out)?;
    unsafe {
        FlushFileBuffers(f.as_raw_handle() as isize);
    }
    Ok(())
}
fn readable(
    path: &str,
    id: u64,
    dirs: &mut std::collections::HashMap<PathBuf, File>,
) -> Result<()> {
    // Hold verified ancestors without FILE_SHARE_DELETE during the request.
    let full = PathBuf::from(format!(r"\\?\{path}"));
    let open = |p: &Path| -> Result<(File, u64)> {
        let f = OpenOptions::new()
            .access_mode(FILE_READ_DATA | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(p)?;
        let mut info = unsafe { std::mem::zeroed::<BY_HANDLE_FILE_INFORMATION>() };
        ensure!(unsafe { GetFileInformationByHandle(f.as_raw_handle() as isize, &mut info) } != 0);
        ensure!(info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0);
        Ok((
            f,
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ))
    };
    for p in full
        .ancestors()
        .skip(1)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if !dirs.contains_key(p) {
            dirs.insert(p.to_owned(), open(p)?.0);
        }
    }
    ensure!(open(&full)?.1 == id);
    Ok(())
}
