use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;
use url::{Host, Url};

pub const ACTIONS: [&str; 11] = [
    "fs.read",
    "fs.write",
    "fs.delete",
    "http.get",
    "http.post",
    "env.read",
    "clock.now",
    "random.int",
    "ai.ask",
    "tools.call",
    "progress.keep",
];

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Capability {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

pub type Capabilities = BTreeSet<Capability>;

impl Capability {
    pub fn new(action: &str, scope: Option<&str>) -> Result<Self, String> {
        if !ACTIONS.contains(&action) {
            return Err(format!("unknown permission `{action}`"));
        }
        let scope = match (needs_scope(action), scope) {
            (true, None) => {
                return Err(format!(
                    "`{action}` needs a target, for example `{action}({:?})`",
                    example_scope(action)
                ));
            }
            (false, Some(_)) => return Err(format!("`{action}` does not take a target")),
            (_, scope) => scope,
        };
        let scope = scope.map(|raw| normalise_scope(action, raw)).transpose()?;
        Ok(Self {
            action: action.to_owned(),
            scope,
        })
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        match text.split_once('(') {
            None => Self::new(text, None),
            Some((action, rest)) => {
                let scope = rest
                    .strip_suffix(')')
                    .and_then(|inner| serde_json::from_str::<String>(inner.trim()).ok())
                    .ok_or_else(|| {
                        format!("write `{text}` as `action(\"target\")` with double quotes")
                    })?;
                Self::new(action.trim(), Some(&scope))
            }
        }
    }

    pub fn covers(&self, other: &Self) -> bool {
        if self.action != other.action {
            return false;
        }
        match (&self.scope, &other.scope) {
            (None, None) => true,
            (Some(wide), Some(narrow)) => match self.action.as_str() {
                "env.read" | "ai.ask" => wide == narrow,
                "http.get" | "http.post" | "tools.call" => prefix_covers(wide, narrow),
                _ => path_covers(wide, narrow),
            },
            _ => false,
        }
    }

    pub fn describe(&self) -> String {
        let target = self.scope.as_deref().unwrap_or_default();
        match self.action.as_str() {
            "fs.read" => format!("read files under {target}"),
            "fs.write" => format!("create and change files under {target}"),
            "fs.delete" => format!("delete files under {target}"),
            "http.get" => format!("send GET requests to {target}"),
            "http.post" => format!("send data to {target}"),
            "env.read" => format!("read the environment variable {target}"),
            "clock.now" => "read the current time".to_owned(),
            "random.int" => "generate random numbers".to_owned(),
            "ai.ask" => format!("send text to the AI model {target}, which costs money"),
            "tools.call" => format!("use the tool {target}"),
            "progress.keep" => "remember things between runs".to_owned(),
            other => other.to_owned(),
        }
    }
}

impl fmt::Display for Capability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.scope {
            None => f.write_str(&self.action),
            Some(scope) => write!(f, "{}({})", self.action, quote(scope)),
        }
    }
}

pub fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

pub fn covered(set: &Capabilities, wanted: &Capability) -> bool {
    set.iter().any(|held| held.covers(wanted))
}

pub fn list(set: &Capabilities) -> String {
    set.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn needs_scope(action: &str) -> bool {
    !matches!(action, "clock.now" | "random.int" | "progress.keep")
}

fn example_scope(action: &str) -> &'static str {
    match action {
        "http.get" | "http.post" => "api.github.com/repos/acme/app",
        "env.read" => "LOG_LEVEL",
        "ai.ask" => "claude-opus-5-6",
        "tools.call" => "github/create_issue",
        _ => "data",
    }
}

fn normalise_scope(action: &str, raw: &str) -> Result<String, String> {
    match action {
        "env.read" => {
            let valid =
                !raw.is_empty() && raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if valid {
                Ok(raw.to_owned())
            } else {
                Err(format!("`{raw}` is not an environment variable name"))
            }
        }
        "ai.ask" | "tools.call" => {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/');
            let whole = raw.split('/').all(|part| !part.is_empty());
            if whole && raw.chars().all(plain) {
                Ok(raw.to_owned())
            } else {
                Err(format!(
                    "`{raw}` is not a valid name here; write it like \"{}\"",
                    example_scope(action)
                ))
            }
        }
        "http.get" | "http.post" => {
            if raw.contains("://") {
                return Err("leave the scheme out of a web target, for example \"api.github.com/repos/acme/app\"".to_owned());
            }
            if raw.contains(['*', '?', '#', '@']) {
                return Err(format!(
                    "`{raw}` must be a plain host with an optional path"
                ));
            }
            web_target(&format!("https://{raw}"))
        }
        _ => clean_path(raw),
    }
}

