//! Linux desktop integration for the CapyDeploy apps.
//!
//! On Wayland a window has no icon of its own: the compositor (KWin, Mutter…)
//! takes the window's `app_id`, looks for a `<app_id>.desktop` file in the
//! XDG data dirs and uses the `Icon=` from it. GTK uses the GLib program name
//! as the `app_id`, which by default is the binary name
//! (`capydeploy-hub-tauri`). No `.desktop` file has that name, so KDE falls
//! back to its generic Wayland icon (an orange "W").
//!
//! [`init`] fixes both halves before GTK starts:
//!
//! 1. It sets the program name to the app's desktop id (`capydeploy-hub`,
//!    `capydeploy-agent`), the same id the AppImage's `--install` entry uses.
//! 2. When there is no entry yet (the AppImage or the binary was run straight
//!    from a file manager), it writes the icon into the user's hicolor theme
//!    and a hidden (`NoDisplay=true`) `.desktop` file, so the compositor can
//!    find the icon without adding anything to the application menu. An entry
//!    that this crate did not write (for example the one `--install` creates)
//!    is never touched.
//!
//! On other platforms [`init`] does nothing.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// Marks a `.desktop` file written by this crate, so it can be refreshed
/// (for example when the AppImage moves) without overwriting user entries.
const MARKER: &str = "X-CapyDeploy-Generated=true";

/// What the desktop integration needs to know about one app.
#[derive(Debug, Clone, Copy)]
pub struct DesktopApp {
    /// Desktop file id without `.desktop`; also the Wayland `app_id` and the
    /// X11 `WM_CLASS`. Must match the AppImage's desktop id.
    pub id: &'static str,
    /// Human-readable name, e.g. "CapyDeploy Hub".
    pub name: &'static str,
    /// One-line description for the `.desktop` file.
    pub comment: &'static str,
    /// The app icon as PNG bytes (256x256).
    pub icon_png: &'static [u8],
}

/// Sets the program name and makes sure the compositor can find the icon.
///
/// Call it first thing in `run()`, before the Tauri builder creates any GTK
/// object. Failures are logged and never stop the app.
pub fn init(app: &DesktopApp) {
    #[cfg(target_os = "linux")]
    linux_init(app);
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

#[cfg(target_os = "linux")]
fn linux_init(app: &DesktopApp) {
    glib::set_prgname(Some(app.id));
    glib::set_application_name(app.name);

    let Some(data_home) = data_home(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
    else {
        tracing::warn!("desktop entry: no XDG_DATA_HOME or HOME, skipping");
        return;
    };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => {
            tracing::warn!("desktop entry: cannot resolve executable: {e}");
            return;
        }
    };
    let exec = exec_path(std::env::var_os("APPIMAGE"), exe);

    match ensure_entry(app, &data_home, &exec) {
        Ok(outcome) => tracing::debug!("desktop entry for {}: {outcome:?}", app.id),
        Err(e) => tracing::warn!("desktop entry for {}: {e}", app.id),
    }
}

/// What [`ensure_entry`] did with the `.desktop` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Wrote a new entry or refreshed one this crate wrote before.
    Written,
    /// Our entry was already up to date.
    UpToDate,
    /// An entry not written by this crate exists; it was left alone.
    UserEntry,
    /// The executable path cannot be put in an `Exec=` line; nothing written.
    UnsupportedPath,
}

/// `$XDG_DATA_HOME` when it is an absolute path, else `$HOME/.local/share`.
fn data_home(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home.map(PathBuf::from)
        && xdg.is_absolute()
    {
        return Some(xdg);
    }
    home.filter(|h| !h.is_empty())
        .map(|h| PathBuf::from(h).join(".local").join("share"))
}

/// The AppImage file when running inside one, else the binary itself.
fn exec_path(appimage: Option<OsString>, exe: PathBuf) -> PathBuf {
    appimage
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or(exe)
}

/// Writes the icon and, unless the user already has an entry, the hidden
/// `.desktop` file under `data_home`.
pub fn ensure_entry(app: &DesktopApp, data_home: &Path, exec: &Path) -> io::Result<Outcome> {
    let icon_dir = data_home.join("icons/hicolor/256x256/apps");
    write_if_changed(&icon_dir.join(format!("{}.png", app.id)), app.icon_png)?;

    let desktop = data_home
        .join("applications")
        .join(format!("{}.desktop", app.id));
    match std::fs::read_to_string(&desktop) {
        Ok(existing) if !is_ours(&existing) => return Ok(Outcome::UserEntry),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    let Some(content) = render_entry(app, exec) else {
        return Ok(Outcome::UnsupportedPath);
    };
    if write_if_changed(&desktop, content.as_bytes())? {
        Ok(Outcome::Written)
    } else {
        Ok(Outcome::UpToDate)
    }
}

fn is_ours(content: &str) -> bool {
    content.lines().any(|l| l.trim() == MARKER)
}

/// The `.desktop` file for `app`, or `None` if `exec` can't be expressed.
fn render_entry(app: &DesktopApp, exec: &Path) -> Option<String> {
    let exec = quote_exec(exec.to_str()?)?;
    Some(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec={exec}\n\
         Icon={id}\n\
         StartupWMClass={id}\n\
         Categories=Game;Development;\n\
         Terminal=false\n\
         NoDisplay=true\n\
         {MARKER}\n",
        name = app.name,
        comment = app.comment,
        id = app.id,
    ))
}

