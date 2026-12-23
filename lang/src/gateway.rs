use crate::capability::{self, Capabilities, Capability, web_target};
use crate::helpers::{Models, Progress, Tools};
use crate::value::ResponseValue;
use serde_json::json;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

const MAX_BODY_BYTES: u64 = 16 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const AI_TOKENS: u64 = 100_000;
const MANAGED_HEADERS: [&str; 7] = [
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "te",
    "trailer",
    "upgrade",
];

pub enum Refusal {
    Denied { wanted: String, by: &'static str },
    Unrecorded(String),
}

pub type Outcome<T> = Result<Result<T, String>, Refusal>;

pub struct Gateway {
    grants: Capabilities,
    log: Option<File>,
    sequence: u64,
    pub models: Models,
    pub tools: Tools,
    pub progress: Option<Progress>,
    pub deadline: Instant,
}

impl Gateway {
    pub fn new(grants: Capabilities, log: Option<File>) -> Self {
        Self {
            grants,
            log,
            sequence: 0,
            models: Models {
                client: None,
                tokens_left: AI_TOKENS,
            },
            tools: Tools::default(),
            progress: None,
            deadline: Instant::now() + REQUEST_TIMEOUT,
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

    pub fn write_file(&mut self, declared: &Capabilities, path: &str, text: &str) -> Outcome<()> {
        self.file(declared, "fs.write", path, |path| fs::write(path, text))
    }

    pub fn delete_file(&mut self, declared: &Capabilities, path: &str) -> Outcome<()> {
        self.file(declared, "fs.delete", path, |path| fs::remove_file(path))
    }

    pub fn exists(&mut self, declared: &Capabilities, path: &str) -> Outcome<bool> {
        self.file(declared, "fs.read", path, |path| Ok(path.exists()))
    }

    pub fn append_file(&mut self, declared: &Capabilities, path: &str, text: &str) -> Outcome<()> {
        self.file(declared, "fs.write", path, |path| {
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)?
                .write_all(text.as_bytes())
        })
    }

    pub fn make_folder(&mut self, declared: &Capabilities, path: &str) -> Outcome<()> {
        self.file(declared, "fs.write", path, |path| {
            match fs::create_dir(path) {
                Err(_) if path.is_dir() => Ok(()),
                other => other,
            }
        })
    }

    pub fn copy_file(&mut self, declared: &Capabilities, from: &str, to: &str) -> Outcome<()> {
        self.transfer(declared, from, to, false)
    }

    pub fn move_file(&mut self, declared: &Capabilities, from: &str, to: &str) -> Outcome<()> {
        self.transfer(declared, from, to, true)
    }

    fn transfer(
        &mut self,
        declared: &Capabilities,
        from: &str,
        to: &str,
        moving: bool,
    ) -> Outcome<()> {
        let source = self.locate(declared, "fs.read", from)?;
        let removed = if moving {
            Some(self.locate(declared, "fs.delete", from)?)
        } else {
            None
        };
        let target = self.locate(declared, "fs.write", to)?;
        let (source, target) = match (source, target) {
            (Ok(source), Ok(target)) => (source, target),
            (Err(problem), _) | (_, Err(problem)) => return Ok(Err(problem)),
        };
        if removed.is_some_and(|removed| removed.as_ref() != Ok(&source)) {
            return Ok(Err(format!("{from}: links cannot be moved")));
        }
        let action = if moving { "fs.move" } else { "fs.copy" };
        self.record(action, &format!("{from} to {to}"), || {
            let about = |error: std::io::Error| format!("{from}: {error}");
            if !fs::metadata(&source).map_err(about)?.is_file() {
                return Err(format!("{from}: not a regular file"));
            }
            if source == target {
                return Ok(());
            }
            if moving && fs::rename(&source, &target).is_ok() {
                return Ok(());
            }
            fs::copy(&source, &target).map_err(|error| format!("{to}: {error}"))?;
            if moving {
                fs::remove_file(&source).map_err(about)?;
            }
            Ok(())
        })
    }

    fn locate(&mut self, declared: &Capabilities, action: &str, path: &str) -> Outcome<PathBuf> {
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
                    resolve(Path::new(scope), true).is_ok_and(|scope| resolved.starts_with(scope))
                })
        })?;
        Ok(Ok(resolved))
    }

    fn file<T>(
        &mut self,
        declared: &Capabilities,
        action: &str,
        path: &str,
        perform: impl FnOnce(&Path) -> std::io::Result<T>,
    ) -> Outcome<T> {
        let resolved = match self.locate(declared, action, path)? {
            Ok(resolved) => resolved,
            Err(message) => return Ok(Err(message)),
        };
        self.record(action, path, || {
            perform(&resolved).map_err(|error| format!("{path}: {error}"))
        })
    }

    pub fn get(&mut self, declared: &Capabilities, address: &str) -> Outcome<String> {
        let response = self.request(declared, "GET", address, &[], "")?;
        Ok(response.and_then(only_success))
    }

    pub fn post(&mut self, declared: &Capabilities, address: &str, body: &str) -> Outcome<String> {
        let response = self.request(declared, "POST", address, &[], body)?;
        Ok(response.and_then(only_success))
    }

    pub fn request(
        &mut self,
        declared: &Capabilities,
        method: &str,
        address: &str,
        headers: &[(String, String)],
        body: &str,
    ) -> Outcome<ResponseValue> {
        let action = web_action(method).unwrap_or("http.post");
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
            let mut request = ureq::http::Request::builder().method(method).uri(address);
            for (name, value) in headers {
                if MANAGED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
                    return Err(format!("the header `{name}` is set for you"));
                }
                request = request.header(name, value);
            }
            let typed = headers
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case("content-type"));
            if method != "GET" && !typed {
                request = request.header("content-type", "application/json");
            }
            let badly = |_| "a header name or value is not valid".to_owned();
            let outcome = if method == "GET" {
                agent.run(request.body(()).map_err(badly)?)
            } else {
                agent.run(request.body(body).map_err(badly)?)
            };
            let mut response = outcome.map_err(|error| error.to_string())?;
            let headers = response
                .headers()
                .iter()
                .filter_map(|(name, value)| {
                    Some((name.to_string(), value.to_str().ok()?.to_owned()))
                })
                .collect();
            Ok(ResponseValue {
                status: response.status().as_u16(),
                headers,
                body: response
                    .body_mut()
                    .with_config()
                    .limit(MAX_BODY_BYTES)
                    .read_to_string()
                    .map_err(|error| error.to_string())?,
            })
        })
    }

    pub fn ask(&mut self, declared: &Capabilities, model: &str, prompt: &str) -> Outcome<String> {
        self.exact(declared, "ai.ask", Some(model))?;
        let mut models = std::mem::replace(
            &mut self.models,
            Models {
                client: None,
                tokens_left: 0,
            },
        );
        let deadline = self.deadline;
        let answer = self.record("ai.ask", model, || models.ask(model, prompt, deadline));
        self.models = models;
        answer
    }

    pub fn call_tool(
        &mut self,
        declared: &Capabilities,
        target: &str,
        input: &serde_json::Value,
    ) -> Outcome<serde_json::Value> {
        let wanted = Capability::new("tools.call", Some(target)).ok();
        self.permit(declared, "tools.call", target, |held| {
            wanted.as_ref().is_some_and(|wanted| held.covers(wanted))
        })?;
        let mut tools = std::mem::take(&mut self.tools);
        let deadline = self.deadline;
        let answer = self.record("tools.call", target, || tools.call(target, input, deadline));
        self.tools = tools;
        answer
    }

    pub fn load_progress(
        &mut self,
        declared: &Capabilities,
        key: &str,
    ) -> Result<Option<serde_json::Value>, Refusal> {
        self.exact(declared, "progress.keep", None)?;
        Ok(self
            .progress
            .as_ref()
            .and_then(|progress| progress.load(key)))
    }

    pub fn store_progress(
        &mut self,
        declared: &Capabilities,
        key: &str,
        value: serde_json::Value,
    ) -> Outcome<()> {
        self.exact(declared, "progress.keep", None)?;
        let mut progress = self.progress.take();
        let saved = self.record("progress.keep", key, || match &mut progress {
            Some(progress) => progress.store(key, value),
            None => Err("this run has nowhere to save progress; add --save FILE".to_owned()),
        });
        self.progress = progress;
        saved
    }

    pub fn keeps_progress(&self) -> bool {
        self.progress.is_some()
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
        self.record("clock.now", "", || {
            Ok(SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|elapsed| elapsed.as_secs() as i64)
                .unwrap_or_default())
        })
        .map(Result::unwrap_or_default)
    }

    pub fn random(&mut self, declared: &Capabilities, low: i64, high: i64) -> Outcome<i64> {
        self.exact(declared, "random.int", None)?;
        if low > high {
            return Ok(Err(format!("{low} is greater than {high}")));
        }
        self.record("random.int", "", || {
            let mut bytes = [0u8; 16];
            File::open("/dev/urandom")
                .and_then(|mut file| file.read_exact(&mut bytes))
                .map_err(|error| error.to_string())?;
            let width = (i128::from(high) - i128::from(low) + 1) as u128;
            let offset = (u128::from_le_bytes(bytes) % width) as i128;
            Ok((i128::from(low) + offset) as i64)
        })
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
        self.write(
            &json!({ "event": "intent", "call": call, "action": action, "target": target }),
        )?;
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

pub fn web_action(method: &str) -> Option<&'static str> {
    match method {
        "GET" => Some("http.get"),
        "POST" | "PUT" | "PATCH" | "DELETE" => Some("http.post"),
        _ => None,
    }
}

fn only_success(response: ResponseValue) -> Result<String, String> {
    if (200..300).contains(&response.status) {
        Ok(response.body)
    } else {
        Err(format!("status {}", response.status))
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
