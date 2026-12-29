// Shell extensions and the app resolver can stay mapped for the entire
// lifetime of their caller. Keep them off the drawing thread and release
// them after a burst of cache misses.
use super::*;
use std::{
    io::{BufRead, Read, Write},
    process::{Command, Stdio},
    sync::{
        OnceLock, Weak,
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

pub(super) const MODE: &str = "--wonrun-icons";

#[derive(Default)]
struct Icon(isize);

impl Drop for Icon {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe {
                DestroyIcon(self.0);
            }
        }
    }
}

unsafe fn extract(path: &str) -> Icon {
    let mut info: SHFILEINFOW = zeroed();
    SHGetFileInfoW(
        w(path).as_ptr(),
        0,
        &mut info,
        size_of::<SHFILEINFOW>() as u32,
        SHGFI_ICON | SHGFI_SMALLICON,
    );
    Icon(info.hIcon)
}

pub(super) unsafe fn serve() {
    windows_sys::Win32::System::Com::CoInitializeEx(null(), 2);
    let mut out = std::io::stdout().lock();
    let mut current = Icon::default();
    for line in std::io::stdin()
        .lock()
        .lines()
        .map_while(std::result::Result::ok)
    {
        // The next request acknowledges that CopyIcon finished.
        current = extract(&line);
        if out
            .write_all(&current.0.to_le_bytes())
            .and_then(|_| out.flush())
            .is_err()
        {
            break;
        }
    }
    drop(current);
    windows_sys::Win32::System::Com::CoUninitialize();
}

type Request = (String, HWND, Weak<OnceLock<Icon>>);
thread_local! {
    static QUEUE: Sender<Request> = {
        let (tx,rx) = mpsc::channel();
        std::thread::spawn(move || unsafe { run(rx) });
        tx
    };
}

unsafe fn run(rx: Receiver<Request>) {
    while let Ok(mut request) = rx.recv() {
        let mut child = std::env::current_exe()
            .and_then(|exe| {
                Command::new(exe)
                    .arg(MODE)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
            })
            .ok();
        loop {
            let (path, window, slot) = request;
            // Skip stale requests after a cache eviction or file change.
            if let Some(slot) = slot.upgrade() {
                let icon = child
                    .as_mut()
                    .and_then(|p| {
                        writeln!(p.stdin.as_mut()?, "{path}").ok()?;
                        let mut bytes = [0; size_of::<isize>()];
                        p.stdout.as_mut()?.read_exact(&mut bytes).ok()?;
                        let handle = isize::from_le_bytes(bytes);
                        if handle == 0 {
                            return Some(Icon::default());
                        }
                        let copy = CopyIcon(handle);
                        (copy != 0).then_some(Icon(copy))
                    })
                    .unwrap_or_else(|| extract(&path));
                let _ = slot.set(icon);
                PostMessageW(window, WM_APP + 25, 0, 0);
            }
            // Reuse the shell cache across successive keystrokes and short pauses.
            let Ok(next) = rx.recv_timeout(Duration::from_millis(1600)) else {
                break;
            };
            request = next;
        }
        if let Some(mut p) = child {
            // wait closes stdin, releasing the last handle and the shell DLLs.
            let _ = p.wait();
        }
    }
}

#[derive(Default)]
pub(super) struct Entry(Arc<OnceLock<Icon>>);
impl Entry {
    pub(super) fn load(path: &str, window: HWND) -> Self {
        let p = prefix(path).0;
        let entry = Self::default();
        if !p.is_empty()
            && !p.starts_with(r"\\")
            && !p.contains("://")
            && !p.contains(['\r', '\n'])
            && Path::new(p).is_file()
        {
            QUEUE.with(|q| {
                let _ = q.send((p.to_owned(), window, Arc::downgrade(&entry.0)));
            });
        }
        entry
    }
    pub(super) fn get(&self) -> isize {
        self.0.get().map_or(0, |icon| icon.0)
    }
}
