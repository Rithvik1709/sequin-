use crate::error::{Error, Result};
use crate::git::{EMPTY_TREE, Merge, Repo};
use crate::sandbox;
use crate::store::{Change, digest};
use sequin_lang::diff::{self, FileDiff};
use sequin_lang::project::{dependents, remember};
use sequin_lang::with_large_stack;
use serde::{Deserialize, Serialize};
use std::path::{Component, Path};
use std::process::Stdio;
use std::time::Duration;

const TEST_TIME: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TestState {
    #[default]
    None,
    Passed,
    Failed,
    NotRun,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tests {
    pub state: TestState,
    pub passed: usize,
    pub failures: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Report {
    pub main: String,
    pub head: String,
    pub fingerprint: String,
    pub changed: Vec<String>,
    pub conflicts: Vec<String>,
    pub files: Vec<FileDiff>,
    pub not_checked: Vec<String>,
    pub tests: Tests,
}

impl Report {
    pub fn gains(&self) -> bool {
        self.files.iter().any(|file| !file.gained.is_empty())
    }
}

pub fn blockers(change: &Change) -> Vec<String> {
    let report = &change.report;
    let mut blockers = Vec::new();
    if !report.conflicts.is_empty() {
        blockers.push(format!(
            "conflicts with main in {}",
            report.conflicts.join(", ")
        ));
    }
    for file in report.files.iter().filter(|file| !file.problems.is_empty()) {
        blockers.push(format!("{} has errors", file.path));
    }
    match report.tests.state {
        TestState::Failed => blockers.push("tests fail".to_owned()),
        TestState::NotRun => blockers.push("tests could not be run".to_owned()),
        TestState::None | TestState::Passed => {}
    }
    if needs_approval(change) {
        blockers.push("new permissions need approval".to_owned());
    }
    blockers
}

pub fn needs_approval(change: &Change) -> bool {
    change.report.gains() && change.approved.as_deref() != Some(change.report.fingerprint.as_str())
}

pub fn examine(repo: &Repo, main: &str, head: &str) -> Result<(Report, Merge)> {
    let merge = repo.merge_tree(main, head)?;
    let changed = repo.changed_files(main, &merge.tree)?;
    let mut report = Report {
        main: main.to_owned(),
        head: head.to_owned(),
        conflicts: merge.conflicts.clone(),
        changed,
        ..Report::default()
    };
    let (mut programs, others): (Vec<_>, Vec<_>) = report
        .changed
        .iter()
        .cloned()
        .partition(|path| path.ends_with(".sqn"));
    report.not_checked = others;
    let importers = repo.importers(&merge.tree)?;
    let at = |tree: &str| {
        let tree = tree.to_owned();
        remember(move |path: &str| repo.file(&tree, path).map_err(|error| error.message))
    };
    let (mut before, mut after) = (at(main), at(&merge.tree));
    report.files = with_large_stack(move || {
        programs.extend(dependents(&programs, &importers, &mut after));
        programs
            .iter()
            .map(|path| diff::compare(path, &mut before, &mut after))
            .filter(|diff| !diff.is_empty())
            .collect()
    });
    let gained: Vec<_> = report
        .files
        .iter()
        .map(|file| (&file.path, &file.gained))
        .collect();
    report.fingerprint = digest(&format!("{head}\n{}", serde_json::to_string(&gained)?));
    Ok((report, merge))
}

pub async fn run_tests(repo: &Repo, tree: &str, report: &Report) -> Result<Tests> {
    let skipped = |reason: &str| Tests {
        state: TestState::NotRun,
        failures: vec![reason.to_owned()],
        ..Tests::default()
    };
    if !report.conflicts.is_empty() || report.files.iter().any(|file| !file.problems.is_empty()) {
        return Ok(skipped("fix the conflicts and errors first"));
    }
    let programs: Vec<_> = repo
        .changed_files(EMPTY_TREE, tree)?
        .into_iter()
        .filter(|path| path.ends_with(".sqn"))
        .collect();
    if programs.is_empty() {
        return Ok(Tests::default());
    }
    let Some(sandbox) = sandbox::find() else {
        return Ok(skipped(
            "this computer has no supported sandbox, so pushed code was not run",
        ));
    };
    let Some(program) = sandbox::sequin_program() else {
        return Ok(skipped(
            "the `sequin` program was not found next to the host; build the whole workspace",
        ));
    };
    let folder = std::env::temp_dir().canonicalize()?.join(format!(
        "sequin-tests-{}-{}",
        std::process::id(),
        &digest(tree)[..16]
    ));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir(&folder)?;
    let outcome = async {
        for path in &programs {
            let relative = Path::new(path);
            if !relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
            {
                return Err(Error::invalid(format!("`{path}` is not a safe file name")));
            }
            let target = folder.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(target, repo.file(tree, path)?.unwrap_or_default())?;
        }
        let mut command = sandbox.for_tests(&program, &folder);
        command
            .args(["test", "--json", "--"])
            .args(programs.iter().map(|path| format!("./{path}")))
            .stdin(Stdio::null())
            .kill_on_drop(true);
        Ok(tokio::time::timeout(TEST_TIME, command.output()).await)
    }
    .await;
    std::fs::remove_dir_all(&folder)?;
    let output = match outcome? {
        Ok(output) => output?,
        Err(_) => {
            return Ok(Tests {
                state: TestState::Failed,
                failures: vec!["the tests took longer than 90 seconds".to_owned()],
                ..Tests::default()
            });
        }
    };
    let Ok(results) = serde_json::from_slice::<Vec<FileResult>>(&output.stdout) else {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Ok(skipped(&format!(
            "the test run did not finish: {}",
            detail.trim()
        )));
    };
    Ok(summarise(results))
}

#[derive(Deserialize)]
struct FileResult {
    file: String,
    problems: Vec<serde_json::Value>,
    tests: Vec<TestResult>,
}

#[derive(Deserialize)]
struct TestResult {
    name: String,
    passed: bool,
    problem: Option<String>,
}

fn summarise(results: Vec<FileResult>) -> Tests {
    let mut tests = Tests::default();
    for result in results {
        let file = result.file.trim_start_matches("./");
        if !result.problems.is_empty() {
            tests.failures.push(format!("{file} has errors"));
        }
        for test in result.tests {
            if test.passed {
                tests.passed += 1;
            } else {
                let problem = test.problem.unwrap_or_default();
                tests
                    .failures
                    .push(format!("{file}: {}: {problem}", test.name));
            }
        }
    }
    tests.state = match (tests.passed, tests.failures.is_empty()) {
        (_, false) => TestState::Failed,
        (0, true) => TestState::None,
        _ => TestState::Passed,
    };
    tests
}
