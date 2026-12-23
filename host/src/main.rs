#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use sequin_host::app::{App, sync_later};
use sequin_host::error::{Error, Result};
use sequin_host::store::{DAY, Limits, Owner, Store, valid_name};
use sequin_host::{git, sandbox, team, tools, web};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser)]
#[command(
    name = "sequin-host",
    version,
    about = "A git host and board for coding agents"
)]
struct Cli {
    #[arg(
        long,
        default_value = "data",
        env = "SEQUIN_DATA",
        global = true,
        help = "Where everything is stored"
    )]
    data: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(hide = true, about = "Tools the host gives to its agents")]
    Tools,
    #[command(about = "Create a person, or replace their access token")]
    Person { name: String },
    #[command(about = "Post a message for any agent, or list the messages that are waiting")]
    Board {
        #[arg(help = "The message; leave it out to list what is waiting")]
        message: Vec<String>,
        #[arg(long, help = "Which repository; not needed when there is only one")]
        repo: Option<String>,
        #[arg(
            long = "as",
            default_value = "you",
            help = "The name to show as the sender"
        )]
        sender: String,
    },
    #[command(about = "Start the host on this computer")]
    Serve {
        #[arg(long, default_value_t = 7070)]
        port: u16,
        #[arg(
            long,
            default_value_t = 5,
            help = "Pause new work when this many changes are open"
        )]
        review_limit: usize,
        #[arg(
            long,
            default_value_t = 30.0,
            help = "Stop an agent after this many minutes of work, unless its task says otherwise"
        )]
        task_minutes: f64,
        #[arg(
            long,
            default_value_t = 5.0,
            help = "Stop an agent at this cost in dollars, unless its task says otherwise"
        )]
        task_cost: f64,
        #[arg(long, help = "Run agents without the file sandbox")]
        unsandboxed_agents: bool,
    },
}

fn prepare(data: &Path) -> Result<(PathBuf, Store)> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(data)?;
    let data = data.canonicalize()?;
    std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o700))?;
    for folder in ["repos", "work"] {
        std::fs::create_dir_all(data.join(folder))?;
    }
    git::write_hooks(&data.join("hooks"))?;
    let store = Store::open(&data.join("sequin.db"))?;
    Ok((data, store))
}

fn board(data: &Path, message: &str, repo: Option<&str>, sender: &str) -> Result<()> {
    let database = data.join("sequin.db");
    if !database.is_file() {
        return Err(Error::missing(format!(
            "there is no Sequin Host data in {}; use --data or SEQUIN_DATA to say where it is",
            data.display()
        )));
    }
    let store = Store::open(&database)?;
    if message.trim().is_empty() {
        let mut waiting: Vec<_> = store
            .posts()?
            .into_iter()
            .filter(|post| post.task.is_none() && repo.is_none_or(|repo| repo == post.repo))
            .collect();
        waiting.reverse();
        if waiting.is_empty() {
            println!("No messages are waiting.");
        }
        for post in waiting {
            println!("{} ({}): {}", post.author, post.repo, post.text);
        }
        return Ok(());
    }
    let repos = store.repos()?;
    let repo = match (repo, repos.as_slice()) {
        (Some(repo), _) => repo,
        (None, [only]) => only,
        (None, _) => {
            return Err(Error::invalid(format!(
                "choose a repository with --repo: {}",
                repos.join(", ")
            )));
        }
    };
    store.add_post(repo, valid_name(sender)?, team::text(message)?)?;
    println!("Posted to {repo}. The next free agent there picks it up.");
    Ok(())
}

async fn run(cli: Cli) -> Result<()> {
    if matches!(cli.command, Command::Tools) {
        return tools::serve();
    }
    if let Command::Board {
        message,
        repo,
        sender,
    } = &cli.command
    {
        return board(&cli.data, &message.join(" "), repo.as_deref(), sender);
    }
    let (data, store) = prepare(&cli.data)?;
    match cli.command {
        Command::Tools | Command::Board { .. } => Ok(()),
        Command::Person { name } => {
            let id = store.person(valid_name(&name)?)?;
            let token = store.issue_token(Owner::Access(id), 365 * DAY)?;
            println!("Access token for {name} (shown once, valid for a year):\n{token}");
            Ok(())
        }
        Command::Serve {
            port,
            review_limit,
            task_minutes,
            task_cost,
            unsandboxed_agents,
        } => {
            Limits::check(Some(task_minutes), Some(task_cost))?;
            let limits = Limits {
                minutes: task_minutes,
                cost: task_cost,
            };
            let agent_sandbox = if unsandboxed_agents {
                None
            } else {
                Some(sandbox::find().ok_or_else(|| {
                    Error::internal("no supported sandbox was found; install bubblewrap, or accept the risk with --unsandboxed-agents")
                })?)
            };
            if store.agents()?.is_empty() {
                let command = ["npx", "-y", "@agentclientprotocol/claude-agent-acp@0.119.1"];
                store.add_agent("claude", &command.map(str::to_owned))?;
            }
            store.interrupt_all()?;
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
            let port = listener.local_addr()?.port();
            let app = Arc::new(App::new(
                store,
                data,
                port,
                review_limit,
                limits,
                agent_sandbox,
            ));
            for repo in app.store.repos()? {
                sync_later(&app, &repo);
            }
            println!("Sequin Host is running at http://127.0.0.1:{port}");
            axum::serve(listener, web::router(app))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
            Ok(())
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {}", error.message);
            ExitCode::FAILURE
        }
    }
}
