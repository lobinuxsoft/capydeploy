//! Facts about the system that are safe to publish.

use crate::App;

/// Empty strings are facts that could not be read; the report skips them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    /// OS name and version, with the CPU architecture.
    pub os: String,
    /// Desktop environment and session type (Linux).
    pub desktop: String,
    /// Device model, only for the Agent: it tells a Steam Deck from other
    /// handhelds (Linux).
    pub device: String,
}

impl Facts {
    pub fn read(app: App) -> Self {
        Self {
            os: format!("{} ({})", os_name(), std::env::consts::ARCH),
            desktop: desktop(),
            device: match app {
                App::Hub => String::new(),
                App::Agent => device_model(),
            },
        }
    }
}

#[cfg(target_os = "linux")]
fn os_name() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|content| parse_os_release(&content))
        .unwrap_or_else(|| "Linux".into())
}

#[cfg(windows)]
fn os_name() -> String {
    let v = windows_version::OsVersion::current();
    // Windows 11 still reports 10.0; its builds start at 22000.
    let name = if v.major == 10 && v.build >= 22000 {
        "Windows 11"
    } else {
        "Windows"
    };
    format!("{name} {}.{}.{}", v.major, v.minor, v.build)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn os_name() -> String {
    std::env::consts::OS.into()
}

/// `PRETTY_NAME`, plus `VERSION_ID` when the name doesn't carry it
/// (SteamOS only says "SteamOS").
#[cfg(any(target_os = "linux", test))]
fn parse_os_release(content: &str) -> Option<String> {
    let field = |key: &str| {
        content
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(|value| value.trim().trim_matches(['"', '\'']))
            .filter(|value| !value.is_empty())
    };
    let name = field("PRETTY_NAME").or_else(|| field("NAME"))?;
    Some(match field("VERSION_ID") {
        Some(version) if !name.contains(version) => format!("{name} {version}"),
        _ => name.into(),
    })
}

#[cfg(target_os = "linux")]
fn desktop() -> String {
    let var = |name| std::env::var(name).unwrap_or_default();
    match (var("XDG_CURRENT_DESKTOP"), var("XDG_SESSION_TYPE")) {
        (desktop, session) if session.is_empty() => desktop,
        (desktop, session) if desktop.is_empty() => session,
        (desktop, session) => format!("{desktop} ({session})"),
    }
}

#[cfg(not(target_os = "linux"))]
fn desktop() -> String {
    String::new()
}

#[cfg(target_os = "linux")]
fn device_model() -> String {
    let dmi = |name| {
        std::fs::read_to_string(format!("/sys/class/dmi/id/{name}"))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    format!("{} {}", dmi("sys_vendor"), dmi("product_name"))
}

#[cfg(not(target_os = "linux"))]
fn device_model() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_release_uses_the_pretty_name() {
        let content = "NAME=\"Bazzite\"\nPRETTY_NAME=\"Bazzite 43 (Kinoite)\"\nVERSION_ID=43\n";
        assert_eq!(
            parse_os_release(content).as_deref(),
            Some("Bazzite 43 (Kinoite)")
        );
    }

    #[test]
    fn os_release_adds_a_missing_version() {
        let content = "NAME=\"SteamOS\"\nPRETTY_NAME=\"SteamOS\"\nVERSION_ID=3.7.22\n";
        assert_eq!(parse_os_release(content).as_deref(), Some("SteamOS 3.7.22"));
    }

    #[test]
    fn os_release_without_a_name_is_none() {
        assert_eq!(parse_os_release("PRETTY_NAME=\"\"\nID=x\n"), None);
    }

    #[test]
    fn reads_this_system() {
        assert!(Facts::read(App::Agent).os.contains(std::env::consts::ARCH));
    }
}
