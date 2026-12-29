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
    let existing = mgr.open_service(SERVICE, access).ok();
    if let Some(s) = &existing {
        let config = s.query_config()?;
        ensure!(
            Path::new(config.executable_path.to_string_lossy().trim_matches('"')) == bin,
            "同名服务的路径不匹配"
        );
        if op == "--start" {
            s.start::<&str>(&[])?;
            return Ok(());
        }
        if s.query_status()?.current_state != ServiceState::Stopped {
            s.stop()?;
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
        }
        if op == "--stop" {
            return Ok(());
        }
    } else {
        ensure!(op == "--install", "尚未安装服务");
        fs::create_dir(&dir)?;
    }
    for p in [&dir, &cache] {
        if p.exists() {
            ensure!(fs::symlink_metadata(p)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0);
        }
    }
    if op == "--uninstall" || op == "--rebuild" {
        for f in fs::read_dir(&cache)? {
            let p = f?.path();
            if matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("wri" | "partial")
            ) {
                fs::remove_file(p)?;
            }
        }
        if op == "--uninstall" {
            existing.unwrap().delete()?;
            fs::remove_file(bin)?;
            fs::remove_dir(cache)?;
            fs::remove_file(dir.join("drives"))?;
            fs::remove_dir(dir)?;
            return Ok(());
        }
    }
    if op == "--install" {
        if !cache.exists() {
            fs::create_dir(&cache)?;
        }
        let acl = std::process::Command::new(
            std::env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap()
                .join("System32/icacls.exe"),
        )
        .arg(&cache)
        .args([
            "/inheritance:r",
            "/grant:r",
            "*S-1-5-18:(OI)(CI)F",
            "*S-1-5-32-544:(OI)(CI)F",
        ])
        .status()?;
        ensure!(acl.success(), "无法保护索引目录");
        fs::copy(std::env::current_exe()?, dir.join("next.exe"))?;
        fs::rename(dir.join("next.exe"), &bin)?;
        fs::write(
            dir.join("drives"),
            std::env::args()
                .nth(2)
                .unwrap_or_default()
                .chars()
                .filter(char::is_ascii_alphabetic)
                .collect::<String>()
                .to_ascii_uppercase(),
        )?;
    }
    let s = if let Some(s) = existing {
        s
    } else {
        mgr.create_service(
            &ServiceInfo {
                name: SERVICE.into(),
                display_name: "WonRun · NTFS 文件索引".into(),
                service_type: ServiceType::OWN_PROCESS,
                start_type: ServiceStartType::AutoStart,
                error_control: ServiceErrorControl::Normal,
                executable_path: bin,
                launch_arguments: vec![],
                dependencies: vec![],
                account_name: None,
                account_password: None,
            },
            access,
        )?
    };
    s.start::<&str>(&[])?;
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
    let drives = fs::read_to_string(home()?.join("drives"))?;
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
        thread::spawn(move || volume::watch(v, root, slot));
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
            loop {
                if unsafe {
                    ConnectNamedPipe(h, std::ptr::null_mut()) != 0
                        || GetLastError() == ERROR_PIPE_CONNECTED
                } {
                    let _ = respond(&mut file, &slots);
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
