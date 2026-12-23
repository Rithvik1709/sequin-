use crate::app::{self, App, MAX_UPLOAD, Shared, sync_later};
use crate::error::{Error, Result};
use crate::git::Repo;
use crate::review::{blockers, needs_approval};
use crate::runner::{self, Order};
use crate::store::{Change, DAY, Identity, Limits, Owner, Task, now, valid_name};
use crate::team;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Extension, Json, Router};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::Deserialize;
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const COOKIE: &str = "sequin_session";
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn router(app: Shared) -> Router {
    let api = Router::new()
        .route("/board", get(board))
        .route("/logout", post(logout))
        .route("/repos", post(add_repo))
        .route("/agents", post(add_agent))
        .route("/tasks", post(add_task))
        .route("/tasks/{id}", get(task_detail))
        .route("/tasks/{id}/start", post(start_task))
        .route("/tasks/{id}/stop", post(stop_task))
        .route("/tasks/{id}/message", post(message_task))
        .route("/tasks/{id}/answer", post(answer_task))
        .route("/posts", post(add_post))
        .route("/posts/{id}/start", post(start_post))
        .route("/posts/{id}/remove", post(remove_post))
        .route("/changes/{id}", get(change_detail))
        .route("/changes/{id}/approve", post(approve_change))
        .route("/changes/{id}/merge", post(merge_change))
        .route("/changes/{id}/close", post(close_change))
        .layer(middleware::from_fn_with_state(app.clone(), require_person))
        .route("/login", post(login))
        .layer(middleware::from_fn(require_marker));
    Router::new()
        .nest("/api", api)
        .nest("/agent", agent_routes())
        .route("/git/{*path}", any(git))
        .route(
            "/",
            get(|| {
                asset(
                    "text/html; charset=utf-8",
                    include_str!("../../board/index.html"),
                )
            }),
        )
        .route(
            "/app.js",
            get(|| {
                asset(
                    "text/javascript; charset=utf-8",
                    include_str!("../../board/app.js"),
                )
            }),
        )
        .route(
            "/style.css",
            get(|| {
                asset(
                    "text/css; charset=utf-8",
                    include_str!("../../board/style.css"),
                )
            }),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(middleware::from_fn_with_state(
            app.clone(),
            require_local_host,
        ))
        .with_state(app)
}

fn agent_routes() -> Router<Shared> {
    Router::new()
        .route("/team", post(team_overview))
        .route("/send_message", post(team_send))
        .route("/read_messages", post(team_read))
        .route("/pick_up", post(team_pick_up))
        .route("/hand_over", post(team_hand_over))
}

fn agent_task(app: &App, headers: &HeaderMap) -> Result<Task> {
    let identity = match headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
    {
        Some(token) => app.store.identify(token)?,
        None => None,
    };
    match identity {
        Some(Identity::Task { id }) => app.store.task(id),
        _ => Err(Error::new(
            StatusCode::UNAUTHORIZED,
            "only a running agent can use this",
        )),
    }
}

async fn team_overview(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let task = agent_task(&app, &headers)?;
    Ok(Json(team::overview(&app, &task)?))
}

#[derive(Deserialize)]
struct TeamMessage {
    task: Option<i64>,
    text: String,
}

async fn team_send(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<TeamMessage>,
) -> Result<Json<Value>> {
    let task = agent_task(&app, &headers)?;
    Ok(Json(match body.task {
        Some(to) => team::send(&app, &task, to, &body.text)?,
        None => team::post(&app, &task, &body.text)?,
    }))
}

async fn team_pick_up(State(app): State<Shared>, headers: HeaderMap) -> Result<Json<Value>> {
    let task = agent_task(&app, &headers)?;
    Ok(Json(team::pick_up(&app, &task)?))
}

#[derive(Deserialize)]
struct Wait {
    #[serde(default)]
    wait_seconds: u64,
}

async fn team_read(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Wait>,
) -> Result<Json<Value>> {
    let task = agent_task(&app, &headers)?;
    Ok(Json(team::read(&app, &task, body.wait_seconds).await?))
}

#[derive(Deserialize)]
struct Handover {
    agent: String,
    title: String,
    instructions: String,
}

async fn team_hand_over(
    State(app): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Handover>,
) -> Result<Json<Value>> {
    let task = agent_task(&app, &headers)?;
    Ok(Json(team::hand_over(
        &app,
        &task,
        &body.agent,
        &body.title,
        &body.instructions,
    )?))
}

async fn asset(kind: &'static str, body: &'static str) -> Response {
    (
        [
            (header::CONTENT_TYPE, kind),
            (header::CONTENT_SECURITY_POLICY, POLICY),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body,
    )
        .into_response()
}

async fn require_local_host(State(app): State<Shared>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
        .unwrap_or_default();
    let local = ["127.0.0.1", "localhost"]
        .iter()
        .any(|name| host == format!("{name}:{}", app.port));
    if local {
        next.run(request).await
    } else {
        Error::new(
            StatusCode::FORBIDDEN,
            "open this page as 127.0.0.1 or localhost",
        )
        .into_response()
    }
}

async fn require_marker(request: Request, next: Next) -> Response {
    if request.method() == Method::GET || request.headers().contains_key("x-sequin") {
        next.run(request).await
    } else {
        Error::new(StatusCode::FORBIDDEN, "missing request header").into_response()
    }
}

#[derive(Clone)]
struct Person(String);

fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(name, value)| (name == COOKIE).then_some(value))
}

