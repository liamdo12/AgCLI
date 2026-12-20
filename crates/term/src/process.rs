//! Process facts from macOS: a process's working directory, name and arguments.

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

/// The arguments `pid` was started with (`argv`), read with `KERN_PROCARGS2`.
#[cfg(target_os = "macos")]
pub fn args(pid: i32) -> Option<Vec<String>> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut size: libc::size_t = 0;
    // SAFETY: a null buffer asks sysctl for the size only.
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 || size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size];
    // SAFETY: `buf` holds `size` bytes, which sysctl updates to the bytes written.
    let ok = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if ok != 0 {
        return None;
    }
    buf.truncate(size);
    parse_procargs(&buf)
}

/// `KERN_PROCARGS2` layout: `argc` (i32), the executable path, NUL padding, then `argc`
/// NUL-terminated arguments (the environment follows; it is never read).
fn parse_procargs(buf: &[u8]) -> Option<Vec<String>> {
    let argc = i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?);
    if !(0..=4096).contains(&argc) {
        return None;
    }
    let mut rest = &buf[4..];
    let exec_end = rest.iter().position(|&b| b == 0)?;
    rest = &rest[exec_end..];
    let start = rest.iter().position(|&b| b != 0)?;
    rest = &rest[start..];
    let mut out = Vec::with_capacity(argc as usize);
    for _ in 0..argc {
        let end = rest.iter().position(|&b| b == 0).unwrap_or(rest.len());
        out.push(String::from_utf8_lossy(&rest[..end]).into_owned());
        rest = rest.get(end + 1..).unwrap_or(&[]);
    }
    Some(out)
}

/// The name to show for a program from its process name and arguments: the command
/// the user typed rather than the executable's file name (Claude Code's native binary
/// is a file named after its version, e.g. `2.1.345`).
pub fn display_name(name: Option<&str>, args: Option<&[String]>) -> Option<String> {
    let base = |s: &str| {
        s.rsplit('/')
            .next()
            .unwrap_or(s)
            .trim_start_matches('-')
            .to_owned()
    };
    if let Some(args) = args.filter(|a| !a.is_empty()) {
        let first = base(&args[0]);
        // `node …/claude` or `bun …/cli.js` from the npm package.
        if matches!(first.as_str(), "node" | "bun")
            && let Some(script) = args.get(1)
            && (base(script) == "claude" || script.contains("@anthropic-ai/claude-code"))
        {
            return Some("claude".to_owned());
        }
        if !first.is_empty() {
            return Some(first);
        }
    }
    name.map(str::to_owned)
}

/// True for Claude Code, by name or arguments.
pub fn is_claude(display_name: &str) -> bool {
    display_name == "claude"
}

#[cfg(not(target_os = "macos"))]
pub fn args(_pid: i32) -> Option<Vec<String>> {
    None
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
        let own = args(pid).expect("own argv");
        assert!(!own.is_empty());
        assert_eq!(args(-1), None);
    }

    #[test]
    fn procargs_layout() {
        let mut buf = 2i32.to_ne_bytes().to_vec();
        buf.extend_from_slice(b"/Users/me/.local/share/claude/versions/2.1.345\0\0\0");
        buf.extend_from_slice(b"claude\0--model\0HOME=/Users/me\0");
        assert_eq!(parse_procargs(&buf).unwrap(), vec!["claude", "--model"]);
        assert_eq!(parse_procargs(b"\x01"), None);
    }

    #[test]
    fn display_names() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            display_name(Some("2.1.345"), Some(&v(&["/Users/me/.local/bin/claude", "-c"]))).as_deref(),
            Some("claude")
        );
        assert_eq!(
            display_name(Some("node"), Some(&v(&["node", "/usr/local/bin/claude"]))).as_deref(),
            Some("claude")
        );
        assert_eq!(
            display_name(
                Some("node"),
                Some(&v(&["node", "/x/node_modules/@anthropic-ai/claude-code/cli.js"]))
            )
            .as_deref(),
            Some("claude")
        );
        assert_eq!(
            display_name(Some("node"), Some(&v(&["node", "server.js"]))).as_deref(),
            Some("node")
        );
        assert_eq!(display_name(Some("vim"), None).as_deref(), Some("vim"));
        assert_eq!(
            display_name(Some("zsh"), Some(&v(&["-zsh"]))).as_deref(),
            Some("zsh")
        );
        assert!(is_claude("claude") && !is_claude("vim"));
    }
}
