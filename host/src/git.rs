use crate::error::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
pub const MAIN: &str = "refs/heads/main";

const HOOK: &str = r#"#!/bin/sh
if [ -z "$SEQUIN_PREFIX" ]; then
    echo "pushes must go through Sequin Host" >&2
    exit 1
fi
while read -r old new ref; do
    case "$ref" in
        "$SEQUIN_PREFIX") ;;
        "${SEQUIN_PREFIX%/}"/*) ;;
        *) echo "you may only push to $SEQUIN_PREFIX" >&2; exit 1 ;;
    esac
    if [ "$ref" = "refs/heads/main" ]; then
        case "$old" in
            *[!0]*) echo "main only changes by merging a reviewed change" >&2; exit 1 ;;
        esac
    fi
done
"#;

#[derive(Clone)]
pub struct Repo {
    pub path: PathBuf,
}

pub struct Merge {
    pub tree: String,
    pub conflicts: Vec<String>,
}

pub fn write_hooks(folder: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(folder)?;
    let hook = folder.join("pre-receive");
    std::fs::write(&hook, HOOK)?;
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

pub fn quiet(command: &mut Command) -> &mut Command {
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim_end().to_owned()
}

fn paths(bytes: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Repo {
    pub fn create(path: PathBuf) -> Result<Self> {
        let output = quiet(
            Command::new("git")
                .args(["init", "--quiet", "--bare", "--initial-branch=main"])
                .arg(&path),
        )
        .output()?;
        if output.status.success() {
            Ok(Self { path })
        } else {
            Err(Error::internal(text(&output.stderr)))
        }
    }

    fn output(&self, arguments: &[&str]) -> Result<Output> {
        Ok(quiet(
            Command::new("git")
                .arg("--git-dir")
                .arg(&self.path)
                .args(arguments),
        )
        .output()?)
    }

    fn run(&self, arguments: &[&str]) -> Result<Vec<u8>> {
        let output = self.output(arguments)?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(Error::internal(text(&output.stderr)))
        }
    }

    pub fn branches(&self) -> Result<Vec<(String, String)>> {
        let listing = self.run(&[
            "for-each-ref",
            "--format=%(objectname) %(refname:strip=2)",
            "refs/heads",
        ])?;
        Ok(text(&listing)
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(id, name)| (name.to_owned(), id.to_owned()))
            .collect())
    }

    pub fn contains(&self, ancestor: &str, commit: &str) -> Result<bool> {
        Ok(self
            .output(&["merge-base", "--is-ancestor", ancestor, commit])?
            .status
            .success())
    }

    pub fn merge_tree(&self, main: &str, head: &str) -> Result<Merge> {
        let output = self.output(&[
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            "-z",
            main,
            head,
        ])?;
        let mut parts = paths(&output.stdout).into_iter();
        match (output.status.code(), parts.next()) {
            (Some(0), Some(tree)) => Ok(Merge {
                tree,
                conflicts: Vec::new(),
            }),
            (Some(1), Some(tree)) => Ok(Merge {
                tree,
                conflicts: parts.collect(),
            }),
            _ => Err(Error::internal(format!(
                "git could not merge: {}",
                text(&output.stderr)
            ))),
        }
    }

    pub fn changed_files(&self, old: &str, new: &str) -> Result<Vec<String>> {
        Ok(paths(&self.run(&[
            "diff",
            "--name-only",
            "--no-renames",
            "--no-ext-diff",
            "-z",
            old,
            new,
        ])?))
    }

    pub fn importers(&self, tree: &str) -> Result<Vec<String>> {
        let output = self.output(&["grep", "-lzF", "-e", "import", tree, "--", "*.sqn"])?;
        match output.status.code() {
            Some(0 | 1) => Ok(paths(&output.stdout)
                .into_iter()
                .filter_map(|line| Some(line.split_once(':')?.1.to_owned()))
                .collect()),
            _ => Err(Error::internal(text(&output.stderr))),
        }
    }

    pub fn patch(&self, old: &str, new: &str) -> Result<String> {
        const LIMIT: usize = 400_000;
        let mut patch = self.run(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            old,
            new,
        ])?;
        let cut = patch.len() > LIMIT;
        patch.truncate(LIMIT);
        let mut patch = String::from_utf8_lossy(&patch).into_owned();
        if cut {
            patch.push_str(
                "\n[the rest of this diff is too long to show; clone the branch to read it]\n",
            );
        }
        Ok(patch)
    }

    pub fn file(&self, tree: &str, path: &str) -> Result<Option<String>> {
        let output = self.output(&["cat-file", "blob", &format!("{tree}:{path}")])?;
        Ok(output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned()))
    }

    pub fn commit_merge(
        &self,
        merge: &Merge,
        main: &str,
        head: &str,
        person: &str,
        message: &str,
    ) -> Result<String> {
        let email = format!("{person}@sequin.local");
        let output = quiet(Command::new("git").arg("--git-dir").arg(&self.path).args([
            "commit-tree",
            &merge.tree,
            "-p",
            main,
            "-p",
            head,
            "-m",
            message,
        ]))
        .env("GIT_AUTHOR_NAME", person)
        .env("GIT_AUTHOR_EMAIL", &email)
        .env("GIT_COMMITTER_NAME", person)
        .env("GIT_COMMITTER_EMAIL", &email)
        .output()?;
        if !output.status.success() {
            return Err(Error::internal(text(&output.stderr)));
        }
        let commit = text(&output.stdout);
        self.run(&["update-ref", MAIN, &commit, main])
            .map_err(|_| Error::conflict("main moved while merging; try again"))?;
        Ok(commit)
    }
}
