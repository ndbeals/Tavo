//! The Win32 calls the IPC crate needs and no safe crate offers: the current user's SID (for the
//! per-user pipe name and DACL) and inspecting or killing a process by pid (for `stop --force`).
//!
//! The crate's only module allowed to use `unsafe` (the workspace denies `unsafe_code`). Every
//! Win32 call is an `unsafe fn` in the `windows` crate; each gets its own block and `// SAFETY:`
//! comment.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER, TokenElevation, TokenUser,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, INFINITE, OpenProcess,
    OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, PWSTR, w};

/// An owned kernel handle, closed on drop.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a handle this struct owns exclusively (returned by OpenProcess or
        // OpenProcessToken and never closed elsewhere); closing it once here is the contract.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The current process user's SID as a string, e.g. `S-1-5-21-…-1001`. It is the same whether
/// or not the process is elevated, and it never contains a backslash, so it is pipe-name safe.
pub(crate) fn current_user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing; `token` is a live
    // local the call writes one handle to, which `OwnedHandle` then owns.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }?;
    let token = OwnedHandle(token);

    // TOKEN_USER is followed by the SID it points into, so ask for the size first. u64 storage
    // keeps the buffer aligned for TOKEN_USER's pointer field.
    let mut len = 0u32;
    // SAFETY: a null buffer of length 0 is the documented way to query the required size; `len`
    // is a live local. The call "fails" with ERROR_INSUFFICIENT_BUFFER, which is expected.
    let _ = unsafe { GetTokenInformation(token.0, TokenUser, None, 0, &mut len) };
    if (len as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::last_os_error());
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(size_of::<u64>())];
    // SAFETY: `buf` is a live, writable, suitably aligned allocation of at least `len` bytes,
    // and `len` tells the call its size.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buf.as_mut_ptr().cast()),
            len,
            &mut len,
        )
    }?;
    // SAFETY: the call above filled `buf` with a TOKEN_USER (aligned, see above); `buf` outlives
    // every use of `user`, including the SID pointer inside it.
    let user = unsafe { &*buf.as_ptr().cast::<TOKEN_USER>() };

    let mut text = PWSTR::null();
    // SAFETY: `user.User.Sid` points to a valid SID inside `buf`; `text` is a live local the
    // call writes a LocalAlloc'd string pointer to, freed below.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &mut text) }?;
    // SAFETY: on success `text` is a valid NUL-terminated wide string.
    let sid = unsafe { text.to_string() };
    // SAFETY: `text` was allocated by ConvertSidToStringSidW with LocalAlloc and is not used
    // after this.
    let _ = unsafe { LocalFree(Some(HLOCAL(text.0.cast()))) };
    sid.map_err(io::Error::other)
}

/// Whether this process runs with an elevated (administrator) token.
pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: as in current_user_sid: the pseudo-handle needs no closing, `token` is a live local.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let token = OwnedHandle(token);
    let mut elevation = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    // SAFETY: `elevation` is a live writable TOKEN_ELEVATION and the size passed is its size.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

/// Runs `program args` hidden with the `runas` verb (a UAC prompt unless already elevated),
/// waits for it and returns its exit code. A declined prompt is `PermissionDenied`.
pub fn run_elevated(program: &str, args: &[String]) -> io::Result<i32> {
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain([0]).collect() };
    // Each argument quoted, with embedded quotes escaped.
    let params = args
        .iter()
        .map(|a| format!("\"{}\"", a.replace('"', "\\\"")))
        .collect::<Vec<_>>()
        .join(" ");
    let (file, params) = (wide(program), wide(&params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` is fully initialised with cbSize set; `file` and `params` are NUL-terminated
    // and outlive the call.
    if unsafe { ShellExecuteExW(&raw mut info) }.is_err() {
        let e = io::Error::last_os_error();
        // ERROR_CANCELLED: the user declined the UAC prompt.
        return Err(if e.raw_os_error() == Some(1223) {
            io::Error::new(io::ErrorKind::PermissionDenied, "permission was declined")
        } else {
            e
        });
    }
    let process = OwnedHandle(info.hProcess);
    let mut code = 0u32;
    // SAFETY: SEE_MASK_NOCLOSEPROCESS made `hProcess` a valid handle we own; `code` is a live local.
    unsafe {
        WaitForSingleObject(process.0, INFINITE);
        GetExitCodeProcess(process.0, &mut code)?;
    }
    Ok(code as i32)
}

/// A process opened by pid. Holding it pins the process object, so the pid cannot be reused
/// for another process while this lives.
pub(crate) struct Process(OwnedHandle);

impl Process {
    /// Opens `pid` for querying and terminating.
    pub(crate) fn open(pid: u32) -> io::Result<Process> {
        // SAFETY: OpenProcess takes plain values and returns an owned handle on success, which
        // `OwnedHandle` takes over.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                false,
                pid,
            )
        }?;
        Ok(Process(OwnedHandle(handle)))
    }

    /// Full path of the process's executable.
    pub(crate) fn image_path(&self) -> io::Result<PathBuf> {
        let mut buf = vec![0u16; 32 * 1024];
        let mut len = buf.len() as u32;
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; `buf` is a live
        // writable buffer of `len` u16s, and the call writes the used length back to `len`.
        unsafe {
            QueryFullProcessImageNameW(
                self.0.0,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }?;
        buf.truncate(len as usize);
        Ok(PathBuf::from(OsString::from_wide(&buf)))
    }

    /// When the process was created.
    pub(crate) fn creation_time(&self) -> io::Result<SystemTime> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open with PROCESS_QUERY_LIMITED_INFORMATION; the four pointers
        // are distinct live locals the call writes one FILETIME each to.
        unsafe { GetProcessTimes(self.0.0, created, exited, kernel, user) }?;
        Ok(filetime_to_system_time(times[0]))
    }

    /// Ends the process with `exit_code`.
    pub(crate) fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: the handle is open with PROCESS_TERMINATE and owned by `self`.
        unsafe { TerminateProcess(self.0.0, exit_code) }?;
        Ok(())
    }
}

/// FILETIME counts 100 ns intervals since 1601-01-01 (UTC).
fn filetime_to_system_time(ft: FILETIME) -> SystemTime {
    const UNIX_EPOCH_AS_FILETIME: u64 = 116_444_736_000_000_000;
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    let since_unix = Duration::from_nanos(ticks.saturating_sub(UNIX_EPOCH_AS_FILETIME) * 100);
    SystemTime::UNIX_EPOCH + since_unix
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_sid_matches_whoami() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert!(!sid.contains('\\'));
        // `whoami /user /fo csv /nh` prints "domain\user","S-1-…".
        let out = std::process::Command::new("whoami")
            .args(["/user", "/fo", "csv", "/nh"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains(&format!("\"{sid}\"")),
            "whoami: {text}, ours: {sid}"
        );
    }

    #[test]
    fn inspects_our_own_process() {
        let me = Process::open(std::process::id()).unwrap();
        assert_eq!(me.image_path().unwrap(), std::env::current_exe().unwrap());
        let created = me.creation_time().unwrap();
        assert!(created <= SystemTime::now());
        assert!(created > SystemTime::now() - Duration::from_secs(24 * 3600));
    }
}
