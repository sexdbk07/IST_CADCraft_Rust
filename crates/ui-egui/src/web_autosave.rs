//! Autosave for the web build, which has no file system: the browser's storage keeps a DXF copy
//! of the current drawing while it has unsaved changes, and the next visit opens that copy as an
//! unsaved drawing (like Drawing Recovery on the desktop). The host calls [`WebAutosave::snapshot`]
//! when it saves its state (eframe does that every half minute and when the page is hidden) and
//! [`recover`] once at start.
//!
//! Browser storage is small (a few megabytes per site), so a drawing whose DXF is larger than
//! [`MAX_CHARS`] is not kept; the command line says so once for that drawing.

use serde_json::{Value, json};

use crate::CadApp;

/// The host storage key of the autosave copy.
pub const KEY: &str = "cadcraft.webAutosave";

/// The largest DXF kept in browser storage (characters).
pub const MAX_CHARS: usize = 4_000_000;

/// What has been written to storage, so an unchanged drawing is not encoded again.
#[derive(Default)]
pub struct WebAutosave {
    /// The drawing (uid) and the version of it (its document's address) last stored.
    stored: Option<(u64, usize)>,
    /// The drawing whose copy was too large, reported once.
    too_large: Option<u64>,
}

impl WebAutosave {
    /// What to put under [`KEY`] now: the current drawing as JSON (`{title, dxf}`) when it has
    /// unsaved changes that are not stored yet, an empty string when nothing is unsaved (the copy
    /// is no longer needed), `None` to leave storage as it is.
    pub fn snapshot(&mut self, app: &mut CadApp) -> Option<String> {
        let Some(st) = app.session.state().ok().filter(|st| st.is_dirty()) else {
            self.stored = None;
            return Some(String::new());
        };
        let version = (st.uid, std::sync::Arc::as_ptr(&st.doc) as usize);
        if self.stored == Some(version) {
            return None;
        }
        let title = st.title.clone();
        let dxf = cadcraft_io::write(&st.doc, "autosave.dxf").ok().and_then(|b| String::from_utf8(b).ok());
        let Some(dxf) = dxf.filter(|t| t.len() <= MAX_CHARS) else {
            if self.too_large != Some(st.uid) {
                self.too_large = Some(st.uid);
                app.session.echo(crate::tf!("{title} is too large for the browser's autosave copy; save it to keep your changes.", title = title));
            }
            // An older, smaller copy of another drawing must not come back in its place.
            self.stored = None;
            return Some(String::new());
        };
        self.stored = Some(version);
        Some(json!({ "title": title, "dxf": dxf }).to_string())
    }
}

/// Open the autosave copy `stored` (what [`WebAutosave::snapshot`] wrote) as an unsaved drawing.
/// False when there is none or it can't be read.
pub fn recover(app: &mut CadApp, stored: &str) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(stored) else { return false };
    let Some(dxf) = v.get("dxf").and_then(Value::as_str).filter(|d| !d.is_empty()) else { return false };
    let title = v.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).unwrap_or("Drawing");
    let data = cadcraft_engine::cmd::file::base64_encode(dxf.as_bytes());
    match app.run("recover", json!({ "data": data, "name": "autosave.dxf", "copy": true, "title": title })) {
        Ok(_) => {
            app.ui.start_tab = false;
            app.canvas.zoom_pending = true;
            app.session.echo(crate::tf!("Opened {title} from the browser's autosave copy: it has unsaved changes.", title = title));
            true
        }
        Err(e) => {
            app.session.echo(crate::tf!("The browser's autosave copy of {title} can't be opened: {error}", title = title, error = e));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_engine::Session;

    fn app() -> CadApp {
        CadApp::new(Session::new(), crate::Services::default())
    }

    /// The real DXF reader for RECOVER; false when another test installed other hooks first
    /// (they are set once per process).
    fn dxf_hooks() -> bool {
        cadcraft_engine::cmd::file::set_io(cadcraft_engine::cmd::file::IoHooks {
            read: |b, name| cadcraft_io::read(b, name).map_err(|e| e.to_string()),
            write: |d, name| cadcraft_io::write(d, name).map_err(|e| e.to_string()),
            plot: None,
        });
        let empty = cadcraft_engine::doc::Drawing::new_metric();
        let Ok(bytes) = cadcraft_io::write(&empty, "x.dxf") else { return false };
        cadcraft_engine::cmd::file::io().is_some_and(|h| (h.read)(&bytes, "x.dxf").is_ok())
    }

    #[test]
    fn web_autosave_keeps_unsaved_changes_and_brings_them_back() {
        if !dxf_hooks() {
            return;
        }
        let mut a = app();
        let mut saver = WebAutosave::default();
        assert_eq!(saver.snapshot(&mut a).as_deref(), Some(""), "nothing unsaved: no copy");
        a.run("line", json!({ "points": [[0, 0], [10, 5]] })).unwrap();
        let copy = saver.snapshot(&mut a).expect("a copy of the changed drawing");
        assert!(copy.contains("LINE"), "the copy holds the drawing");
        assert_eq!(saver.snapshot(&mut a), None, "unchanged since: not encoded again");

        // The next visit opens it as an unsaved drawing holding the line.
        let mut b = app();
        let before = b.session.docs.len();
        assert!(recover(&mut b, &copy));
        assert_eq!(b.session.docs.len(), before + 1);
        let st = b.session.state().unwrap();
        assert!(st.is_dirty(), "the recovered drawing has unsaved changes");
        assert!(st.doc.model.iter().any(|e| matches!(e.kind, cadcraft_engine::doc::EntityKind::Line(_))));
        assert!(!recover(&mut b, ""), "no copy: nothing opens");
        assert!(!recover(&mut b, "{\"dxf\": \"\"}"));
    }
}
