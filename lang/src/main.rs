#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use sequin_lang::capability::{Capabilities, Capability};
use sequin_lang::diagnostic::Diagnostic;
use sequin_lang::diff::{FileDiff, compare, declared};
use sequin_lang::gateway::Gateway;
use sequin_lang::helpers::{Progress, Tools};
use sequin_lang::interpreter::{Budget, Fault, FaultKind, Interpreter};
use sequin_lang::project::{Project, dependents, remember, tidy};
use sequin_lang::{analyse_file, format, parser, server, with_large_stack};
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "sequin", version, about = "Run and review Sequin programs")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Find mistakes without running anything")]
    Check {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Rewrite files in the standard layout")]
    Fmt {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, help = "Report files that need changes without writing them")]
        check: bool,
    },
    #[command(about = "Run a program with only the permissions you allow")]
    Run {
        file: PathBuf,
        #[arg(long, value_name = "PERMISSION", value_parser = Capability::parse)]
        allow: Vec<Capability>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Append every outside call to this file"
        )]
        log: Option<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Where the program keeps what it remembers between runs"
        )]
        save: Option<PathBuf>,
        #[arg(
            long,
            value_name = "FILE",
            help = "Tool servers the program may use, as an `mcpServers` JSON file"
        )]
        tools: Option<PathBuf>,
        #[arg(
            long,
            default_value_t = 100_000,
            help = "Most AI tokens this run may use, in and out"
        )]
        ai_tokens: u64,
        #[arg(long, default_value_t = Budget::default().steps)]
        max_steps: u64,
        #[arg(long, default_value_t = Budget::default().time.as_secs())]
        max_seconds: u64,
        #[arg(last = true)]
        arguments: Vec<String>,
    },
    #[command(about = "Run the tests in a file, without any permissions")]
    Test {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    #[command(about = "List what each function may do")]
    Permissions {
        file: PathBuf,
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Help a code editor: errors, autocomplete, hover and formatting")]
    Lsp,
    #[command(about = "Show what a change can newly do, for example main..feature")]
    Diff {
        range: String,
        #[arg(long)]
        json: bool,
        #[arg(long, help = "Exit with an error if any permission is gained")]
        deny_new: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match with_large_stack(move || dispatch(cli.command)) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

fn dispatch(command: Command) -> Result<u8, String> {
    match command {
        Command::Check { files, json } => check(&files, json),
        Command::Fmt { files, check } => reformat(&files, check),
        Command::Run {
            file,
            allow,
            log,
            save,
            tools,
            ai_tokens,
            max_steps,
            max_seconds,
            arguments,
        } => {
            let budget = Budget {
                steps: max_steps,
                time: Duration::from_secs(max_seconds),
            };
            let log = log
                .map(|path| {
                    OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))
                })
                .transpose()?;
            let mut gateway = Gateway::new(allow.into_iter().collect(), log);
            gateway.models.tokens_left = ai_tokens;
            gateway.progress = save.map(Progress::open).transpose()?;
            if let Some(tools) = tools {
                gateway.tools = Tools::from_file(&tools)?;
            }
            run(&file, gateway, budget, arguments)
        }
        Command::Test { files, json } => test(&files, json),
        Command::Permissions { file, json } => permissions(&file, json),
        Command::Lsp => {
            let input = std::io::BufReader::new(std::io::stdin());
            server::serve(input, &mut std::io::stdout()).map(|()| 0)
        }
        Command::Diff {
            range,
            json,
            deny_new,
        } => diff(&range, json, deny_new),
    }
}

type Found = Result<Option<String>, String>;

fn read(file: &Path) -> Result<String, String> {
    fs::read_to_string(file).map_err(|error| format!("{}: {error}", file.display()))
}

fn from_disk(file: &Path) -> Result<(String, impl FnMut(&str) -> Found), String> {
    let source = read(file)?;
    let entry = tidy(&file.to_string_lossy());
    let own = entry.clone();
    Ok((entry, move |path: &str| {
        if path == own {
            return Ok(Some(source.clone()));
        }
        match fs::read_to_string(path) {
            Ok(source) => Ok(Some(source)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }))
}

fn load(file: &Path) -> Result<Result<Project, Vec<Diagnostic>>, String> {
    let (path, mut read) = from_disk(file)?;
    Ok(analyse_file(&path, &mut read))
}

fn show(file: &Path, problems: &[Diagnostic]) {
    for problem in problems {
        match problem.file {
            Some(_) => eprintln!("{problem}"),
            None => eprintln!("{}:{problem}", file.display()),
        }
    }
}

fn check(files: &[PathBuf], as_json: bool) -> Result<u8, String> {
    let mut failed = false;
    let mut report = Vec::new();
    for file in files {
        let problems = load(file)?.err().unwrap_or_default();
        failed |= !problems.is_empty();
        if as_json {
            report.push(json!({ "file": file, "problems": problems }));
        } else if problems.is_empty() {
            println!("{}: ok", file.display());
        } else {
            show(file, &problems);
        }
    }
    if as_json {
        println!("{}", json!(report));
    }
    Ok(u8::from(failed))
}

fn reformat(files: &[PathBuf], only_check: bool) -> Result<u8, String> {
    let mut failed = false;
    for file in files {
        let source = read(file)?;
        let program = match parser::parse(&source) {
            Ok(program) => program,
            Err(problem) => {
                show(file, &[problem]);
                failed = true;
                continue;
            }
        };
        let formatted = format::format(&program);
        if formatted == source {
            continue;
        }
        if only_check {
            println!("{}: needs formatting", file.display());
            failed = true;
        } else {
            fs::write(file, formatted).map_err(|error| format!("{}: {error}", file.display()))?;
            println!("{}: formatted", file.display());
        }
    }
    Ok(u8::from(failed))
}

fn run(
    file: &Path,
    gateway: Gateway,
    budget: Budget,
    arguments: Vec<String>,
) -> Result<u8, String> {
    let program = match load(file)? {
        Ok(program) => program,
        Err(problems) => {
            show(file, &problems);
            return Ok(1);
        }
    };
    let mut output = std::io::stdout().lock();
    let outcome = Interpreter::new(&program, gateway, budget, &mut output).run_main(arguments);
    match outcome {
        Ok(Ok(())) => Ok(0),
        Ok(Err(message)) => {
            eprintln!("{message}");
            Ok(1)
        }
        Err(fault) => {
            show(file, std::slice::from_ref(&fault.detail));
            Ok(exit_code(&fault))
        }
    }
}

fn exit_code(fault: &Fault) -> u8 {
    match fault.kind {
        FaultKind::Program => 1,
        FaultKind::Permission => 3,
        FaultKind::Budget => 4,
    }
}

fn test(files: &[PathBuf], as_json: bool) -> Result<u8, String> {
    let mut failed = false;
    let mut report = Vec::new();
    for file in files {
        let program = match load(file)? {
            Ok(program) => program,
            Err(problems) => {
                failed = true;
                if as_json {
                    report.push(json!({ "file": file, "problems": problems, "tests": [] }));
                } else {
                    show(file, &problems);
                }
                continue;
            }
        };
        let mut results = Vec::new();
        for test in program.tests() {
            let mut output = std::io::sink();
            let gateway = Gateway::new(Capabilities::new(), None);
            let outcome =
                Interpreter::new(&program, gateway, Budget::default(), &mut output).run_test(test);
            failed |= outcome.is_err();
            if !as_json {
                match &outcome {
                    Ok(()) => println!("{}: pass {}", file.display(), test.name),
                    Err(fault) => {
                        println!("{}: FAIL {}\n  {}", file.display(), test.name, fault.detail)
                    }
                }
            }
            results.push(json!({
                "name": test.name,
                "passed": outcome.is_ok(),
                "problem": outcome.err().map(|fault| fault.detail.to_string()),
            }));
        }
        report.push(json!({ "file": file, "problems": [], "tests": results }));
    }
    if as_json {
        println!("{}", json!(report));
    }
    Ok(u8::from(failed))
}

fn permissions(file: &Path, as_json: bool) -> Result<u8, String> {
    let (path, mut read) = from_disk(file)?;
    let functions = match declared(&path, &mut read) {
        Ok(functions) => functions,
        Err(problems) => {
            show(file, &problems);
            return Ok(1);
        }
    };
    if as_json {
        let report: serde_json::Map<_, _> = functions
            .into_iter()
            .map(|(name, uses)| {
                let uses: Vec<_> = uses.iter().map(ToString::to_string).collect();
                (name, json!(uses))
            })
            .collect();
        println!("{}", json!(report));
        return Ok(0);
    }
    for (name, uses) in functions {
        if uses.is_empty() {
            println!("{name}: nothing outside the program");
            continue;
        }
        println!("{name}:");
        for used in uses {
            println!("  {used}  can {}", used.describe());
        }
    }
    Ok(0)
}

fn git(arguments: &[&str]) -> Result<Vec<u8>, String> {
    let output = Process::new("git")
        .args(arguments)
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn importers(commit: &str) -> Result<Vec<String>, String> {
    let output = Process::new("git")
        .args(["grep", "--full-name", "-lzF", "-e", "import", commit])
        .args(["--", ":(top)*.sqn"])
        .output()
        .map_err(|error| format!("git: {error}"))?;
    match output.status.code() {
        Some(0 | 1) => Ok(String::from_utf8_lossy(&output.stdout)
            .split('\0')
            .filter_map(|line| Some(line.split_once(':')?.1.to_owned()))
            .collect()),
        _ => Err(String::from_utf8_lossy(&output.stderr).trim().to_owned()),
    }
}

fn commit(name: &str) -> Result<String, String> {
    let spec = format!("{name}^{{commit}}");
    let id = git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &spec,
    ])
    .map_err(|_| format!("`{name}` is not a branch or commit here"))?;
    Ok(String::from_utf8_lossy(&id).trim().to_owned())
}

fn diff(range: &str, as_json: bool, deny_new: bool) -> Result<u8, String> {
    let (old, new) = range
        .split_once("..")
        .ok_or("write the range as old..new, for example main..feature")?;
    let new = commit(if new.is_empty() { "HEAD" } else { new })?;
    let old = commit(old)?;
    let base = String::from_utf8_lossy(&git(&["merge-base", &old, &new])?)
        .trim()
        .to_owned();
    let listing = git(&["diff", "--name-only", "--no-renames", "-z", &base, &new])?;
    let listing = String::from_utf8_lossy(&listing).into_owned();
    let paths: Vec<_> = listing
        .split('\0')
        .filter(|path| !path.is_empty())
        .collect();
    let at = |commit: &str| {
        let commit = commit.to_owned();
        remember(move |path: &str| {
            Ok(git(&["show", &format!("{commit}:{path}")])
                .ok()
                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
        })
    };
    let (mut before, mut after) = (at(&base), at(&new));
    let (mut programs, others): (Vec<String>, Vec<String>) = paths
        .into_iter()
        .map(str::to_owned)
        .partition(|path| path.ends_with(".sqn"));
    programs.extend(dependents(&programs, &importers(&new)?, &mut after));
    let diffs: Vec<FileDiff> = programs
        .iter()
        .map(|path| compare(path, &mut before, &mut after))
        .collect();
    let gained = diffs.iter().any(|diff| !diff.gained.is_empty());
    let broken = diffs.iter().any(|diff| !diff.problems.is_empty());
    if as_json {
        println!("{}", json!({ "files": diffs, "not_checked": others }));
    } else {
        let changed: Vec<_> = diffs.iter().filter(|diff| !diff.is_empty()).collect();
        for diff in &changed {
            println!("{}", diff.render());
        }
        if changed.is_empty() {
            println!("no permission changes in Sequin files");
        }
        if !others.is_empty() {
            println!("not checked (not Sequin): {}", others.join(", "));
        }
    }
    Ok(u8::from(broken || (deny_new && gained)))
}
