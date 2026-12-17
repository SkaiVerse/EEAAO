//! OS autostart helper:
//! - Windows: `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\EEAAO`
//! - Linux: `~/.config/autostart/eeaao.desktop`

#[cfg(target_os = "windows")]
mod platform {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_SZ,
    };

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const VALUE_NAME: &str = "EEAAO";

    fn to_wide_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn is_enabled() -> bool {
        let subkey_w = to_wide_z(RUN_SUBKEY);
        let value_w = to_wide_z(VALUE_NAME);
        let mut hkey = HKEY::default();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_READ,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return false;
        }
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                None,
                None,
                None,
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        q == ERROR_SUCCESS
    }

    pub fn set_enabled(enable: bool) -> Result<(), String> {
        let subkey_w = to_wide_z(RUN_SUBKEY);
        let value_w = to_wide_z(VALUE_NAME);
        let mut hkey = HKEY::default();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("RegOpenKeyExW failed ({})", rc.0));
        }

        let res = if enable {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = format!("\"{}\" --background", exe.display());
            let bytes: Vec<u8> = to_wide_z(&cmd)
                .into_iter()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            let wr = unsafe {
                RegSetValueExW(
                    hkey,
                    PCWSTR(value_w.as_ptr()),
                    None,
                    REG_SZ,
                    Some(&bytes),
                )
            };
            if wr == ERROR_SUCCESS {
                Ok(())
            } else {
                Err(format!("RegSetValueExW failed ({})", wr.0))
            }
        } else {
            let dr = unsafe { RegDeleteValueW(hkey, PCWSTR(value_w.as_ptr())) };
            if dr == ERROR_SUCCESS || dr == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("RegDeleteValueW failed ({})", dr.0))
            }
        };

        unsafe {
            let _ = RegCloseKey(hkey);
        }
        res
    }

    pub fn has_legacy_sorin_run_entry() -> Option<String> {
        let subkey_w = to_wide_z(RUN_SUBKEY);
        let name_w = to_wide_z("Sorin");
        let mut hkey = HKEY::default();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_READ,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let mut buf = [0u16; 260];
        let mut byte_len = (buf.len() * 2) as u32;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                None,
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut byte_len),
            )
        };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if q == ERROR_SUCCESS && byte_len > 2 {
            let chars = (byte_len as usize / 2).saturating_sub(1);
            Some(String::from_utf16_lossy(&buf[..chars]))
        } else {
            None
        }
    }

    pub fn remove_legacy_sorin_run_entry() -> Result<(), String> {
        let subkey_w = to_wide_z(RUN_SUBKEY);
        let name_w = to_wide_z("Sorin");
        let mut hkey = HKEY::default();
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("RegOpenKeyExW failed ({})", rc.0));
        }
        let dr = unsafe { RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr())) };
        unsafe {
            let _ = RegCloseKey(hkey);
        }
        if dr == ERROR_SUCCESS || dr == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteValueW failed ({})", dr.0))
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::fs;
    use std::path::PathBuf;

    fn desktop_file_path() -> Option<PathBuf> {
        let cfg = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".config"))
            })?;
        Some(cfg.join("autostart").join("eeaao.desktop"))
    }

    pub fn is_enabled() -> bool {
        desktop_file_path().is_some_and(|p| p.exists())
    }

    pub fn set_enabled(enable: bool) -> Result<(), String> {
        let Some(path) = desktop_file_path() else {
            return Err("Could not locate ~/.config/autostart".into());
        };
        if !enable {
            if path.exists() {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let icon = std::env::var("HOME")
            .map(|h| format!("{h}/.local/share/icons/eeaao.png"))
            .unwrap_or_else(|_| "eeaao".into());
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=EEAAO\nComment=EEAAO Multi-Device Control & File Hub\nExec=\"{}\" --background\nIcon={}\nTerminal=false\nX-GNOME-Autostart-enabled=true\nX-GNOME-Autostart-Delay=5\n",
            exe.display(),
            icon
        );
        fs::write(&path, content).map_err(|e| e.to_string())
    }

    pub fn has_legacy_sorin_run_entry() -> Option<String> {
        None
    }

    pub fn remove_legacy_sorin_run_entry() -> Result<(), String> {
        Ok(())
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
mod platform {
    pub fn is_enabled() -> bool {
        false
    }
    pub fn set_enabled(_enable: bool) -> Result<(), String> {
        Ok(())
    }
    pub fn has_legacy_sorin_run_entry() -> Option<String> {
        None
    }
    pub fn remove_legacy_sorin_run_entry() -> Result<(), String> {
        Ok(())
    }
}

pub fn is_autostart_enabled() -> bool {
    platform::is_enabled()
}

pub fn set_autostart(enable: bool) -> Result<(), String> {
    platform::set_enabled(enable)
}

pub fn has_legacy_sorin_run_entry() -> Option<String> {
    platform::has_legacy_sorin_run_entry()
}

pub fn remove_legacy_sorin_run_entry() -> Result<(), String> {
    platform::remove_legacy_sorin_run_entry()
}
