use crate::capability::{self, Capabilities, Capability, web_target};
use serde_json::json;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub enum Refusal {
    Denied { wanted: String, by: &'static str },
    Unrecorded(String),
}

pub type Outcome<T> = Result<Result<T, String>, Refusal>;

pub struct Gateway {
    grants: Capabilities,
    log: Option<File>,
    sequence: u64,
}

impl Gateway {
    pub fn new(grants: Capabilities, log: Option<File>) -> Self {
        Self {
            grants,
            log,
            sequence: 0,
        }
    }

    pub fn grants(&self) -> &Capabilities {
        &self.grants
    }

    pub fn read_file(&mut self, declared: &Capabilities, path: &str) -> Outcome<String> {
        self.file(declared, "fs.read", path, |path| {
            let file = File::open(path)?;
            if !file.metadata()?.is_file() {
                return Err(std::io::Error::other("not a regular file"));
            }
            let mut text = String::new();
            file.take(MAX_BODY_BYTES + 1).read_to_string(&mut text)?;
            if text.len() as u64 > MAX_BODY_BYTES {
                return Err(std::io::Error::other("larger than 16 MB"));
            }
            Ok(text)
        })
    }

    pub fn list_files(&mut self, declared: &Capabilities, path: &str) -> Outcome<Vec<String>> {
        self.file(declared, "fs.read", path, |path| {
            let mut names = fs::read_dir(path)?
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                .collect::<std::io::Result<Vec<_>>>()?;
            names.sort();
            Ok(names)
        })
    }

    pub fn write_file(
        &mut self,
        declared: &Capabilities,
        path: &str,
        text: &str,
    ) -> Outcome<()> {
        self.file(declared, "fs.write", path, |path| fs::write(path, text))
    }

    pub fn delete_file(&mut self, declared: &Capabilities, path: &str) -> Outcome<()> {
        self.file(declared, "fs.delete", path, |path| fs::remove_file(path))
    }

    fn file<T>(
        &mut self,
        declared: &Capabilities,
        action: &str,
        path: &str,
        perform: impl FnOnce(&Path) -> std::io::Result<T>,
    ) -> Outcome<T> {
        let follow = action != "fs.delete";
        let resolved = match capability::clean_path(path).and_then(|path| {
            resolve(Path::new(&path), follow).map_err(|error| format!("{path}: {error}"))
        }) {
            Ok(resolved) => resolved,
            Err(message) => {
                self.permit(declared, action, path, |held| {
                    capability::clean_path(path).is_ok_and(|clean| {
                        Capability::new(action, Some(&clean))
                            .is_ok_and(|wanted| held.covers(&wanted))
                    })
                })?;
                return Ok(Err(message));
            }
        };
        self.permit(declared, action, path, |held| {
            held.action == action
                && held.scope.as_deref().is_some_and(|scope| {
                    resolve(Path::new(scope), true)
                        .is_ok_and(|scope| resolved.starts_with(scope))
                })
        })?;
        self.record(action, path, || {
            perform(&resolved).map_err(|error| format!("{path}: {error}"))
        })
    }

    pub fn get(&mut self, declared: &Capabilities, address: &str) -> Outcome<String> {
        self.web(declared, "http.get", address, |agent| {
            agent.get(address).call()
        })
    }

    pub fn post(
        &mut self,
        declared: &Capabilities,
        address: &str,
        body: &str,
    ) -> Outcome<String> {
        self.web(declared, "http.post", address, |agent| {
            agent
                .post(address)
                .content_type("application/json")
                .send(body)
        })
    }

    fn web(
        &mut self,
        declared: &Capabilities,
        action: &str,
        address: &str,
        send: impl FnOnce(&ureq::Agent) -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Outcome<String> {
        let target = web_target(address);
        let shown = shown_address(address);
        let wanted = target.as_ref().ok().map(|target| Capability {
            action: action.to_owned(),
            scope: Some(target.clone()),
        });
        self.permit(declared, action, &shown, |held| {
            wanted.as_ref().is_some_and(|wanted| held.covers(wanted))
        })?;
        self.record(action, &shown, || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .timeout_global(Some(REQUEST_TIMEOUT))
                .max_redirects(0)
                .http_status_as_error(false)
                .proxy(None)
                .build()
                .into();
            let mut response = send(&agent).map_err(|error| error.to_string())?;
            let status = response.status();
            if !status.is_success() {
                return Err(format!("status {}", status.as_u16()));
            }
            response
                .body_mut()
                .with_config()
                .limit(MAX_BODY_BYTES)
                .read_to_string()
                .map_err(|error| error.to_string())
        })
    }

    pub fn variable(
        &mut self,
        declared: &Capabilities,
        name: &str,
    ) -> Result<Option<String>, Refusal> {
        self.exact(declared, "env.read", Some(name))?;
        self.record("env.read", name, || Ok(std::env::var(name).ok()))
            .map(|found| found.unwrap_or_default())
    }

    pub fn now(&mut self, declared: &Capabilities) -> Result<i64, Refusal> {
        self.exact(declared, "clock.now", None)?;
        Ok(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or_default())
    }

    pub fn random(&mut self, declared: &Capabilities, low: i64, high: i64) -> Outcome<i64> {
        self.exact(declared, "random.int", None)?;
        if low > high {
            return Ok(Err(format!("{low} is greater than {high}")));
        }
        let mut bytes = [0u8; 16];
        if let Err(error) = File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
            return Ok(Err(error.to_string()));
        }
        let width = (i128::from(high) - i128::from(low) + 1) as u128;
        let offset = (u128::from_le_bytes(bytes) % width) as i128;
        Ok(Ok((i128::from(low) + offset) as i64))
    }

    fn exact(
        &mut self,
        declared: &Capabilities,
        action: &str,
        scope: Option<&str>,
    ) -> Result<(), Refusal> {
        self.permit(declared, action, scope.unwrap_or_default(), |held| {
            held.action == action && held.scope.as_deref() == scope
        })
    }

    fn permit(
        &mut self,
        declared: &Capabilities,
        action: &str,
        target: &str,
        matches: impl Fn(&Capability) -> bool,
    ) -> Result<(), Refusal> {
        let by = if !declared.iter().any(&matches) {
            "the function's `uses` list"
        } else if !self.grants.iter().any(&matches) {
            "the permissions given to this run"
        } else {
            return Ok(());
        };
        self.write(&json!({ "event": "denied", "action": action, "target": target }))?;
        let wanted = if target.is_empty() {
            action.to_owned()
        } else {
            format!("{action}({})", capability::quote(target))
        };
        Err(Refusal::Denied { wanted, by })
    }

    fn record<T>(
        &mut self,
        action: &str,
        target: &str,
        perform: impl FnOnce() -> Result<T, String>,
    ) -> Outcome<T> {
        self.sequence += 1;
        let call = self.sequence;
        self.write(&json!({ "event": "intent", "call": call, "action": action, "target": target }))?;
        let outcome = perform();
        self.write(&json!({ "event": "result", "call": call, "ok": outcome.is_ok() }))?;
        Ok(outcome)
    }

    fn write(&mut self, entry: &serde_json::Value) -> Result<(), Refusal> {
        let Some(log) = &mut self.log else {
            return Ok(());
        };
        writeln!(log, "{entry}")
            .and_then(|()| log.sync_data())
            .map_err(|error| Refusal::Unrecorded(error.to_string()))
    }
}

fn shown_address(address: &str) -> String {
    match Url::parse(address) {
        Ok(mut url) => {
            url.set_query(None);
            url.set_fragment(None);
            let _ = url.set_password(None);
            let _ = url.set_username("");
            url.to_string()
        }
        Err(_) => "an invalid web address".to_owned(),
    }
}

fn resolve(path: &Path, follow: bool) -> std::io::Result<PathBuf> {
    if follow && fs::symlink_metadata(path).is_ok() {
        return path.canonicalize();
    }
    let absolute = std::path::absolute(path)?;
    match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => Ok(parent.canonicalize()?.join(name)),
        _ => absolute.canonicalize(),
    }
}