async fn require_person(State(app): State<Shared>, mut request: Request, next: Next) -> Response {
    let identity = match session_token(request.headers()) {
        Some(token) => app.store.identify(token),
        None => Ok(None),
    };
    match identity {
        Ok(Some(Identity::Person(name))) => {
            request.extensions_mut().insert(Person(name));
            next.run(request).await
        }
        Ok(_) => Error::new(StatusCode::UNAUTHORIZED, "sign in first").into_response(),
        Err(error) => error.into_response(),
    }
}

#[derive(Deserialize)]
struct Login {
    token: String,
}

fn cookie(value: &str, age: i64) -> Result<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{COOKIE}={value}; Path=/; Max-Age={age}; HttpOnly; SameSite=Strict"
    ))
    .map_err(Error::internal)
}

async fn login(State(app): State<Shared>, Json(body): Json<Login>) -> Result<Response> {
    let Some(Identity::Person(name)) = app.store.identify(body.token.trim())? else {
        return Err(Error::new(
            StatusCode::UNAUTHORIZED,
            "that access token is not valid",
        ));
    };
    let person = app.store.person(&name)?;
    let token = app.store.issue_token(Owner::Session(person), 30 * DAY)?;
    Ok((
        [(header::SET_COOKIE, cookie(&token, 30 * DAY)?)],
        Json(json!({ "name": name })),
    )
        .into_response())
}

async fn logout(State(app): State<Shared>, headers: HeaderMap) -> Result<Response> {
    if let Some(token) = session_token(&headers) {
        app.store.revoke(token)?;
    }
    Ok(([(header::SET_COOKIE, cookie("", 0)?)], Json(json!({}))).into_response())
}

fn column(task: Option<&Task>, change: Option<&Change>, asking: bool) -> &'static str {
    match task.map(|task| task.status.as_str()) {
        Some("todo" | "stopped") => return "todo",
        Some("working") if asking => return "needs_you",
        Some("working") => return "working",
        Some("failed" | "limit") => return "needs_you",
        Some("handed_over") => return "closed",
        _ => {}
    }
    match change {
        None => "needs_you",
        Some(change) if change.status == "merged" => "merged",
        Some(change) if change.status == "closed" => "closed",
        Some(change) if blockers(change).is_empty() => "review",
        Some(_) => "needs_you",
    }
}

fn describe(change: &Change, all: &[Change]) -> Value {
    let overlaps: Vec<_> = all
        .iter()
        .filter(|other| {
            change.status == "open"
                && other.status == "open"
                && other.id != change.id
                && other.repo == change.repo
        })
        .filter_map(|other| {
            let shared: Vec<_> = other
                .report
                .changed
                .iter()
                .filter(|path| change.report.changed.contains(path))
                .collect();
            (!shared.is_empty()).then(|| json!({ "branch": other.branch, "files": shared }))
        })
        .collect();
    json!({
        "id": change.id,
        "repo": change.repo,
        "branch": change.branch,
        "head": change.head,
        "status": change.status,
        "report": change.report,
        "blockers": blockers(change),
        "needs_approval": needs_approval(change),
        "approved_by": change.report.gains().then_some(change.approved_by.as_ref()).flatten().filter(|_| !needs_approval(change)),
        "merged_by": change.merged_by,
        "overlaps": overlaps,
    })
}

fn waiting_reviews(app: &App) -> Result<usize> {
    let changes = app.store.changes()?;
    Ok(changes
        .iter()
        .filter(|change| change.status == "open")
        .count())
}

