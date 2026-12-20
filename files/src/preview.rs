//! Live Quick Look selection and native open/reveal fallbacks.
//! Only the worker invokes desktop programs. Hosted requests go to the WM.

use makepad_wm_api::{viewer_for, WmEvent};
use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use std::process::Command;

/// Resolve the app `id`'s binary beside the running executable
/// (`makepad_wm_api::sibling_app`, the registry's `makepad-app-<id>`).
pub fn sibling_bin(id: &str) -> Option<PathBuf> {
    makepad_wm_api::sibling_app(id)
}

/// What came of a Quick Look request.
pub enum Preview {
    /// A viewer window is showing the file; the status line to say so.
    Shown(String),
    /// No viewer could show it — the caller may fall back to its own panel.
    NoViewer(String),
}

pub(crate) fn demo_preview(fs: &dyn crate::vfs::Vfs) -> Option<Preview> {
    fs.is_demo().then(|| Preview::NoViewer("External previews are not in this demo".to_string()))
}

/// The local sheet and a WM preview can each be dismissed independently.
#[derive(Default)]
pub struct PreviewHost {
    path: Option<PathBuf>,
    hosted: Option<PathBuf>,
}

impl PreviewHost {
    pub fn showing(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn open(&mut self, path: &Path) {
        self.path = Some(path.to_owned());
    }

    pub fn retarget(&mut self, path: &Path) -> bool {
        if self.path.is_none() || self.showing() == Some(path) {
            return false;
        }
        self.open(path);
        true
    }

    pub fn close(&mut self) {
        self.path = None;
    }

    /// What the WM's Quick Look panel is showing, as the WM last reported it.
    /// This is set by [`Self::on_wm_event`] and by nothing else, which is what
    /// keeps it from going stale.
    pub fn hosted_showing(&self) -> Option<&Path> {
        self.hosted.as_deref()
    }

    /// The panel's state, from the window manager. Everything the app does
    /// about previews follows from this rather than from what it last asked
    /// for.
    pub fn on_wm_event(&mut self, event: &WmEvent) -> bool {
        match event {
            WmEvent::PreviewShown { path } => {
                self.hosted = Some(PathBuf::from(path));
                true
            }
            WmEvent::PreviewHidden => {
                self.hosted = None;
                true
            }
            _ => false,
        }
    }

}

/// Open a file in a sibling app or through the desktop's default handler.
pub fn open_native(path: &Path, app: Option<&str>) -> String {
    let name = crate::model::display_name(path);
    let Ok(real) = crate::vfs::vfs().native_path(path) else {
        return format!("Opening {name} is unavailable on this filesystem");
    };
    let path = real.as_path();
    let viewer = app.unwrap_or_else(|| viewer_for(path));
    #[cfg(not(target_arch = "wasm32"))]
    if !viewer.is_empty() {
        if let Some(bin) = sibling_bin(viewer) {
            match Command::new(bin).arg(path).spawn() {
                Ok(_) => return format!("Opening {name} in {viewer}"),
                Err(error) if app.is_some() => return format!("Could not start {viewer}: {error}"),
                Err(_) => {}
            }
        }
        if app.is_some() { return format!("{viewer} is unavailable"); }
    }
    if crate::model::is_makepados() {
        return format!("No application available for {name} in {viewer}");
    }
    match os_open(path) {
        Ok(()) => format!("Opening {name}"),
        Err(error) => format!("Could not open {name}: {error}"),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn os_open(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn().map(|_| ())
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open").arg(path).spawn().map(|_| ())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = path;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "opening files is supported on macOS and Linux",
        ))
    }
}

/// Hand `path` to the platform's own file manager, selected in its folder
/// (Finder, Explorer; on Linux the desktop's folder window for its parent).
pub fn show_in_file_manager(path: &Path) -> String {
    let name = crate::model::display_name(path);
    let label = crate::menu::file_manager_label();
    let Ok(real) = crate::vfs::vfs().native_path(path) else {
        return format!("{label} is not available on this filesystem");
    };
    match os_reveal(&real) {
        Ok(()) => format!("Showing {name} in the file manager"),
        Err(error) => format!("Could not show {name} in the file manager: {error}"),
    }
}

