//! How the running app was installed, which decides the asset to download
//! and how to replace it.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::UpdateError;

/// Linux archive with the raw Hub and Agent binaries.
pub const LINUX_ARCHIVE: &str = "capydeploy-linux-amd64.tar.gz";
/// Windows archive with the Hub and Agent executables.
pub const WINDOWS_ARCHIVE: &str = "capydeploy-windows-amd64.zip";

/// Which CapyDeploy desktop app is updating itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Hub,
    Agent,
}

impl App {
    /// AppImage asset name produced by `release.yml`.
    pub fn appimage_asset(self) -> &'static str {
        match self {
            App::Hub => "CapyDeploy_Hub.AppImage",
            App::Agent => "CapyDeploy_Agent.AppImage",
        }
    }

    /// Binary name inside the Linux archive.
    pub fn linux_binary(self) -> &'static str {
        match self {
            App::Hub => "capydeploy-hub-tauri",
            App::Agent => "capydeploy-agent-tauri",
        }
    }

    /// Executable name inside the Windows archive.
    pub fn windows_binary(self) -> &'static str {
        match self {
            App::Hub => "capydeploy-hub-tauri.exe",
            App::Agent => "capydeploy-agent-tauri.exe",
        }
    }
}

/// The way the running copy was installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    /// Running from an AppImage; the file at `path` gets replaced.
    AppImage { path: PathBuf },
    /// Raw Linux binary from the tar.gz archive.
    LinuxBinary { exe: PathBuf },
    /// Raw Windows executable from the zip archive.
    WindowsBinary { exe: PathBuf },
}

impl InstallTarget {
    /// Detects the install method of the current process.
    ///
    /// Call this at startup: after a binary is replaced on Linux,
    /// `current_exe()` points at a deleted file.
    pub fn detect() -> Result<Self, UpdateError> {
        let exe = std::env::current_exe()?;
        Self::detect_from(std::env::consts::OS, std::env::var_os("APPIMAGE"), exe)
    }

    /// Pure detection logic, split out for tests.
    pub fn detect_from(
        os: &str,
        appimage: Option<OsString>,
        exe: PathBuf,
    ) -> Result<Self, UpdateError> {
        match os {
            "linux" => match appimage.filter(|p| !p.is_empty()) {
                Some(path) => Ok(Self::AppImage { path: path.into() }),
                None => Ok(Self::LinuxBinary { exe }),
            },
            "windows" => Ok(Self::WindowsBinary { exe }),
            other => Err(UpdateError::Unsupported(format!(
                "self-update is not available on {other}"
            ))),
        }
    }

    /// Release asset to download for this target.
    pub fn asset_name(&self, app: App) -> &'static str {
        match self {
            Self::AppImage { .. } => app.appimage_asset(),
            Self::LinuxBinary { .. } => LINUX_ARCHIVE,
            Self::WindowsBinary { .. } => WINDOWS_ARCHIVE,
        }
    }

    /// Short label for the UI and logs.
    pub fn method(&self) -> &'static str {
        match self {
            Self::AppImage { .. } => "appimage",
            Self::LinuxBinary { .. } => "linux-binary",
            Self::WindowsBinary { .. } => "windows-binary",
        }
    }

    /// Spawns the updated app with `args`. The caller exits right after.
    pub fn relaunch<I>(&self, args: I) -> std::io::Result<()>
    where
        I: IntoIterator<Item = OsString>,
    {
        let mut cmd = match self {
            Self::AppImage { path } => {
                // `--run` skips the AppRun install prompt.
                let mut c = std::process::Command::new(path);
                c.arg("--run");
                c
            }
            Self::LinuxBinary { exe } | Self::WindowsBinary { exe } => {
                std::process::Command::new(exe)
            }
        };
        cmd.args(args).spawn().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exe() -> PathBuf {
        PathBuf::from("/opt/capy/capydeploy-hub-tauri")
    }

    #[test]
    fn appimage_env_wins_on_linux() {
        let t = InstallTarget::detect_from(
            "linux",
            Some("/home/deck/.local/bin/CapyDeploy_Agent.AppImage".into()),
            exe(),
        )
        .unwrap();
        assert_eq!(
            t,
            InstallTarget::AppImage {
                path: "/home/deck/.local/bin/CapyDeploy_Agent.AppImage".into()
            }
        );
        assert_eq!(t.asset_name(App::Agent), "CapyDeploy_Agent.AppImage");
        assert_eq!(t.method(), "appimage");
    }

    #[test]
    fn empty_appimage_env_is_ignored() {
        let t = InstallTarget::detect_from("linux", Some(OsString::new()), exe()).unwrap();
        assert_eq!(t, InstallTarget::LinuxBinary { exe: exe() });
        assert_eq!(t.asset_name(App::Hub), LINUX_ARCHIVE);
    }

    #[test]
    fn windows_uses_zip() {
        let t = InstallTarget::detect_from("windows", None, "C:\\capy\\hub.exe".into()).unwrap();
        assert_eq!(t.asset_name(App::Hub), WINDOWS_ARCHIVE);
        assert_eq!(t.method(), "windows-binary");
    }

    #[test]
    fn other_platforms_are_unsupported() {
        assert!(matches!(
            InstallTarget::detect_from("macos", None, exe()),
            Err(UpdateError::Unsupported(_))
        ));
    }

    #[test]
    fn binary_names() {
        assert_eq!(App::Hub.linux_binary(), "capydeploy-hub-tauri");
        assert_eq!(App::Agent.windows_binary(), "capydeploy-agent-tauri.exe");
        assert_eq!(App::Hub.appimage_asset(), "CapyDeploy_Hub.AppImage");
    }
}
