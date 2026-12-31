use super::{Error, Result};
use windows_sys::Win32::{
    Foundation::{GetLastError, GlobalFree, HGLOBAL, HWND, SetLastError},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetOpenClipboardWindow, OpenClipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
};

struct TextMemory(HGLOBAL);

impl TextMemory {
    fn new(text: &str) -> Result<Self> {
        let encoded: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: GlobalAlloc returns owned movable memory or null.
        let memory = Self(unsafe { GlobalAlloc(GMEM_MOVEABLE, size_of_val(encoded.as_slice())) });
        if memory.0.is_null() {
            return Err(Error::ClipboardFailed);
        }
        // SAFETY: The handle is live and the allocated block fits every encoded unit.
        unsafe {
            let data = GlobalLock(memory.0).cast::<u16>();
            if data.is_null() {
                return Err(Error::ClipboardFailed);
            }
            data.copy_from_nonoverlapping(encoded.as_ptr(), encoded.len());
            SetLastError(0);
            if GlobalUnlock(memory.0) == 0 && GetLastError() != 0 {
                return Err(Error::ClipboardFailed);
            }
        }
        Ok(memory)
    }
}

impl Drop for TextMemory {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Only memory still owned by the application is freed here.
            unsafe { GlobalFree(self.0) };
        }
    }
}

pub(super) fn write(owner: HWND, text: &str) -> Result<()> {
    if owner.is_null() {
        return Err(Error::ClipboardFailed);
    }
    let mut memory = TextMemory::new(text)?;
    // SAFETY: The caller supplies the live main window on its UI thread.
    // CloseClipboard runs after every successful open, even when publication fails.
    unsafe {
        if OpenClipboard(owner) == 0 {
            return Err(if GetOpenClipboardWindow().is_null() {
                Error::ClipboardFailed
            } else {
                Error::ClipboardBusy
            });
        }
        let written = EmptyClipboard() != 0
            && !SetClipboardData(u32::from(CF_UNICODETEXT), memory.0).is_null();
        if written {
            // Windows owns the memory after SetClipboardData succeeds.
            memory.0 = std::ptr::null_mut();
        }
        let closed = CloseClipboard() != 0;
        if written && closed {
            Ok(())
        } else {
            Err(Error::ClipboardFailed)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ptr::null_mut, sync::mpsc};
    use windows_sys::Win32::{
        System::{DataExchange::GetClipboardData, Memory::GlobalSize},
        UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow},
    };

    struct Window(HWND);

    impl Window {
        fn new() -> Self {
            // SAFETY: STATIC is a system class. The hidden window belongs to this thread.
            let window = unsafe {
                CreateWindowExW(
                    0,
                    windows_sys::w!("STATIC"),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    std::ptr::null(),
                )
            };
            assert!(!window.is_null());
            Self(window)
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: The window is destroyed on the thread that created it.
            unsafe { DestroyWindow(self.0) };
        }
    }

    fn assert_text(memory: HGLOBAL, expected: &[u16]) {
        assert!(!memory.is_null());
        // SAFETY: The caller owns the block or keeps the clipboard open.
        unsafe {
            assert!(GlobalSize(memory) >= size_of_val(expected));
            let data = GlobalLock(memory).cast::<u16>();
            assert!(!data.is_null());
            let matches = std::slice::from_raw_parts(data, expected.len()) == expected;
            GlobalUnlock(memory);
            assert!(matches);
        }
    }

    #[test]
    fn utf16_memory_includes_a_terminator_and_surrogate_pair() {
        let memory = TextMemory::new("Я𠮷").unwrap();
        assert_text(memory.0, &[0x042f, 0xd842, 0xdfb7, 0]);
    }

    #[test]
    #[ignore = "requires an isolated interactive desktop because it replaces the clipboard"]
    fn windows_clipboard_round_trip_and_contention() {
        let window = Window::new();
        let (opened, ready) = mpsc::channel();
        let (release, closed) = mpsc::channel();
        let holder = std::thread::spawn(move || {
            let other = Window::new();
            // SAFETY: The holder opens and closes the clipboard on its own thread.
            unsafe {
                assert_ne!(OpenClipboard(other.0), 0);
                let _ = opened.send(());
                let _ = closed.recv_timeout(std::time::Duration::from_secs(5));
                assert_ne!(CloseClipboard(), 0);
            }
        });
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let busy = write(window.0, "busy");
        release.send(()).unwrap();
        holder.join().unwrap();
        assert!(matches!(busy, Err(Error::ClipboardBusy)));

        write(window.0, "Я𠮷").unwrap();
        let reader = Window::new();
        // SAFETY: The reader keeps the clipboard open while accessing the data.
        unsafe {
            assert_ne!(OpenClipboard(reader.0), 0);
            assert_text(
                GetClipboardData(u32::from(CF_UNICODETEXT)),
                &[0x042f, 0xd842, 0xdfb7, 0],
            );
            assert_ne!(CloseClipboard(), 0);
        }
    }
}
