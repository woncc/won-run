use crate::search::*;
use anyhow::{Result, ensure};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsHandle, AsRawHandle},
    },
    time::Duration,
};
use windows_service::{
    service::ServiceAccess,
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::Win32::{Storage::FileSystem::*, System::Pipes::*};

pub fn send<T: serde::Serialize>(f: &mut File, value: &T) -> Result<()> {
    let data = serde_json::to_vec(value)?;
    ensure!(data.len() <= 1_048_576);
    let mut frame = (data.len() as u32).to_le_bytes().to_vec();
    frame.extend(data);
    f.write_all(&frame)?;
    Ok(())
}
pub fn receive<T: serde::de::DeserializeOwned>(f: &mut File, limit: usize) -> Result<T> {
    let mut len = [0; 4];
    f.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    ensure!(n <= limit);
    let mut buf = vec![0; n];
    f.read_exact(&mut buf)?;
    Ok(serde_json::from_slice(&buf)?)
}
pub fn query(q: &Request) -> Result<Reply> {
    let mut f = OpenOptions::new()
        .access_mode(0x12019b)
        .security_qos_flags(SECURITY_IMPERSONATION)
        .open(PIPE)?;
    ensure!(goz_winfs::pipe_server_is_trusted(f.as_handle())?);
    let scm = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let status = scm
        .open_service(SERVICE, ServiceAccess::QUERY_STATUS)?
        .query_status()?;
    let mut pid = 0;
    ensure!(
        unsafe { GetNamedPipeServerProcessId(f.as_raw_handle() as isize, &mut pid) } != 0
            && pid != 0
            && status.process_id == Some(pid)
    );
    send(&mut f, q)?;
    let thread = goz_winfs::current_thread_io_handle()?;
    let (done, wait) = std::sync::mpsc::channel::<()>();
    // A timer is only necessary for a stalled service. Use one shared watchdog.
    ensure!(watchdog().send((thread, wait)).is_ok());
    let reply = receive(&mut f, 1_048_576);
    drop(done);
    reply
}
type Watch = (goz_winfs::ThreadIoHandle, std::sync::mpsc::Receiver<()>);
fn watchdog() -> &'static std::sync::mpsc::Sender<Watch> {
    static TX: std::sync::OnceLock<std::sync::mpsc::Sender<Watch>> = std::sync::OnceLock::new();
    TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Watch>();
        std::thread::spawn(move || {
            for (thread, done) in rx {
                if matches!(
                    done.recv_timeout(Duration::from_secs(4)),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                ) {
                    let _ = goz_winfs::cancel_synchronous_io(&thread);
                }
            }
        });
        tx
    })
}
