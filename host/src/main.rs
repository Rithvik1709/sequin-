#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use sequin_host::app::{App, sync_later};
use sequin_host::error::{Error, Result};
use sequin_host::store::{DAY, Owner, Store, valid_name};
use sequin_host::{git, sandbox, web};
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
        global = true,
        help = "Where everything is stored"
    )]
    data: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(about = "Create a person, or replace their access token")]
    Person { name: String },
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

async fn run(cli: Cli) -> Result<()> {
    let (data, store) = prepare(&cli.data)?;
    match cli.command {
        Command::Person { name } => {
            let id = store.person(valid_name(&name)?)?;
            let token = store.issue_token(Owner::Access(id), 365 * DAY)?;
            println!("Access token for {name} (shown once, valid for a year):\n{token}");
            Ok(())
        }
        Command::Serve {
            port,
            review_limit,
            unsandboxed_agents,
        } => {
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
            let app = Arc::new(App::new(store, data, port, review_limit, agent_sandbox));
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
