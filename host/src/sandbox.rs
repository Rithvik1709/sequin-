use std::ffi::OsString;
use std::path::{Path, PathBuf};
use tokio::process::Command;

pub enum Sandbox {
    Seatbelt,
    Bubblewrap,
}

pub fn find() -> Option<Sandbox> {
    if cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").exists() {
        Some(Sandbox::Seatbelt)
    } else if cfg!(target_os = "linux") && Path::new("/usr/bin/bwrap").exists() {
        Some(Sandbox::Bubblewrap)
    } else {
        None
    }
}

fn literal(path: &Path) -> String {
    let text = path.to_string_lossy();
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Sandbox {
    pub fn for_tests(&self, program: &Path, folder: &Path) -> Command {
        let mut command = match self {
            Self::Seatbelt => {
                let profile = format!(
                    "(version 1)(deny default)(import \"system.sb\")(deny network*)\
                     (allow process-exec (literal {program}))\
                     (allow file-read* (literal {program}) (subpath {folder}))\
                     (allow file-read-metadata)",
                    program = literal(program),
                    folder = literal(folder),
                );
                let mut command = Command::new("/usr/bin/sandbox-exec");
                command.arg("-p").arg(profile);
                command
            }
            Self::Bubblewrap => {
                let mut command = Command::new("/usr/bin/bwrap");
                command.args(["--unshare-all", "--die-with-parent", "--new-session"]);
                for system in ["/usr", "/lib", "/lib64"] {
                    command.args(["--ro-bind-try", system, system]);
                }
                command
                    .args(["--proc", "/proc", "--dev", "/dev"])
                    .arg("--ro-bind")
                    .args([program, program])
                    .arg("--ro-bind")
                    .args([folder, folder]);
                command
            }
        };
        command.arg(program).current_dir(folder).env_clear();
        command
    }

    pub fn for_agent(&self, private: &Path, folder: &Path) -> Command {
        match self {
            Self::Seatbelt => {
                let profile = format!(
                    "(version 1)(allow default)\
                     (deny file-read-data file-write* (subpath {private}))\
                     (allow file-read-data (literal {private}) (literal {parent}))\
                     (allow file-read-data file-write* (subpath {folder}))",
                    private = literal(private),
                    parent = literal(folder.parent().unwrap_or(folder)),
                    folder = literal(folder),
                );
                let mut command = Command::new("/usr/bin/sandbox-exec");
                command.arg("-p").arg(profile);
                command
            }
            Self::Bubblewrap => {
                let mut command = Command::new("/usr/bin/bwrap");
                command
                    .args(["--die-with-parent", "--dev-bind", "/", "/", "--tmpfs"])
                    .arg(private)
                    .arg("--bind")
                    .args([folder, folder]);
                command
            }
        }
    }
}

pub fn agent_command(
    sandbox: Option<&Sandbox>,
    private: &Path,
    folder: &Path,
    program: &[String],
) -> Command {
    let mut words = program.iter().map(OsString::from);
    let mut command = match sandbox {
        Some(sandbox) => sandbox.for_agent(private, folder),
        None => Command::new(words.next().unwrap_or_default()),
    };
    command.args(words).current_dir(folder);
    if let Some(path) = path_with_sequin() {
        command.env("PATH", path);
    }
    command
}

fn path_with_sequin() -> Option<OsString> {
    let tools = sequin_program()?.parent()?.to_owned();
    let current = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::env::split_paths(&current).chain([tools])).ok()
}

pub fn sequin_program() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?.canonicalize().ok()?;
    here.ancestors()
        .skip(1)
        .take(2)
        .map(|folder| folder.join("sequin"))
        .find(|path| path.is_file())
}