async fn board(
    State(app): State<Shared>,
    Extension(person): Extension<Person>,
) -> Result<Json<Value>> {
    let changes = app.store.changes()?;
    let tasks = app.store.tasks()?;
    let messages = app.store.latest_messages()?;
    let handovers = app.store.handovers()?;
    let posts = app.store.posts()?;
    let runs = app.runs();
    let mut cards = Vec::new();
    for task in &tasks {
        let change = changes
            .iter()
            .find(|change| change.repo == task.repo && change.branch == task.branch());
        let questions = runs
            .get(&task.id)
            .map(|run| run.questions.as_slice())
            .unwrap_or_default();
        cards.push(json!({
            "key": format!("task-{}", task.id),
            "column": column(Some(task), change, !questions.is_empty()),
            "task": task,
            "limits": app.limits(task),
            "questions": questions,
            "message": messages.iter().find(|message| message.from_task == task.id || message.to_task == task.id),
            "picked_up": posts.iter().find(|post| post.task == Some(task.id)),
            "handed_over_by": handovers.iter().find(|(id, _, _)| *id == task.id).map(|(_, from, agent)| json!({ "task": from, "agent": agent })),
            "change": change.map(|change| describe(change, &changes)),
        }));
    }
    for change in &changes {
        let has_card = tasks
            .iter()
            .any(|task| task.repo == change.repo && task.branch() == change.branch);
        if !has_card {
            cards.push(json!({
                "key": format!("change-{}", change.id),
                "column": column(None, Some(change), false),
                "questions": [],
                "change": describe(change, &changes),
            }));
        }
    }
    drop(runs);
    Ok(Json(json!({
        "person": person.0,
        "now": now(),
        "repos": app.store.repos()?,
        "agents": app.store.agents()?.iter().map(|agent| json!({ "id": agent.id, "name": agent.name, "command": agent.command })).collect::<Vec<_>>(),
        "cards": cards,
        "posts": posts.iter().filter(|post| post.task.is_none()).collect::<Vec<_>>(),
        "open_changes": waiting_reviews(&app)?,
        "review_limit": app.review_limit,
        "limits": app.limits,
        "sandboxed": app.agent_sandbox.is_some(),
    })))
}

#[derive(Deserialize)]
struct NewRepo {
    name: String,
}

async fn add_repo(State(app): State<Shared>, Json(body): Json<NewRepo>) -> Result<Json<Value>> {
    let name = valid_name(&body.name)?;
    let path = app.data.join("repos").join(format!("{name}.git"));
    if path.exists() {
        return Err(Error::conflict(format!(
            "a repository called `{name}` already exists"
        )));
    }
    Repo::create(path)?;
    app.store.add_repo(name)?;
    Ok(Json(json!({ "name": name })))
}

#[derive(Deserialize)]
struct NewAgent {
    name: String,
    command: Vec<String>,
}

async fn add_agent(State(app): State<Shared>, Json(body): Json<NewAgent>) -> Result<Json<Value>> {
    let name = valid_name(&body.name)?;
    if body
        .command
        .first()
        .is_none_or(|program| program.is_empty())
    {
        return Err(Error::invalid("give the command that starts this agent"));
    }
    app.store.add_agent(name, &body.command)?;
    Ok(Json(json!({ "name": name })))
}

#[derive(Deserialize)]
struct NewTask {
    repo: String,
    agent: String,
    title: String,
    prompt: String,
    max_minutes: Option<f64>,
    max_cost: Option<f64>,
}

async fn add_task(State(app): State<Shared>, Json(body): Json<NewTask>) -> Result<Json<Value>> {
    let title = body.title.trim();
    if title.is_empty() || title.chars().count() > 200 || title.contains('\n') {
        return Err(Error::invalid(
            "give the task a one-line title of up to 200 characters",
        ));
    }
    Limits::check(body.max_minutes, body.max_cost)?;
    let id = app
        .store
        .add_task(&body.repo, &body.agent, title, body.prompt.trim())?;
    app.store.set_limits(id, body.max_minutes, body.max_cost)?;
    Ok(Json(json!({ "id": id })))
}

async fn task_detail(State(app): State<Shared>, Path(id): Path<i64>) -> Result<Json<Value>> {
    Ok(Json(json!({
        "task": app.store.task(id)?,
        "events": app.store.events(id)?,
    })))
}

fn start(app: &Shared, id: i64, message: Option<String>) -> Result<()> {
    let task = app.store.task(id)?;
    let changes = app.store.changes()?;
    let own = changes
        .iter()
        .find(|change| change.repo == task.repo && change.branch == task.branch());
    if own.is_some_and(|change| change.status == "merged") {
        return Err(Error::conflict(
            "this task is already merged; create a new one",
        ));
    }
    let waiting = waiting_reviews(app)?;
    if own.is_none() && waiting >= app.review_limit {
        return Err(Error::conflict(format!(
            "{waiting} changes are waiting for you. Merge or close one before starting more work."
        )));
    }
    app.store.renew_allowance(id)?;
    runner::start(app, id, message)
}

