//! Builds the prefilled GitHub issue behind "Report a problem".
//!
//! The apps never send anything: they show [`Report::environment`] to the
//! user and open [`Report::url`] in the browser, where the user completes the
//! bug form and decides whether to submit it.
//!
//! Issues are public, so the report only holds facts that identify the setup
//! and not the person: app version, install method, OS, desktop, device model
//! and, on the Hub, the version and platform of the connected Agent. Names
//! (user, Hub, Agent, games), addresses, paths, tokens and logs must stay out.

mod system;

use std::fmt::Write;

/// Bug form of the main repository; also used by the Decky plugin.
const NEW_BUG_URL: &str =
    "https://github.com/lobinuxsoft/capydeploy/issues/new?template=bug_report.yml";

/// Where vulnerabilities are explained and reported in private.
pub const SECURITY_URL: &str = "https://github.com/lobinuxsoft/capydeploy/security/policy";

/// Longest value kept from the system or from a connected Agent.
const MAX_VALUE_CHARS: usize = 80;

/// Which desktop app the report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Hub,
    Agent,
}

impl App {
    fn name(self) -> &'static str {
        match self {
            App::Hub => "CapyDeploy Hub",
            App::Agent => "CapyDeploy Agent",
        }
    }

    /// Option of the `component` dropdown in `bug_report.yml`.
    fn component(self) -> &'static str {
        match self {
            App::Hub => "hub (Desktop app)",
            App::Agent => "agent (Handheld app)",
        }
    }
}

/// What the Hub is connected to when the report is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteDevice {
    /// Desktop Agent or Decky plugin.
    Agent {
        version: String,
        platform: String,
    },
    /// SSH mode, with no Agent on the device.
    Ssh,
    NotConnected,
}

/// A prefilled issue, ready to show and to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// Text for the form's "Environment" field, one `- key: value` per line.
    pub environment: String,
    /// Address of the bug form with that text filled in.
    pub url: String,
}

impl Report {
    /// Builds the report for `app` with facts read from this system.
    ///
    /// `remote` only applies to the Hub.
    pub fn new(
        app: App,
        version: &str,
        install_method: Option<&str>,
        remote: Option<&RemoteDevice>,
    ) -> Self {
        Self::from_facts(
            app,
            version,
            install_method,
            remote,
            &system::Facts::read(app),
        )
    }

    fn from_facts(
        app: App,
        version: &str,
        install_method: Option<&str>,
        remote: Option<&RemoteDevice>,
        facts: &system::Facts,
    ) -> Self {
        let mut lines = Vec::new();
        let mut add = |key: &str, value: &str| {
            let value = clean(value);
            if !value.is_empty() {
                lines.push(format!("- {key}: {value}"));
            }
        };

        match install_method {
            Some(method) => add(app.name(), &format!("{version} ({method})")),
            None => add(app.name(), version),
        }
        add("OS", &facts.os);
        add("Desktop", &facts.desktop);
        add("Device", &facts.device);
        match remote {
            Some(RemoteDevice::Agent { version, platform }) => {
                add("Remote device", &format!("Agent {version} on {platform}"));
            }
            Some(RemoteDevice::Ssh) => add("Remote device", "SSH mode"),
            Some(RemoteDevice::NotConnected) => add("Remote device", "not connected"),
            None => {}
        }

        let environment = lines.join("\n");
        let url = format!(
            "{NEW_BUG_URL}&component={}&environment={}",
            percent_encode(app.component()),
            percent_encode(&environment)
        );
        Self { environment, url }
    }
}

/// Keeps `value` on one short line of plain characters, so nothing read from
/// the system or received from an Agent can add lines or markup to the issue.
fn clean(value: &str) -> String {
    let plain: String = value
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| c.is_alphanumeric() || " .,:_+-()".contains(*c))
        .take(MAX_VALUE_CHARS)
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Percent-encodes everything outside RFC 3986's unreserved set.
fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Writing to a String cannot fail.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> system::Facts {
        system::Facts {
            os: "Bazzite 43 (x86_64)".into(),
            desktop: "KDE (wayland)".into(),
            device: String::new(),
        }
    }

    #[test]
    fn hub_report_lists_the_setup() {
        let remote = RemoteDevice::Agent {
            version: "1.4.3".into(),
            platform: "steamdeck".into(),
        };
        let report =
            Report::from_facts(App::Hub, "1.5.7", Some("appimage"), Some(&remote), &facts());
        assert_eq!(
            report.environment,
            "- CapyDeploy Hub: 1.5.7 (appimage)\n\
             - OS: Bazzite 43 (x86_64)\n\
             - Desktop: KDE (wayland)\n\
             - Remote device: Agent 1.4.3 on steamdeck"
        );
    }

    #[test]
    fn url_opens_the_bug_form_with_the_same_text() {
        let report = Report::from_facts(App::Agent, "1.5.7", None, None, &facts());
        assert!(report.url.starts_with(
            "https://github.com/lobinuxsoft/capydeploy/issues/new?template=bug_report.yml\
             &component=agent%20%28Handheld%20app%29&environment=-%20CapyDeploy%20Agent%3A%201.5.7%0A"
        ));
        assert!(
            report
                .url
                .ends_with(&percent_encode("- Desktop: KDE (wayland)"))
        );
    }

    #[test]
    fn remote_device_covers_ssh_and_no_connection() {
        for (remote, text) in [
            (RemoteDevice::Ssh, "- Remote device: SSH mode"),
            (RemoteDevice::NotConnected, "- Remote device: not connected"),
        ] {
            let report = Report::from_facts(App::Hub, "1", None, Some(&remote), &facts());
            assert!(report.environment.ends_with(text));
        }
    }

    #[test]
    fn an_agent_cannot_inject_lines_or_markup() {
        let remote = RemoteDevice::Agent {
            version: "1.0\n## Pwned\n@someone".into(),
            platform: "[x](http://evil)<img>".repeat(20),
        };
        let report = Report::from_facts(App::Hub, "1.5.7", None, Some(&remote), &facts());
        let last = report.environment.lines().last().unwrap();
        assert_eq!(report.environment.lines().count(), 4);
        assert!(last.starts_with("- Remote device: Agent 1.0 Pwned someone on x(http:evil)img"));
        assert!(last.chars().count() <= MAX_VALUE_CHARS + "- Remote device: ".len());
    }

    #[test]
    fn components_match_the_issue_form() {
        let form = include_str!("../../../.github/ISSUE_TEMPLATE/bug_report.yml");
        for app in [App::Hub, App::Agent] {
            assert!(form.contains(&format!("- {}\n", app.component())));
        }
        assert!(form.contains("id: component"));
        assert!(form.contains("id: environment"));
    }

    #[test]
    fn encodes_non_ascii_as_utf8() {
        assert_eq!(percent_encode("ñ&=#?"), "%C3%B1%26%3D%23%3F");
    }
}
