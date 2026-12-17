use std::path::PathBuf;

/// Builds raw `DROPFILES` UTF-16LE double-NUL payload for Windows `CF_HDROP`.
pub fn encode_dropfiles_wide(paths: &[PathBuf]) -> Vec<u8> {
    // DROPFILES is 20 bytes: u32 pFiles (20), POINT (8), BOOL fNC (4), BOOL fWide (4)
    let mut buf = Vec::with_capacity(256);
    buf.extend_from_slice(&20u32.to_le_bytes()); // pFiles
    buf.extend_from_slice(&0i32.to_le_bytes()); // pt.x
    buf.extend_from_slice(&0i32.to_le_bytes()); // pt.y
    buf.extend_from_slice(&0i32.to_le_bytes()); // fNC = FALSE
    buf.extend_from_slice(&1i32.to_le_bytes()); // fWide = TRUE
    for p in paths {
        let s = p.to_string_lossy();
        for u in s.encode_utf16() {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

#[cfg(target_os = "windows")]
pub fn read_clipboard_files() -> Option<Vec<PathBuf>> {
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_err() {
            return None;
        }
        if OpenClipboard(None).is_err() {
            return None;
        }
        let mut out = Vec::new();
        if let Ok(handle) = GetClipboardData(CF_HDROP.0 as u32) {
            let hdrop = HDROP(handle.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            for i in 0..count.min(64) {
                let len = DragQueryFileW(hdrop, i, None);
                if len > 0 && len < 4096 {
                    let mut wbuf = vec![0u16; len as usize + 1];
                    let n = DragQueryFileW(hdrop, i, Some(&mut wbuf));
                    if n > 0 {
                        let s = String::from_utf16_lossy(&wbuf[..n as usize]);
                        let p = PathBuf::from(s);
                        if p.is_file() {
                            out.push(p);
                        }
                    }
                }
            }
        }
        let _ = CloseClipboard();
        if out.is_empty() {
            None
        } else {
            Some(out)
        }
    }
}

#[cfg(target_os = "windows")]
pub fn write_clipboard_files(paths: &[PathBuf]) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_HDROP;

    if paths.is_empty() {
        return false;
    }
    let payload = encode_dropfiles_wide(paths);
    unsafe {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, payload.len()) else {
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(payload.as_ptr(), ptr, payload.len());
        let _ = GlobalUnlock(hmem);

        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let ok = SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        ok
    }
}

#[cfg(not(target_os = "windows"))]
pub fn read_clipboard_files() -> Option<Vec<PathBuf>> {
    None
}

#[cfg(not(target_os = "windows"))]
pub fn write_clipboard_files(_paths: &[PathBuf]) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropfiles_payload_has_20_byte_header_and_double_null() {
        let bytes = encode_dropfiles_wide(&[PathBuf::from("C:\\a.txt")]);
        assert_eq!(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]), 20);
        assert_eq!(u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]), 1);
        assert!(bytes.ends_with(&[0, 0, 0, 0]));
    }
}