#[derive(Deserialize)]
struct NewPost {
    repo: String,
    text: String,
}

async fn add_post(
    State(app): State<Shared>,
    Extension(person): Extension<Person>,
    Json(body): Json<NewPost>,
) -> Result<Json<Value>> {
    let id = app
        .store
        .add_post(&body.repo, &person.0, team::text(&body.text)?)?;
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
struct ChosenAgent {
    agent: String,
}

async fn start_post(
    State(app): State<Shared>,
    Path(id): Path<i64>,
    Json(body): Json<ChosenAgent>,
) -> Result<Json<Value>> {
    let gone = || Error::conflict("an agent already picked this up");
    let post = app
        .store
        .posts()?
        .into_iter()
        .find(|post| post.id == id && post.task.is_none())
        .ok_or_else(gone)?;
    let line = post.text.lines().next().unwrap_or_default();
    let title: String = line.chars().take(80).collect();
    let task = app
        .store
        .add_task(&post.repo, &body.agent, &title, &post.text)?;
    if app.store.pick_up(task, Some(id))?.is_none() {
        app.store.delete_unstarted(task)?;
        return Err(gone());
    }
    start(&app, task, None)?;
    Ok(Json(json!({ "id": task })))
}

async fn remove_post(State(app): State<Shared>, Path(id): Path<i64>) -> Result<Json<Value>> {
    if app.store.remove_post(id)? {
        Ok(Json(json!({})))
    } else {
        Err(Error::conflict("an agent already picked this up"))
    }
}

async fn start_task(State(app): State<Shared>, Path(id): Path<i64>) -> Result<Json<Value>> {
    start(&app, id, None)?;
    Ok(Json(json!({})))
}

fn order(app: &App, id: i64, order: Order) -> Result<()> {
    app.runs()
        .get(&id)
        .and_then(|run| run.commands.send(order).ok())
        .ok_or_else(|| Error::conflict("this agent is not running"))
}

async fn stop_task(State(app): State<Shared>, Path(id): Path<i64>) -> Result<Json<Value>> {
    order(&app, id, Order::Stop)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct Message {
    text: String,
}

async fn message_task(
    State(app): State<Shared>,
    Path(id): Path<i64>,
    Json(body): Json<Message>,
) -> Result<Json<Value>> {
    let text = body.text.trim().to_owned();
    if text.is_empty() {
        return Err(Error::invalid("write a message first"));
    }
    let running = app.runs().contains_key(&id);
    if running {
        order(&app, id, Order::Message(text))?;
    } else {
        start(&app, id, Some(text.clone()))?;
        app.store.add_event(id, "you", &text)?;
    }
    Ok(Json(json!({ "queued": running })))
}

#[derive(Deserialize)]
struct Answer {
    question: String,
    option: String,
}

async fn answer_task(
    State(app): State<Shared>,
    Path(id): Path<i64>,
    Json(body): Json<Answer>,
) -> Result<Json<Value>> {
    let offered = app.runs().get(&id).is_some_and(|run| {
        run.questions.iter().any(|question| {
            question.id == body.question
                && question
                    .options
                    .iter()
                    .any(|choice| choice.id == body.option)
        })
    });
    if !offered {
        return Err(Error::conflict("this question was already answered"));
    }
    order(
        &app,
        id,
        Order::Answer {
            question: body.question,
            option: body.option,
        },
    )?;
    Ok(Json(json!({})))
}

async fn change_detail(State(app): State<Shared>, Path(id): Path<i64>) -> Result<Json<Value>> {
    let change = app.store.change(id)?;
    let repo = app.repo(&change.repo)?;
    let merge = repo.merge_tree(&change.report.main, &change.head)?;
    let patch = repo.patch(&change.report.main, &merge.tree)?;
    Ok(Json(json!({
        "change": describe(&change, &app.store.changes()?),
        "patch": patch,
    })))
}

#[derive(Deserialize)]
struct Approval {
    fingerprint: String,
}

async fn approve_change(
    State(app): State<Shared>,
    Extension(person): Extension<Person>,
    Path(id): Path<i64>,
    Json(body): Json<Approval>,
) -> Result<Json<Value>> {
    app::approve(&app, id, &body.fingerprint, &person.0).await?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
struct MergeRequest {
    head: String,
}

async fn merge_change(
    State(app): State<Shared>,
    Extension(person): Extension<Person>,
    Path(id): Path<i64>,
    Json(body): Json<MergeRequest>,
) -> Result<Json<Value>> {
    app::merge(&app, id, &body.head, &person.0).await?;
    Ok(Json(json!({})))
}

async fn close_change(
    State(app): State<Shared>,
    Extension(person): Extension<Person>,
    Path(id): Path<i64>,
) -> Result<Json<Value>> {
    if app.store.change(id)?.status != "open" {
        return Err(Error::conflict("this change is no longer open"));
    }
    app.store.finish_change(id, "closed", &person.0)?;
    Ok(Json(json!({})))
}

fn git_identity(app: &App, headers: &HeaderMap) -> Result<Option<Identity>> {
    let password = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Basic "))
        .and_then(|value| BASE64_STANDARD.decode(value).ok())
        .and_then(|value| String::from_utf8(value).ok())
        .and_then(|value| {
            value
                .split_once(':')
                .map(|(_, password)| password.to_owned())
        });
    match password {
        Some(password) => app.store.identify(&password),
        None => Ok(None),
    }
}

async fn git(
    State(app): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    Path(path): Path<String>,
    body: Bytes,
) -> Result<Response> {
    let Some(identity) = git_identity(&app, &headers)? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"Sequin Host\"")],
            "use your access token as the password",
        )
            .into_response());
    };
    let (folder, service) = path
        .split_once('/')
        .filter(|(_, service)| {
            matches!(
                *service,
                "info/refs" | "git-upload-pack" | "git-receive-pack"
            )
        })
        .ok_or_else(|| Error::missing("not found"))?;
    let name = folder.strip_suffix(".git").unwrap_or(folder);
    let repo = app.repo(name)?;
    let (user, prefix) = match identity {
        Identity::Person(person) => (person, "refs/heads/".to_owned()),
        Identity::Task { id } => {
            let task = app.store.task(id)?;
            if task.repo != name {
                return Err(Error::missing(format!(
                    "there is no repository called `{name}`"
                )));
            }
            let branch = format!("refs/heads/{}", task.branch());
            (task.agent, branch)
        }
    };
    let response = backend(
        &app, &repo, service, &user, &prefix, &method, &uri, &headers, body,
    )
    .await?;
    if service == "git-receive-pack" {
        sync_later(&app, name);
    }
    Ok(response)
}

