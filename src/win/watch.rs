use super::*;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{Storage::FileSystem::*, System::IO::*};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
#[derive(Default)]
pub struct Batch {
    pub paths: HashSet<PathBuf>,
    pub overflow: bool,
    pub plugins: bool,
}
#[derive(Default)]
pub struct Watch {
    pub ready: Option<std::sync::mpsc::Receiver<()>>,
    stop: Option<Arc<Handle>>,
    pending: Arc<Mutex<Batch>>,
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            unsafe {
                SetEvent(stop.0);
            }
        }
    }
}
impl Watch {
    pub fn take(&self) -> Batch {
        std::mem::take(&mut *self.pending.lock().unwrap())
    }
    pub unsafe fn start(h: HWND, items: &[Item], plugins: bool) -> Self {
        let mut roots = HashSet::new();
        for rule in items.iter().filter(|x| x.dir) {
            for part in rule.path.split('|') {
                if let Some(root) = part.trim().strip_prefix('*') {
                    let root = expand(root.trim());
                    if !root.is_empty() {
                        roots.insert((PathBuf::from(root), false));
                    }
                }
            }
        }
        if plugins {
            roots.insert((PathBuf::from("plugins"), true));
        }
        let mut this = Self::default();
        let event = CreateEventW(null(), 1, 0, null());
        if event == 0 {
            return this;
        }
        let stop = Arc::new(Handle(event));
        this.stop = Some(stop.clone());
        // The initial background scan waits for subscriptions, never the UI thread.
        let (tx, rx) = std::sync::mpsc::channel();
        this.ready = Some(rx);
        for (root, plugin) in roots {
            let mut ready = Some(tx.clone());
            let stop = stop.clone();
            let pending = this.pending.clone();
            let _ = std::thread::Builder::new().spawn(move || {
                // A missing or disconnected root is retried without walking the tree.
                while WaitForSingleObject(stop.0, 0) == WAIT_TIMEOUT {
                    let dir = CreateFileW(
                        w(&root.to_string_lossy()).as_ptr(),
                        FILE_LIST_DIRECTORY,
                        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                        null(),
                        OPEN_EXISTING,
                        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                        0,
                    );
                    if dir != INVALID_HANDLE_VALUE {
                        let file = Handle(dir);
                        let done = CreateEventW(null(), 1, 0, null());
                        if done == 0 {
                            return;
                        }
                        let done = Handle(done);
                        let mut buf = vec![0u32; 8192];
                        let mut first = true;
                        loop {
                            let mut ov: OVERLAPPED = zeroed();
                            ov.hEvent = done.0;
                            let flags = FILE_NOTIFY_CHANGE_FILE_NAME
                                | FILE_NOTIFY_CHANGE_DIR_NAME
                                | if plugin {
                                    FILE_NOTIFY_CHANGE_LAST_WRITE
                                } else {
                                    0
                                };
                            if ReadDirectoryChangesW(
                                file.0,
                                buf.as_mut_ptr().cast(),
                                (buf.len() * 4) as u32,
                                1,
                                flags,
                                null_mut(),
                                &mut ov,
                                None,
                            ) == 0
                            {
                                break;
                            }
                            if first {
                                first = false;
                                if ready.take().is_none() {
                                    // Reconcile changes lost while disconnected.
                                    PostMessageW(h, WM_APP + 22, plugin as usize, 0);
                                }
                            }
                            let mut bytes = 0;
                            if WaitForMultipleObjects(2, [stop.0, done.0].as_ptr(), 0, INFINITE)
                                != WAIT_OBJECT_0 + 1
                            {
                                CancelIoEx(dir, &ov);
                                GetOverlappedResult(dir, &ov, &mut bytes, 1);
                                return;
                            }
                            if GetOverlappedResult(dir, &ov, &mut bytes, 0) == 0 {
                                break;
                            }
                            let mut batch = pending.lock().unwrap();
                            if plugin {
                                batch.plugins = true
                            } else if bytes == 0 {
                                batch.overflow = true
                            } else {
                                let mut pos = 0;
                                while pos + 12 <= bytes as usize && !batch.overflow {
                                    let offset = buf[pos / 4] as usize;
                                    let n = buf[pos / 4 + 2] as usize;
                                    if pos + 12 + n > bytes as usize
                                        || n % 2 != 0
                                        || batch.paths.len() >= 1024
                                    {
                                        batch.overflow = true;
                                        break;
                                    }
                                    let name = std::slice::from_raw_parts(
                                        buf.as_ptr().add(pos / 4 + 3).cast::<u16>(),
                                        n / 2,
                                    );
                                    batch
                                        .paths
                                        .insert(root.join(String::from_utf16_lossy(name)));
                                    if offset == 0 {
                                        break;
                                    }
                                    pos += offset;
                                }
                            }
                            drop(batch);
                            PostMessageW(h, WM_APP + 21, 0, 0);
                        }
                        if !plugin {
                            pending.lock().unwrap().overflow = true;
                            PostMessageW(h, WM_APP + 21, 0, 0);
                        }
                    }
                    drop(ready.take());
                    if WaitForSingleObject(stop.0, 30000) != WAIT_TIMEOUT {
                        return;
                    }
                }
            });
        }
        this
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_windows_directory_notification() {
        use std::time::{Duration, Instant};
        let root =
            std::env::temp_dir().join(format!("alm-notify-{}-{}", std::process::id(), timestamp()));
        fs::create_dir_all(&root).unwrap();
        let rules = [Item {
            dir: true,
            path: format!("*{}", root.display()),
            ..Item::default()
        }];
        let mut watch = unsafe { Watch::start(0, &rules, false) };
        assert!(matches!(
            watch
                .ready
                .take()
                .unwrap()
                .recv_timeout(Duration::from_secs(5)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
        let file = root.join("notify.cmd");
        fs::write(&file, []).unwrap();
        let start = Instant::now();
        while !watch.take().paths.contains(&file) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "missing directory notification"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(watch);
        fs::remove_dir_all(root).unwrap();
    }
}
