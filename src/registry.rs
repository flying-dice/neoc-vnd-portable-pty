//! The sessions of this library, by id. The library is loaded once into the process (one path, one `dlopen`), so this
//! static is shared by every VM that requires it: a session opened in one VM is reached by its id from another.
//!
//! The library is also pinned (`RTLD_NODELETE`) at its first load: closing the last VM that required it must not
//! unload it, which would drop this registry and leave the sessions' threads running unmapped code.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::terminal::Terminal;

/// A session nobody asked for in this long is closed (checked when a session is opened).
const IDLE: Duration = Duration::from_secs(60 * 60);

struct Entry {
    terminal: Arc<Terminal>,
    last: Instant,
}

fn sessions() -> &'static Mutex<HashMap<String, Entry>> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Entry>>> = OnceLock::new();
    SESSIONS.get_or_init(|| {
        pin();
        Mutex::new(HashMap::new())
    })
}

/// 128 random bits as hex: the id is the only key to a shell.
fn new_id() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let ok = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !ok {
        // never a guessable id: refuse to hand out a shell without randomness
        panic!("no randomness for a session id");
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn insert(terminal: Arc<Terminal>) -> String {
    let id = new_id();
    let expired: Vec<Arc<Terminal>> = {
        let mut map = sessions().lock();
        let now = Instant::now();
        let old: Vec<String> = map
            .iter()
            .filter(|(_, e)| now.duration_since(e.last) > IDLE)
            .map(|(k, _)| k.clone())
            .collect();
        let expired = old
            .iter()
            .filter_map(|k| map.remove(k))
            .map(|e| e.terminal)
            .collect();
        map.insert(
            id.clone(),
            Entry {
                terminal,
                last: now,
            },
        );
        expired
    };
    // outside the lock: closing a terminal may wait for the process
    for terminal in expired {
        terminal.close();
    }
    id
}

pub(crate) fn get(id: &str) -> Option<Arc<Terminal>> {
    let mut map = sessions().lock();
    let entry = map.get_mut(id)?;
    entry.last = Instant::now();
    Some(Arc::clone(&entry.terminal))
}

pub(crate) fn remove(id: &str) {
    let _ = sessions().lock().remove(id);
}

/// Keep this library mapped for the life of the process.
#[cfg(unix)]
fn pin() {
    unsafe extern "C" {
        fn dladdr(addr: *const std::ffi::c_void, info: *mut DlInfo) -> i32;
        fn dlopen(path: *const std::ffi::c_char, flags: i32) -> *mut std::ffi::c_void;
    }
    #[repr(C)]
    struct DlInfo {
        fname: *const std::ffi::c_char,
        fbase: *mut std::ffi::c_void,
        sname: *const std::ffi::c_char,
        saddr: *mut std::ffi::c_void,
    }
    #[cfg(target_os = "linux")]
    const FLAGS: i32 = 0x2 | 0x1000; // RTLD_NOW | RTLD_NODELETE
    #[cfg(target_os = "macos")]
    const FLAGS: i32 = 0x2 | 0x80; // RTLD_NOW | RTLD_NODELETE
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    const FLAGS: i32 = 0x2;
    let mut info = DlInfo {
        fname: std::ptr::null(),
        fbase: std::ptr::null_mut(),
        sname: std::ptr::null(),
        saddr: std::ptr::null_mut(),
    };
    // SAFETY: dladdr fills `info` for an address of this library; dlopen of the path it names only raises the
    // library's reference count (and marks it undeletable)
    unsafe {
        if dladdr(pin as *const std::ffi::c_void, &mut info) != 0 && !info.fname.is_null() {
            dlopen(info.fname, FLAGS);
        }
    }
}

#[cfg(not(unix))]
fn pin() {}
