use std::path::PathBuf;

/// Formats `paths` for Linux Mint Nemo / GTK (`x-special/gnome-copied-files`).
pub fn format_gnome_copied_files(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = String::from("copy");
    for p in paths {
        out.push('\n');
        out.push_str(&path_to_file_uri(p));
    }
    out.into_bytes()
}

/// Formats `paths` as RFC 2483 `text/uri-list`.
pub fn format_text_uri_list(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = String::new();
    for p in paths {
        out.push_str(&path_to_file_uri(p));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

pub fn path_to_file_uri(path: &std::path::Path) -> String {
    let raw = path.to_string_lossy();
    let mut uri = String::from("file://");
    for b in raw.as_bytes() {
        match *b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'/'
            | b'-'
            | b'_'
            | b'.'
            | b'~' => uri.push(*b as char),
            other => {
                uri.push('%');
                uri.push_str(&format!("{other:02X}"));
            }
        }
    }
    uri
}

/// Parses `x-special/gnome-copied-files` or `text/uri-list` payload into local file paths.
pub fn parse_uri_file_paths(raw: &[u8]) -> Vec<PathBuf> {
    let text = String::from_utf8_lossy(raw);
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "copy" || trimmed == "cut" || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file://") {
            let decoded = percent_decode_bytes(rest);
            out.push(PathBuf::from(decoded));
        }
    }
    out
}

fn percent_decode_bytes(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
mod x11_owner {
    use super::*;
    use std::sync::{Arc, Mutex, OnceLock};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{
        AtomEnum, ChangeWindowAttributesAux, ConnectionExt, CreateWindowAux, EventMask, PropMode,
        SelectionNotifyEvent, WindowClass, SELECTION_NOTIFY_EVENT,
    };
    use x11rb::protocol::Event;
    use x11rb::wrapper::ConnectionExt as WrapperExt;

    #[derive(Default)]
    struct OwnerState {
        paths: Vec<PathBuf>,
        generation: u64,
    }

    static OWNER_STATE: OnceLock<Arc<Mutex<OwnerState>>> = OnceLock::new();
    static OWNER_TX: OnceLock<std::sync::mpsc::Sender<u64>> = OnceLock::new();

    pub fn set_x11_copied_files(paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let state = OWNER_STATE.get_or_init(|| Arc::new(Mutex::new(OwnerState::default())));
        let gen_val = {
            let mut st = state.lock().unwrap();
            st.paths = paths;
            st.generation += 1;
            st.generation
        };
        let tx = OWNER_TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<u64>();
            let st_thread = Arc::clone(state);
            std::thread::Builder::new()
                .name("eeaao-x11-clip-files".into())
                .spawn(move || run_owner_loop(st_thread, rx))
                .ok();
            tx
        });
        let _ = tx.send(gen_val);
    }

    fn run_owner_loop(state: Arc<Mutex<OwnerState>>, rx: std::sync::mpsc::Receiver<u64>) {
        let Ok((conn, screen_num)) = x11rb::connect(None) else {
            return;
        };
        let root = conn.setup().roots[screen_num].root;
        let Ok(win) = conn.generate_id() else {
            return;
        };
        let _ = conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            win,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        );
        let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new());
        let intern = |name: &[u8]| -> Option<u32> {
            Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom)
        };
        let Some(a_clip) = intern(b"CLIPBOARD") else {
            return;
        };
        let Some(a_targets) = intern(b"TARGETS") else {
            return;
        };
        let Some(a_gnome) = intern(b"x-special/gnome-copied-files") else {
            return;
        };
        let Some(a_urilist) = intern(b"text/uri-list") else {
            return;
        };
        let Some(a_utf8) = intern(b"UTF8_STRING") else {
            return;
        };
        let _ = conn.flush();

        loop {
            while let Ok(_g) = rx.try_recv() {
                let _ = conn.set_selection_owner(win, a_clip, x11rb::CURRENT_TIME);
                let _ = conn.flush();
            }
            while let Ok(Some(ev)) = conn.poll_for_event() {
                if let Event::SelectionRequest(req) = ev {
                    let prop = if req.property == 0 { req.target } else { req.property };
                    let mut accepted = true;
                    let paths = state.lock().unwrap().paths.clone();
                    if req.target == a_targets {
                        let targets = [a_targets, a_gnome, a_urilist, a_utf8];
                        let _ = conn.change_property32(
                            PropMode::REPLACE,
                            req.requestor,
                            prop,
                            AtomEnum::ATOM,
                            &targets,
                        );
                    } else if req.target == a_gnome {
                        let bytes = format_gnome_copied_files(&paths);
                        let _ = conn.change_property8(
                            PropMode::REPLACE,
                            req.requestor,
                            prop,
                            a_gnome,
                            &bytes,
                        );
                    } else if req.target == a_urilist {
                        let bytes = format_text_uri_list(&paths);
                        let _ = conn.change_property8(
                            PropMode::REPLACE,
                            req.requestor,
                            prop,
                            a_urilist,
                            &bytes,
                        );
                    } else if req.target == a_utf8 {
                        let txt: String = paths
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n");
                        let _ = conn.change_property8(
                            PropMode::REPLACE,
                            req.requestor,
                            prop,
                            a_utf8,
                            txt.as_bytes(),
                        );
                    } else {
                        accepted = false;
                    }

                    let notify = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: req.time,
                        requestor: req.requestor,
                        selection: req.selection,
                        target: req.target,
                        property: if accepted { prop } else { 0 },
                    };
                    let _ = conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify);
                    let _ = conn.flush();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }

    pub fn try_read_x11_copied_files(
        conn: &impl Connection,
        win: u32,
        a_clip: u32,
        a_target: u32,
        a_prop: u32,
    ) -> Option<Vec<PathBuf>> {
        let owner = conn.get_selection_owner(a_clip).ok()?.reply().ok()?.owner;
        if owner == 0 || owner == win {
            return None;
        }
        let _ = conn.delete_property(win, a_prop);
        let _ = conn.convert_selection(win, a_clip, a_target, a_prop, x11rb::CURRENT_TIME);
        let _ = conn.flush();
        for _ in 0..25 {
            while let Ok(Some(ev)) = conn.poll_for_event() {
                if let Event::SelectionNotify(sn) = ev {
                    if sn.selection == a_clip && sn.target == a_target {
                        if sn.property == 0 {
                            return None;
                        }
                        let rep = conn
                            .get_property(true, win, a_prop, AtomEnum::ANY, 0, 1024 * 64)
                            .ok()?
                            .reply()
                            .ok()?;
                        let parsed = parse_uri_file_paths(&rep.value);
                        let valid: Vec<PathBuf> =
                            parsed.into_iter().filter(|p| p.is_file()).collect();
                        return if valid.is_empty() { None } else { Some(valid) };
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
        None
    }
}

#[cfg(target_os = "linux")]
pub use x11_owner::{set_x11_copied_files, try_read_x11_copied_files};

#[cfg(not(target_os = "linux"))]
pub fn set_x11_copied_files(_paths: Vec<PathBuf>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_and_uri_list_roundtrip() {
        let files = vec![
            PathBuf::from("/home/user/My Report.pdf"),
            PathBuf::from("/tmp/note.txt"),
        ];
        let gnome = format_gnome_copied_files(&files);
        assert!(String::from_utf8_lossy(&gnome).starts_with("copy\nfile:///home/user/My%20Report.pdf"));
        let parsed = parse_uri_file_paths(&gnome);
        assert_eq!(parsed, files);

        let urilist = format_text_uri_list(&files);
        assert_eq!(parse_uri_file_paths(&urilist), files);
    }
}