pub fn clean_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.contains('\0') || raw.chars().any(char::is_control) {
        return Err("a file path cannot be empty or contain control characters".to_owned());
    }
    let absolute = raw.starts_with('/');
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("`{raw}` must not contain `..`")),
            part => parts.push(part),
        }
    }
    let joined = parts.join("/");
    Ok(match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    })
}

pub fn web_target(address: &str) -> Result<String, String> {
    let url = Url::parse(address)
        .map_err(|error| format!("`{address}` is not a web address: {error}"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("web addresses must not contain a username or password".to_owned());
    }
    let host = url
        .host()
        .ok_or_else(|| format!("`{address}` has no host"))?;
    let port = match url.scheme() {
        "https" => url.port(),
        "http" if is_loopback(&host) => Some(url.port().unwrap_or(80)),
        "http" => return Err("only https addresses are allowed, except on this machine".to_owned()),
        other => return Err(format!("`{other}` addresses are not supported")),
    };
    let path = url.path();
    let lowered = path.to_ascii_lowercase();
    if lowered.contains("%2f") || lowered.contains("%5c") || path.contains("//") {
        return Err(format!("`{path}` hides path separators"));
    }
    let port = port.map(|port| format!(":{port}")).unwrap_or_default();
    Ok(format!("{host}{port}{}", path.trim_end_matches('/')))
}

fn is_loopback(host: &Host<&str>) -> bool {
    match host {
        Host::Domain(name) => *name == "localhost",
        Host::Ipv4(address) => address.is_loopback(),
        Host::Ipv6(address) => address.is_loopback(),
    }
}

fn path_covers(wide: &str, narrow: &str) -> bool {
    match wide {
        "/" => narrow.starts_with('/'),
        "." => !narrow.starts_with('/'),
        _ => prefix_covers(wide, narrow),
    }
}

fn prefix_covers(wide: &str, narrow: &str) -> bool {
    narrow
        .strip_prefix(wide)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(text: &str) -> Capability {
        Capability::parse(text).unwrap()
    }

    #[test]
    fn scopes_match_whole_components() {
        assert!(cap(r#"fs.read("data")"#).covers(&cap(r#"fs.read("./data/a.txt")"#)));
        assert!(!cap(r#"fs.read("data")"#).covers(&cap(r#"fs.read("database")"#)));
        assert!(!cap(r#"fs.read("data")"#).covers(&cap(r#"fs.delete("data")"#)));
        assert!(!cap(r#"fs.read(".")"#).covers(&cap(r#"fs.read("/etc")"#)));
        assert!(!cap(r#"http.get("a.com")"#).covers(&cap(r#"http.get("a.com.evil.net")"#)));
        assert!(!cap(r#"http.get("a.com/x")"#).covers(&cap(r#"http.get("a.com/xy")"#)));
        assert!(!cap(r#"http.get("a.com")"#).covers(&cap(r#"http.get("a.com:8443")"#)));
    }

    #[test]
    fn addresses_are_resolved_before_matching() {
        assert_eq!(web_target("https://A.com/x/../y/").unwrap(), "a.com/y");
        assert_eq!(web_target("https://a.com/x/%2e%2e/y").unwrap(), "a.com/y");
        assert_eq!(web_target("http://2130706433/").unwrap(), "127.0.0.1:80");
        for bad in [
            "http://a.com",
            "https://a.com@evil.net/",
            "https://a.com/x%2f..%2fy",
            "file:///etc/passwd",
        ] {
            assert!(web_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn invalid_scopes_are_rejected() {
        for bad in [
            "fs.read",
            r#"fs.read("../x")"#,
            r#"http.get("*")"#,
            r#"http.get("https://a.com")"#,
            r#"clock.now("x")"#,
            r#"shell.run("ls")"#,
        ] {
            assert!(Capability::parse(bad).is_err(), "{bad}");
        }
    }
}
