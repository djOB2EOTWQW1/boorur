use std::{collections::BTreeSet, sync::OnceLock, time::Duration};
use tauri::{WebviewWindow, webview::PlatformWebview};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Environment8;
use windows_core::Interface;
use windows_sys::Win32::{
    Foundation::{CloseHandle, E_NOINTERFACE, FILETIME, HANDLE, STILL_ACTIVE},
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        SystemInformation::GetSystemTimePreciseAsFileTime,
        Threading::{
            GetCurrentProcess, GetExitCodeProcess, GetProcessTimes, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};

async fn on_webview<T: Send + 'static>(
    window: &WebviewWindow,
    read: impl FnOnce(PlatformWebview) -> T + Send + 'static,
) -> Option<T> {
    let (send, receive) = tokio::sync::oneshot::channel();
    window
        .with_webview(move |webview| {
            if !send.is_closed() {
                let _ = send.send(read(webview));
            }
        })
        .ok()?;
    tokio::time::timeout(Duration::from_secs(2), receive)
        .await
        .ok()?
        .ok()
}

// None means the WebView could not be queried at the moment.
pub async fn supported(window: &WebviewWindow) -> Option<bool> {
    if !has_counter() {
        return Some(false);
    }
    on_webview(window, |webview| {
        match webview.environment().cast::<ICoreWebView2Environment8>() {
            Ok(_) => Some(true),
            Err(error) if error.code().0 == E_NOINTERFACE => Some(false),
            Err(_) => None,
        }
    })
    .await
    .flatten()
}

pub async fn sample(window: &WebviewWindow) -> Option<u64> {
    if !has_counter() {
        return None;
    }
    let (pids, captured_at) = on_webview(window, process_ids).await??;
    tokio::task::spawn_blocking(move || {
        #[cfg(feature = "bridge-offline")]
        let mut readings = Vec::new();
        let bytes = total(std::process::id(), pids, |pid| {
            let bytes = process_bytes(pid, captured_at);
            #[cfg(feature = "bridge-offline")]
            readings.push((pid, bytes));
            bytes
        });
        #[cfg(feature = "bridge-offline")]
        record_sample(captured_at, bytes, readings);
        bytes
    })
    .await
    .ok()?
}

#[cfg(feature = "bridge-offline")]
fn record_sample(captured_at: u64, bytes: Option<u64>, readings: Vec<(u32, Option<u64>)>) {
    use std::{fs::OpenOptions, io::Write};
    let Some(path) = std::env::var_os("BOORU_OFFLINE_MEMORY_LOG") else {
        return;
    };
    if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(path) {
        let entry = serde_json::json!({
            "captured_at_filetime": captured_at,
            "private_working_set_bytes": bytes,
            "processes": readings
        });
        let _ = writeln!(log, "{entry}");
    }
}

fn process_ids(webview: PlatformWebview) -> Option<(Vec<u32>, u64)> {
    // Take the timestamp before enumeration so an exited PID cannot be
    // silently replaced by a process started after the snapshot.
    let mut captured_at = FILETIME::default();
    // SAFETY: captured_at is a writable FILETIME.
    unsafe { GetSystemTimePreciseAsFileTime(&mut captured_at) };
    let environment = webview
        .environment()
        .cast::<ICoreWebView2Environment8>()
        .ok()?;
    let mut browser = 0;
    // SAFETY: Tauri runs this callback on the WebView's owning thread.
    // All COM objects are local to the callback and output pointers are writable.
    unsafe {
        webview
            .controller()
            .CoreWebView2()
            .ok()?
            .BrowserProcessId(&mut browser)
            .ok()?;
        let processes = environment.GetProcessInfos().ok()?;
        let mut count = 0;
        processes.Count(&mut count).ok()?;
        let mut pids = Vec::new();
        for index in 0..count {
            let mut pid = 0;
            processes
                .GetValueAtIndex(index)
                .ok()?
                .ProcessId(&mut pid)
                .ok()?;
            pids.push(u32::try_from(pid).ok()?);
        }
        (browser != 0 && pids.contains(&browser)).then_some((pids, file_time(captured_at)))
    }
}

fn total(root: u32, pids: Vec<u32>, mut read: impl FnMut(u32) -> Option<u64>) -> Option<u64> {
    pids.into_iter()
        .chain([root])
        .collect::<BTreeSet<_>>()
        .into_iter()
        .try_fold(0u64, |sum, pid| sum.checked_add(read(pid)?))
}

fn file_time(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: Only a successful OpenProcess constructs this owner.
        unsafe { CloseHandle(self.0) };
    }
}

fn process_bytes(pid: u32, captured_at: u64) -> Option<u64> {
    // SAFETY: All outputs below are initialized writable structures. The
    // non-null process handle is owned until this function returns.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let process = Process(handle);
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if GetProcessTimes(process.0, &mut created, &mut exited, &mut kernel, &mut user) == 0
            || file_time(created) > captured_at
        {
            return None;
        }
        let bytes = working_set(process.0)?;
        let mut status = 0;
        (GetExitCodeProcess(process.0, &mut status) != 0 && status == STILL_ACTIVE as u32)
            .then_some(bytes)
    }
}

fn has_counter() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| working_set(unsafe { GetCurrentProcess() }).is_some_and(|n| n > 0))
}

fn working_set(process: HANDLE) -> Option<u64> {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // SAFETY: The caller owns a queryable process handle or uses the current
    // process pseudo-handle. The writable buffer has the advertised EX2 size.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            process,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
            counters.cb,
        )
    };
    (ok != 0).then_some(counters.PrivateWorkingSetSize as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_process_once_and_rejects_an_incomplete_total() {
        assert_eq!(
            total(1, vec![2, 1, 2, 3], |pid| Some(u64::from(pid))),
            Some(6)
        );
        assert_eq!(total(1, vec![2, 3], |pid| (pid != 2).then_some(10)), None);
        assert_eq!(total(1, vec![2], |_| Some(u64::MAX)), None);
    }

    #[test]
    fn reads_current_process_on_systems_with_the_counter() {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            assert!(has_counter(), "the Windows CI runner must support EX2");
        }
        if has_counter() {
            let mut now = FILETIME::default();
            unsafe { GetSystemTimePreciseAsFileTime(&mut now) };
            assert!(process_bytes(std::process::id(), file_time(now)).is_some_and(|n| n > 0));
            assert_eq!(process_bytes(std::process::id(), 0), None);
        }
    }
}
