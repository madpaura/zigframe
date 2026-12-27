//! Window-system client libraries that a few desktops do not install. They travel inside the
//! binary and are only used when the system has no copy, so the app stays one file.
use std::ffi::CString;

macro_rules! libs {
    ($($n:literal),* $(,)?) => {
        // Order matters: a library comes after the ones it needs.
        &[$(($n, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/deps/linux/bundled/", $n)) as &[u8])),*]
    };
}
static LIBS: &[(&str, &[u8])] = libs![
    "libxkbcommon.so.0",
    "libxcb-xkb.so.1",
    "libxkbcommon-x11.so.0",
    "libXrender.so.1",
    "libXfixes.so.3",
    "libXcursor.so.1",
    "libXi.so.6",
    "libXrandr.so.2",
];

/// Once a library is loaded, later requests for the same name find it, wherever it came from.
pub fn load() {
    for (name, data) in LIBS {
        let c = CString::new(*name).unwrap();
        // SAFETY: plain libc calls with valid strings and buffers; the descriptor stays open
        // because the loader may identify the file by it.
        unsafe {
            if !libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL).is_null() {
                continue;
            }
            let fd = libc::memfd_create(c.as_ptr(), libc::MFD_CLOEXEC);
            if fd < 0 {
                continue;
            }
            let mut at = 0;
            while at < data.len() {
                let n = libc::write(fd, data[at..].as_ptr().cast(), data.len() - at);
                if n <= 0 {
                    break;
                }
                at += n as usize;
            }
            let p = CString::new(format!("/proc/self/fd/{fd}")).unwrap();
            if libc::dlopen(p.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL).is_null() {
                eprintln!("zigframe: could not load {name}");
            }
        }
    }
}