#[allow(clippy::too_many_arguments)]
async fn backend(
    app: &App,
    repo: &Repo,
    service: &str,
    user: &str,
    prefix: &str,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    body: Bytes,
) -> Result<Response> {
    let text = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let settings = [
        (
            "core.hooksPath",
            app.data.join("hooks").to_string_lossy().into_owned(),
        ),
        ("receive.fsckObjects", "true".to_owned()),
        ("receive.maxInputSize", MAX_UPLOAD.to_string()),
        ("safe.directory", "*".to_owned()),
    ];
    let mut command = Command::new("git");
    command
        .arg("http-backend")
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_COUNT", settings.len().to_string())
        .env("GIT_PROJECT_ROOT", &repo.path)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("GIT_PROTOCOL", text("git-protocol"))
        .env("PATH_INFO", format!("/{service}"))
        .env("QUERY_STRING", uri.query().unwrap_or_default())
        .env("REQUEST_METHOD", method.as_str())
        .env("CONTENT_TYPE", text("content-type"))
        .env("CONTENT_LENGTH", body.len().to_string())
        .env("HTTP_CONTENT_ENCODING", text("content-encoding"))
        .env("REMOTE_USER", user)
        .env("REMOTE_ADDR", "127.0.0.1")
        .env("SEQUIN_PREFIX", prefix)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .kill_on_drop(true);
    for (index, (key, value)) in settings.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{index}"), key)
            .env(format!("GIT_CONFIG_VALUE_{index}"), value);
    }
    let mut child = command.spawn()?;
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| Error::internal("git has no input"))?;
    let feed = tokio::spawn(async move {
        let _ = input.write_all(&body).await;
    });
    let output = child.wait_with_output().await?;
    let _ = feed.await;
    let split = output
        .stdout
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or_else(|| Error::internal("git returned an unreadable reply"))?;
    let mut response = Response::builder();
    for line in String::from_utf8_lossy(&output.stdout[..split]).lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.eq_ignore_ascii_case("status") {
            let code = value.split(' ').next().unwrap_or_default();
            response = response.status(code);
        } else {
            response = response.header(name, value);
        }
    }
    response
        .body(Body::from(output.stdout[split + 4..].to_vec()))
        .map_err(Error::internal)
}