/// No shell anywhere: the path is one argument to the file manager's own
/// executable, never text a shell parses.
#[cfg(not(target_arch = "wasm32"))]
fn os_reveal(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg("-R").arg(path).spawn().map(|_| ())
    }
    #[cfg(windows)]
    {
        // Explorer parses `/select,<path>` itself and does not understand
        // the quoting Rust adds around an argument with spaces, so the flag
        // and the quoted path go over as one raw argument. A Windows path
        // cannot contain `"`, so the quotes cannot be broken out of.
        use std::os::windows::process::CommandExt;
        Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .map(|_| ())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // xdg-open has no "select this item": open the folder it is in.
        let folder = path.parent().unwrap_or(path);
        Command::new("xdg-open").arg(folder).spawn().map(|_| ())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "there is no file manager on this platform",
        ))
    }
}

#[cfg(target_arch = "wasm32")]
fn os_reveal(_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "there is no file manager in this demo",
    ))
}

#[cfg(target_arch = "wasm32")]
fn os_open(_path: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "opening files is not in this demo",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use makepad_wm_api::WmRequest;

    #[test]
    fn the_shared_table_picks_the_viewer() {
        // files keeps no association table of its own: every kind it shows
        // is routed by makepad_wm_api, and the kinds it thumbnails are exactly the
        // ones the picture and video viewers claim.
        for ext in crate::model::IMAGE_EXTS {
            assert_eq!(viewer_for(&PathBuf::from(format!("/a/x.{ext}"))), "image");
        }
        for ext in crate::model::PLAYABLE_VIDEO_EXTS {
            assert_eq!(viewer_for(&PathBuf::from(format!("/a/x.{ext}"))), "video");
        }
        // Code falls to the terminal's pager; plain text documents open in Write.
        assert_eq!(viewer_for(Path::new("/a/m.rs")), "terminal");
        assert_eq!(viewer_for(Path::new("/a/n.txt")), "write");
        // Every type this browser names in its Kind column has an owner, and
        // none of them is decided in this crate.
        assert_eq!(viewer_for(Path::new("/a/d.pdf")), "pdf");
        assert_eq!(viewer_for(Path::new("/a/t.csv")), "sheets");
        assert_eq!(viewer_for(Path::new("/a/p.html")), "browser");
    }

    #[test]
    fn the_panels_state_comes_from_the_window_manager() {
        let mut host = PreviewHost::default();
        assert!(host.hosted_showing().is_none());
        // Asking for a preview proves nothing; only the WM saying so does.
        assert!(host.on_wm_event(&WmEvent::PreviewShown {
            path: "/a/x.png".to_string()
        }));
        assert_eq!(host.hosted_showing(), Some(Path::new("/a/x.png")));
        // Dialing to another file is the WM telling us again.
        host.on_wm_event(&WmEvent::PreviewShown {
            path: "/a/y.png".to_string(),
        });
        assert_eq!(host.hosted_showing(), Some(Path::new("/a/y.png")));
        assert!(host.on_wm_event(&WmEvent::PreviewHidden));
        assert!(host.hosted_showing().is_none());
        // Events that are not about the panel leave it alone.
        assert!(!host.on_wm_event(&WmEvent::Focus { focused: true }));
        // And the standalone half is a different question entirely.
        assert!(host.showing().is_none());
    }

    #[test]
    fn only_a_visible_sheet_tracks_new_selections() {
        let mut host = PreviewHost::default();
        let a = Path::new("/a.txt");
        let b = Path::new("/folder");
        assert!(!host.retarget(a));
        host.open(a);
        assert!(!host.retarget(a));
        assert!(host.retarget(b));
        assert_eq!(host.showing(), Some(b));
        host.close();
        assert!(!host.retarget(a));
        assert!(host.showing().is_none());
    }

    #[test]
    fn requests_carry_the_path_the_wm_reads_back() {
        // A quote or a backslash in a filename must survive the envelope.
        let req = WmRequest::Preview {
            app: None,
            path: "/q\"uote\\x.png".to_string(),
        };
        assert_eq!(WmRequest::parse(&req.to_json()), Some(req));
    }
}
