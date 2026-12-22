use crate::error::{Error, Result};
use crate::review::Report;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS people (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS agents (
    id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, command TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS repos (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS tasks (
    id INTEGER PRIMARY KEY,
    repo_id INTEGER NOT NULL REFERENCES repos(id),
    agent_id INTEGER NOT NULL REFERENCES agents(id),
    title TEXT NOT NULL,
    prompt TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'todo',
    step TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    cost REAL,
    currency TEXT,
    started_at INTEGER,
    finished_at INTEGER
);
CREATE TABLE IF NOT EXISTS events (
    id INTEGER PRIMARY KEY, task_id INTEGER NOT NULL REFERENCES tasks(id),
    at INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_by_task ON events(task_id, id);
CREATE TABLE IF NOT EXISTS tokens (
    hash TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    person_id INTEGER REFERENCES people(id),
    task_id INTEGER REFERENCES tasks(id),
    expires_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS changes (
    id INTEGER PRIMARY KEY,
    repo_id INTEGER NOT NULL REFERENCES repos(id),
    branch TEXT NOT NULL,
    head TEXT NOT NULL,
    status TEXT NOT NULL,
    report TEXT NOT NULL,
    approved TEXT,
    approved_by TEXT,
    merged_by TEXT,
    UNIQUE (repo_id, branch)
);
";

pub const DAY: i64 = 86_400;

pub struct Store {
    connection: Mutex<Connection>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Agent {
    pub id: i64,
    pub name: String,
    pub command: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Task {
    pub id: i64,
    pub repo: String,
    pub agent: String,
    pub title: String,
    pub prompt: String,
    pub status: String,
    pub step: String,
    pub note: String,
    pub cost: Option<f64>,
    pub currency: Option<String>,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

impl Task {
    pub fn branch(&self) -> String {
        format!("agents/{}/task-{}", self.agent, self.id)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Change {
    pub id: i64,
    pub repo: String,
    pub branch: String,
    pub head: String,
    pub status: String,
    pub report: Report,
    pub approved: Option<String>,
    pub approved_by: Option<String>,
    pub merged_by: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub at: i64,
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    Person(String),
    Task { id: i64 },
}

#[derive(Clone, Copy, Debug)]
pub enum Owner {
    Access(i64),
    Session(i64),
    Task(i64),
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or_default()
}

pub fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn valid_name(name: &str) -> Result<&str> {
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if (1..=60).contains(&name.len()) && name.chars().all(allowed) && !name.starts_with('-') {
        Ok(name)
    } else {
        Err(Error::invalid(
            "names use lowercase letters, digits and dashes, up to 60 characters",
        ))
    }
}

const TASK_COLUMNS: &str = "SELECT tasks.id, repos.name, agents.name, title, prompt, status, step, note, cost, currency, started_at, finished_at
    FROM tasks JOIN repos ON repos.id = repo_id JOIN agents ON agents.id = agent_id";

fn task(row: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        repo: row.get(1)?,
        agent: row.get(2)?,
        title: row.get(3)?,
        prompt: row.get(4)?,
        status: row.get(5)?,
        step: row.get(6)?,
        note: row.get(7)?,
        cost: row.get(8)?,
        currency: row.get(9)?,
        started_at: row.get(10)?,
        finished_at: row.get(11)?,
    })
}

const CHANGE_COLUMNS: &str =
    "SELECT changes.id, repos.name, branch, head, status, report, approved, approved_by, merged_by
    FROM changes JOIN repos ON repos.id = repo_id";

fn change(row: &Row) -> rusqlite::Result<Change> {
    let report: String = row.get(5)?;
    Ok(Change {
        id: row.get(0)?,
        repo: row.get(1)?,
        branch: row.get(2)?,
        head: row.get(3)?,
        status: row.get(4)?,
        report: serde_json::from_str(&report).map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(
                5,
                rusqlite::types::Type::Text,
                Box::new(error),
            )
        })?,
        approved: row.get(6)?,
        approved_by: row.get(7)?,
        merged_by: row.get(8)?,
    })
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        connection.execute_batch(SCHEMA)?;
        Ok(Self {
            connection: Mutex::new(connection),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn person(&self, name: &str) -> Result<i64> {
        let db = self.lock();
        db.execute("INSERT OR IGNORE INTO people (name) VALUES (?1)", [name])?;
        Ok(
            db.query_row("SELECT id FROM people WHERE name = ?1", [name], |row| {
                row.get(0)
            })?,
        )
    }

    pub fn issue_token(&self, owner: Owner, lifetime: i64) -> Result<String> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(Error::internal)?;
        let token: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let (kind, person, task) = match owner {
            Owner::Access(id) => ("access", Some(id), None),
            Owner::Session(id) => ("session", Some(id), None),
            Owner::Task(id) => ("task", None, Some(id)),
        };
        let db = self.lock();
        db.execute("DELETE FROM tokens WHERE expires_at < ?1", [now()])?;
        if kind == "access" {
            db.execute("DELETE FROM tokens WHERE person_id = ?1", [person])?;
        }
        db.execute(
            "INSERT INTO tokens (hash, kind, person_id, task_id, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![digest(&token), kind, person, task, now() + lifetime],
        )?;
        Ok(token)
    }

    pub fn revoke_task_tokens(&self, task: i64) -> Result<()> {
        self.lock()
            .execute("DELETE FROM tokens WHERE task_id = ?1", [task])?;
        Ok(())
    }

    pub fn revoke(&self, token: &str) -> Result<()> {
        self.lock()
            .execute("DELETE FROM tokens WHERE hash = ?1", [digest(token)])?;
        Ok(())
    }

    pub fn identify(&self, token: &str) -> Result<Option<Identity>> {
        Ok(self
            .lock()
            .query_row(
                "SELECT people.name, task_id FROM tokens LEFT JOIN people ON people.id = person_id
                 WHERE hash = ?1 AND expires_at >= ?2",
                params![digest(token), now()],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                    ))
                },
            )
            .optional()?
            .and_then(|(person, task)| match (person, task) {
                (Some(name), _) => Some(Identity::Person(name)),
                (None, Some(id)) => Some(Identity::Task { id }),
                _ => None,
            }))
    }

    pub fn add_repo(&self, name: &str) -> Result<()> {
        self.lock()
            .execute("INSERT INTO repos (name) VALUES (?1)", [name])
            .map_err(|_| Error::conflict(format!("a repository called `{name}` already exists")))?;
        Ok(())
    }

    pub fn repos(&self) -> Result<Vec<String>> {
        let db = self.lock();
        let mut query = db.prepare("SELECT name FROM repos ORDER BY name")?;
        let names = query
            .query_map([], |row| row.get(0))?
            .collect::<Rows<_>>()?;
        Ok(names)
    }

    pub fn add_agent(&self, name: &str, command: &[String]) -> Result<()> {
        self.lock()
            .execute(
                "INSERT INTO agents (name, command) VALUES (?1, ?2)",
                params![name, serde_json::to_string(command)?],
            )
            .map_err(|_| Error::conflict(format!("an agent called `{name}` already exists")))?;
        Ok(())
    }

    pub fn agents(&self) -> Result<Vec<Agent>> {
        let db = self.lock();
        let mut query = db.prepare("SELECT id, name, command FROM agents ORDER BY name")?;
        let agents = query
            .query_map([], |row| {
                Ok(Agent {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    command: serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or_default(),
                })
            })?
            .collect::<Rows<_>>()?;
        Ok(agents)
    }

    pub fn add_task(&self, repo: &str, agent: &str, title: &str, prompt: &str) -> Result<i64> {
        let db = self.lock();
        let added = db.execute(
            "INSERT INTO tasks (repo_id, agent_id, title, prompt)
             SELECT repos.id, agents.id, ?3, ?4 FROM repos, agents WHERE repos.name = ?1 AND agents.name = ?2",
            params![repo, agent, title, prompt],
        )?;
        if added == 0 {
            return Err(Error::missing("choose an existing repository and agent"));
        }
        Ok(db.last_insert_rowid())
    }

    pub fn task(&self, id: i64) -> Result<Task> {
        Ok(self
            .lock()
            .query_row(&format!("{TASK_COLUMNS} WHERE tasks.id = ?1"), [id], task)?)
    }

    pub fn tasks(&self) -> Result<Vec<Task>> {
        let db = self.lock();
        let mut query = db.prepare(&format!("{TASK_COLUMNS} ORDER BY tasks.id DESC LIMIT 300"))?;
        let tasks = query.query_map([], task)?.collect::<Rows<_>>()?;
        Ok(tasks)
    }

    pub fn begin_task(&self, id: i64) -> Result<bool> {
        let changed = self.lock().execute(
            "UPDATE tasks SET status = 'working', step = 'Starting', note = '', started_at = ?2, finished_at = NULL
             WHERE id = ?1 AND status != 'working'",
            params![id, now()],
        )?;
        Ok(changed == 1)
    }

    pub fn end_task(&self, id: i64, status: &str, note: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE tasks SET status = ?2, note = ?3, step = '', finished_at = ?4 WHERE id = ?1",
            params![id, status, note, now()],
        )?;
        Ok(())
    }

    pub fn interrupt_all(&self) -> Result<()> {
        let db = self.lock();
        db.execute(
            "UPDATE tasks SET status = 'failed', note = 'The host was restarted while this was running.', finished_at = ?1
             WHERE status = 'working'",
            [now()],
        )?;
        db.execute("DELETE FROM tokens WHERE kind = 'task'", [])?;
        Ok(())
    }

    pub fn set_step(&self, id: i64, step: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE tasks SET step = ?2 WHERE id = ?1",
            params![id, step],
        )?;
        Ok(())
    }

    pub fn set_cost(&self, id: i64, amount: f64, currency: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE tasks SET cost = ?2, currency = ?3 WHERE id = ?1",
            params![id, amount, currency],
        )?;
        Ok(())
    }

    pub fn add_event(&self, task: i64, kind: &str, text: &str) -> Result<()> {
        self.lock().execute(
            "INSERT INTO events (task_id, at, kind, text) VALUES (?1, ?2, ?3, ?4)",
            params![task, now(), kind, text],
        )?;
        Ok(())
    }

    pub fn events(&self, task: i64) -> Result<Vec<Event>> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT at, kind, text FROM (SELECT * FROM events WHERE task_id = ?1 ORDER BY id DESC LIMIT 500) ORDER BY id",
        )?;
        let events = query
            .query_map([task], |row| {
                Ok(Event {
                    at: row.get(0)?,
                    kind: row.get(1)?,
                    text: row.get(2)?,
                })
            })?
            .collect::<Rows<_>>()?;
        Ok(events)
    }

    pub fn changes(&self) -> Result<Vec<Change>> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "{CHANGE_COLUMNS} ORDER BY changes.id DESC LIMIT 300"
        ))?;
        let changes = query.query_map([], change)?.collect::<Rows<_>>()?;
        Ok(changes)
    }

    pub fn change(&self, id: i64) -> Result<Change> {
        Ok(self.lock().query_row(
            &format!("{CHANGE_COLUMNS} WHERE changes.id = ?1"),
            [id],
            change,
        )?)
    }

    pub fn save_change(&self, repo: &str, branch: &str, report: &Report) -> Result<()> {
        self.lock().execute(
            "INSERT INTO changes (repo_id, branch, head, status, report)
             SELECT id, ?2, ?3, 'open', ?4 FROM repos WHERE name = ?1
             ON CONFLICT (repo_id, branch) DO UPDATE SET
                status = CASE WHEN status = 'closed' AND head = excluded.head THEN 'closed' ELSE 'open' END,
                head = excluded.head, report = excluded.report",
            params![repo, branch, report.head, serde_json::to_string(report)?],
        )?;
        Ok(())
    }

    pub fn approve(&self, id: i64, fingerprint: &str, person: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE changes SET approved = ?2, approved_by = ?3 WHERE id = ?1 AND status = 'open'",
            params![id, fingerprint, person],
        )?;
        Ok(())
    }

    pub fn finish_change(&self, id: i64, status: &str, person: &str) -> Result<()> {
        self.lock().execute(
            "UPDATE changes SET status = ?2, merged_by = ?3 WHERE id = ?1",
            params![id, status, person],
        )?;
        Ok(())
    }

    pub fn drop_change(&self, repo: &str, branch: &str) -> Result<()> {
        self.lock().execute(
            "DELETE FROM changes WHERE branch = ?2 AND status != 'merged'
             AND repo_id = (SELECT id FROM repos WHERE name = ?1)",
            [repo, branch],
        )?;
        Ok(())
    }
}

type Rows<T> = rusqlite::Result<T>;