/// Quotes a path for an `Exec=` key as the Desktop Entry spec asks: inside
/// double quotes, `"`, `` ` ``, `$` and `\` get a backslash; then the string
/// escape doubles every backslash; `%` becomes `%%`. Control characters
/// (a newline would end the line) can't be expressed, so they give `None`.
fn quote_exec(path: &str) -> Option<String> {
    if path.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for c in path.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push_str("\\\\");
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    Some(out)
}

/// Writes `bytes` to `path` (via a temp file and rename) unless it already
/// holds exactly those bytes. Returns whether it wrote.
fn write_if_changed(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if std::fs::read(path).is_ok_and(|current| current == bytes) {
        return Ok(false);
    }
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("path has no parent directory"))?;
    std::fs::create_dir_all(dir)?;
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(".tmp");
    let tmp = dir.join(tmp_name);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: DesktopApp = DesktopApp {
        id: "capydeploy-hub",
        name: "CapyDeploy Hub",
        comment: "Deploy games to Steam Deck and Linux devices",
        icon_png: b"\x89PNG fake",
    };

    fn desktop_path(home: &Path) -> PathBuf {
        home.join("applications/capydeploy-hub.desktop")
    }

    #[test]
    fn data_home_prefers_absolute_xdg() {
        let got = data_home(Some("/x/data".into()), Some("/home/u".into()));
        assert_eq!(got, Some(PathBuf::from("/x/data")));
    }

    #[test]
    fn data_home_ignores_relative_or_empty_xdg() {
        let want = Some(PathBuf::from("/home/u/.local/share"));
        assert_eq!(data_home(Some("rel".into()), Some("/home/u".into())), want);
        assert_eq!(data_home(Some("".into()), Some("/home/u".into())), want);
        assert_eq!(data_home(None, None), None);
    }

    #[test]
    fn exec_prefers_appimage() {
        let exe = PathBuf::from("/tmp/.mount_x/usr/bin/capydeploy-hub-tauri");
        let got = exec_path(Some("/home/u/Hub.AppImage".into()), exe.clone());
        assert_eq!(got, PathBuf::from("/home/u/Hub.AppImage"));
        assert_eq!(exec_path(Some("".into()), exe.clone()), exe);
        assert_eq!(exec_path(None, exe.clone()), exe);
    }

    #[test]
    fn quote_exec_escapes_per_spec() {
        assert_eq!(quote_exec("/a b/c").as_deref(), Some("\"/a b/c\""));
        assert_eq!(quote_exec("/a$b").as_deref(), Some("\"/a\\\\$b\""));
        assert_eq!(quote_exec("/a\\b").as_deref(), Some("\"/a\\\\\\\\b\""));
        assert_eq!(quote_exec("/100%").as_deref(), Some("\"/100%%\""));
        assert_eq!(quote_exec("/a\nb"), None);
    }

    #[test]
    fn writes_icon_and_hidden_entry() {
        let dir = tempfile::tempdir().unwrap();
        let exec = Path::new("/home/u/CapyDeploy Hub.AppImage");
        let got = ensure_entry(&APP, dir.path(), exec).unwrap();
        assert_eq!(got, Outcome::Written);

        let icon = dir
            .path()
            .join("icons/hicolor/256x256/apps/capydeploy-hub.png");
        assert_eq!(std::fs::read(icon).unwrap(), APP.icon_png);

        let entry = std::fs::read_to_string(desktop_path(dir.path())).unwrap();
        assert!(entry.contains("\nIcon=capydeploy-hub\n"));
        assert!(entry.contains("\nStartupWMClass=capydeploy-hub\n"));
        assert!(entry.contains("\nNoDisplay=true\n"));
        assert!(entry.contains("\nExec=\"/home/u/CapyDeploy Hub.AppImage\"\n"));
        assert!(is_ours(&entry));
    }

    #[test]
    fn second_run_is_up_to_date_and_refreshes_on_move() {
        let dir = tempfile::tempdir().unwrap();
        ensure_entry(&APP, dir.path(), Path::new("/a/Hub.AppImage")).unwrap();
        let again = ensure_entry(&APP, dir.path(), Path::new("/a/Hub.AppImage")).unwrap();
        assert_eq!(again, Outcome::UpToDate);

        let moved = ensure_entry(&APP, dir.path(), Path::new("/b/Hub.AppImage")).unwrap();
        assert_eq!(moved, Outcome::Written);
        let entry = std::fs::read_to_string(desktop_path(dir.path())).unwrap();
        assert!(entry.contains("Exec=\"/b/Hub.AppImage\""));
    }

    #[test]
    fn leaves_user_entry_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = desktop_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user = "[Desktop Entry]\nName=CapyDeploy Hub\nExec=/opt/hub --run\n";
        std::fs::write(&path, user).unwrap();

        let got = ensure_entry(&APP, dir.path(), Path::new("/a/Hub.AppImage")).unwrap();
        assert_eq!(got, Outcome::UserEntry);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), user);
    }

    #[test]
    fn unsupported_path_writes_no_entry() {
        let dir = tempfile::tempdir().unwrap();
        let got = ensure_entry(&APP, dir.path(), Path::new("/a\nb")).unwrap();
        assert_eq!(got, Outcome::UnsupportedPath);
        assert!(!desktop_path(dir.path()).exists());
    }
}
