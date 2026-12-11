//! Process facts from macOS: a process's working directory and name.

use std::path::PathBuf;

/// The current working directory of `pid` (used when the shell does not report
/// OSC 7). `None` if the process is gone or not ours.
#[cfg(target_os = "macos")]
pub fn cwd(pid: i32) -> Option<PathBuf> {
    use std::ffi::CStr;
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`, which is that large.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        return None;
    }
    // SAFETY: the kernel filled the struct; the path is a NUL-terminated C string
    // inside the fixed-size buffer.
    let info = unsafe { info.assume_init() };
    let raw = &info.pvi_cdir.vip_path;
    let bytes: &[libc::c_char] = raw.as_flattened();
    let path = unsafe { CStr::from_ptr(bytes.as_ptr()) };
    let path = PathBuf::from(path.to_str().ok()?);
    (!path.as_os_str().is_empty()).then_some(path)
}

/// The short name of `pid`'s executable (e.g. `vim`).
#[cfg(target_os = "macos")]
pub fn name(pid: i32) -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: proc_name writes at most `buf.len()` bytes and returns the length.
    let len = unsafe { libc::proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    (len > 0).then(|| String::from_utf8_lossy(&buf[..len as usize]).into_owned())
}

#[cfg(not(target_os = "macos"))]
pub fn cwd(_pid: i32) -> Option<PathBuf> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn name(_pid: i32) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_our_own_cwd_and_name() {
        let pid = std::process::id() as i32;
        let expected = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(cwd(pid).map(|p| p.canonicalize().unwrap()), Some(expected));
        assert!(name(pid).is_some_and(|n| !n.is_empty()));
        assert_eq!(cwd(-1), None);
    }
}
