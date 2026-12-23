use crate::error::{Error, Result};
use crate::git::{MAIN, Repo};
use crate::review::{self, blockers};
use crate::runner::Run;
use crate::sandbox::Sandbox;
use crate::store::{Limits, Store, Task};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const MAX_UPLOAD: usize = 200 * 1024 * 1024;

pub struct App {
    pub store: Store,
    pub data: PathBuf,
    pub port: u16,
    pub review_limit: usize,
    pub limits: Limits,
    pub agent_sandbox: Option<Sandbox>,
    pub reviews: tokio::sync::Mutex<()>,
    runs: Mutex<HashMap<i64, Run>>,
}

pub type Shared = Arc<App>;

impl App {
    pub fn new(
        store: Store,
        data: PathBuf,
        port: u16,
        review_limit: usize,
        limits: Limits,
        agent_sandbox: Option<Sandbox>,
    ) -> Self {
        Self {
            store,
            data,
            port,
            review_limit,
            limits,
            agent_sandbox,
            reviews: tokio::sync::Mutex::new(()),
            runs: Mutex::default(),
        }
    }

    pub fn runs(&self) -> MutexGuard<'_, HashMap<i64, Run>> {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn limits(&self, task: &Task) -> Limits {
        Limits {
            minutes: task.max_minutes.unwrap_or(self.limits.minutes),
            cost: task.max_cost.unwrap_or(self.limits.cost),
        }
    }

    pub fn repo(&self, name: &str) -> Result<Repo> {
        if self.store.repos()?.iter().any(|known| known == name) {
            Ok(Repo {
                path: self.data.join("repos").join(format!("{name}.git")),
            })
        } else {
            Err(Error::missing(format!(
                "there is no repository called `{name}`"
            )))
        }
    }
}

pub fn sync_later(app: &Shared, repo: &str) {
    let app = Arc::clone(app);
    let repo = repo.to_owned();
    tokio::spawn(async move {
        if let Err(error) = sync(&app, &repo).await {
            eprintln!("could not update the changes in {repo}: {}", error.message);
        }
    });
}

pub async fn sync(app: &Shared, name: &str) -> Result<()> {
    let _guard = app.reviews.lock().await;
    refresh(app, name).await
}

async fn refresh(app: &Shared, name: &str) -> Result<()> {
    let repo = app.repo(name)?;
    let branches = repo.branches()?;
    let known: Vec<_> = app
        .store
        .changes()?
        .into_iter()
        .filter(|change| change.repo == name)
        .collect();
    for change in &known {
        if !branches.iter().any(|(branch, _)| *branch == change.branch) {
            app.store.drop_change(name, &change.branch)?;
        }
    }
    let Some((_, main)) = branches.iter().find(|(branch, _)| branch == "main") else {
        return Ok(());
    };
    for (branch, head) in branches.iter().filter(|(branch, _)| branch != "main") {
        let previous = known.iter().find(|change| change.branch == *branch);
        let current = previous
            .is_some_and(|change| change.report.main == *main && change.report.head == *head);
        if current || repo.contains(head, main)? {
            continue;
        }
        if let Err(error) = examine_branch(app, &repo, name, branch, main, head).await {
            eprintln!("could not examine {name}/{branch}: {}", error.message);
        }
    }
    Ok(())
}

async fn examine_branch(
    app: &Shared,
    repo: &Repo,
    name: &str,
    branch: &str,
    main: &str,
    head: &str,
) -> Result<()> {
    let (mut report, merge) = {
        let (repo, main, head) = (repo.clone(), main.to_owned(), head.to_owned());
        tokio::task::spawn_blocking(move || review::examine(&repo, &main, &head))
            .await
            .map_err(Error::internal)??
    };
    report.tests = review::run_tests(repo, &merge.tree, &report).await?;
    app.store.save_change(name, branch, &report)
}

pub async fn approve(app: &Shared, id: i64, fingerprint: &str, person: &str) -> Result<()> {
    let _guard = app.reviews.lock().await;
    let change = app.store.change(id)?;
    if change.status != "open" {
        return Err(Error::conflict("this change is no longer open"));
    }
    if change.report.fingerprint != fingerprint {
        return Err(Error::conflict(
            "this change was updated after you opened it; review it again",
        ));
    }
    app.store.approve(id, fingerprint, person)
}

pub async fn merge(app: &Shared, id: i64, head: &str, person: &str) -> Result<()> {
    let _guard = app.reviews.lock().await;
    let name = app.store.change(id)?.repo;
    refresh(app, &name).await?;
    let change = app.store.change(id)?;
    if change.status != "open" {
        return Err(Error::conflict("this change is no longer open"));
    }
    if change.head != head {
        return Err(Error::conflict(
            "this change was updated after you opened it; review it again",
        ));
    }
    let problems = blockers(&change);
    if !problems.is_empty() {
        return Err(Error::conflict(format!(
            "cannot merge: {}",
            problems.join("; ")
        )));
    }
    let repo = app.repo(&name)?;
    let main = repo
        .branches()?
        .into_iter()
        .find_map(|(branch, id)| (MAIN.ends_with(&format!("/{branch}"))).then_some(id))
        .ok_or_else(|| Error::conflict("this repository has no main branch"))?;
    if main != change.report.main {
        return Err(Error::conflict("main moved while merging; try again"));
    }
    let merge = repo.merge_tree(&main, head)?;
    repo.commit_merge(
        &merge,
        &main,
        head,
        person,
        &format!("Merge {}", change.branch),
    )?;
    app.store.finish_change(id, "merged", person)?;
    refresh(app, &name).await
}
