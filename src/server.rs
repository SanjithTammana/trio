//! Local HTTP server: embedded UI, JSON views, SSE change feed.
//!
//! `View` is the interface each screen implements; the server only routes to views.
//! Security (same rules as desk.mjs): bind 127.0.0.1, Host must match (else 421), writes need
//! the per-run token and a same-origin request, every response is `no-store`.

use crate::room::Room;
use axum::{
    body::{Body, Bytes},
    extract::{Query, State},
    http::{header, HeaderMap, HeaderValue, Request, StatusCode},
    middleware::{self, Next},
    response::{sse::{Event as SseEvent, KeepAlive, Sse}, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio_stream::{wrappers::BroadcastStream, StreamExt};

/// The web UI, built by `npm run build` in web/. A build without it still compiles and serves
/// the API (the native window needs nothing else); the page then says how to build it.
#[derive(RustEmbed)]
#[folder = "web/dist/"]
#[allow_missing = true]
struct Assets;

pub struct App {
    pub room: Mutex<Room>,
    pub token: String,
    pub hosts: Vec<String>,
    pub tx: broadcast::Sender<u64>,
    /// Wakes the idle loop: a page connected, or a message/pause arrived.
    pub wake: tokio::sync::Notify,
    /// `hook::room_id` of this server's room; a poke must carry it.
    pub room_id: String,
    /// The last serialized /api/state and the `rev` it was built at.
    pub snapshot: Mutex<Option<(u64, Bytes)>>,
    /// Bounded in-memory OTLP/HTTP JSON span and metric store.
    pub otel: Mutex<crate::otel::OtelStore>,
}

impl App {
    /// Watched = a visible page holds the event stream (hidden tabs disconnect themselves).
    pub fn active(&self) -> bool {
        // Held wakes keep the room ticking, so a limit that resets with no page open still wakes.
        self.tx.receiver_count() > 0 || { let r = self.room.lock().expect("room lock"); r.any_running() || r.has_held() }
    }
}

pub trait View: Send + Sync {
    fn snapshot(&self, room: &Room) -> serde_json::Value;
}

pub struct ChatView;
impl View for ChatView {
    fn snapshot(&self, room: &Room) -> serde_json::Value {
        serde_json::json!({ "messages": room.messages(400) })
    }
}

/// Edge kinds a client draws.
const DRAWN_EDGES: &[&str] = &["implements"];

fn graph_snapshot(room: &Room, work: &HashMap<String, crate::work::Work>) -> serde_json::Value {
    use crate::graph::Node;
    use crate::model::{Entity, Summarized, Timed};
    let mut items: Vec<_> = room.graph.items.values().collect();
    items.sort_by(|a, b| a.at().cmp(b.at()).then(a.id().cmp(b.id())));
    let nodes: Vec<_> = items.iter().map(|n| {
        let w = work.get(n.id());
        let state = match w {
            Some(w) => &w.state,
            None => crate::work::latest_verdict(n).map_or(n.base_state(), |v| &v.outcome),
        };
        let mut v = serde_json::json!({
            "id": n.id(), "kind": n.kind(), "lane": n.lane(), "state": state,
            "first": n.at(), "last": n.last, "summary": n.summary(),
            "touches": n.touches, "steps": n.steps,
        });
        if let Some(w) = w {
            v["work"] = serde_json::json!(w);
        }
        v
    }).collect();
    // Clients draw only these; the other derived edges stay server-side.
    let drawn: Vec<_> = room.graph.edges.iter().filter(|e| DRAWN_EDGES.contains(&e.kind.as_str())).collect();
    serde_json::json!({
        "items": nodes, "edges": drawn, "now": room.graph.now,
        "touches": room.graph.touches, "merged": room.graph.merged,
    })
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/state", get(state))
        .route("/api/spend", get(spend_api))
        .route("/api/cache", get(cache_api))
        .route("/api/tools", get(tools_api))
        .route("/api/automate", get(automate_api))
        .route("/api/context", get(context_api))
        .route("/api/config", get(config_get).post(config_post))
        .route("/api/files", get(files_list_api))
        .route("/api/file", get(file_read_api).post(file_write_api))
        .route("/api/diff", get(diff_api))
        .route("/api/diff/files", get(diff_files_api))
        .route("/api/route", get(route_api))
        .route("/api/toolchains", get(toolchains_api))
        .route("/api/extensions", get(extensions_get_api))
        .route("/api/extensions/import", post(extensions_import_api))
        .route("/api/extensions/open-ide", post(extensions_open_ide_api))
        .route("/api/worktrees", get(worktrees_get_api).post(worktrees_post_api))
        .route("/api/lsp", get(lsp_status_api))
        .route("/ws/pty", get(pty_ws_api))
        .route("/ws/lsp/:lang", get(lsp_ws_api))
        .route("/api/groups", get(groups_get).post(groups_post))
        .route("/api/pr", get(pr_api))
        .route("/api/version", get(version_api))
        .route("/api/storage", get(storage_api))
        .route("/api/otel", get(otel_api))
        .route("/api/codemap", get(codemap_api))
        .route("/api/profile", get(profile_api))
        .route("/api/hygiene", get(hygiene_api))
        .route("/api/handoff", get(handoff_api))
        .route(
            "/v1/traces",
            post(otel_traces_ingest).layer(axum::extract::DefaultBodyLimit::max(crate::otel::MAX_BODY_BYTES)),
        )
        .route(
            "/v1/metrics",
            post(otel_metrics_ingest).layer(axum::extract::DefaultBodyLimit::max(crate::otel::MAX_BODY_BYTES)),
        )
        .route("/api/detail", get(detail))
        .route("/api/events", get(events))
        .route("/api/say", post(say))
        .route("/api/pause", post(pause))
        .route("/api/models", get(models_list))
        .route("/api/agent", post(agent_model))
        .route("/api/gate", post(gate))
        .route("/api/control", post(control))
        .route("/api/interrupt", post(interrupt))
        .route("/api/rewind", post(rewind))
        // An attachment streams in as raw bytes; the handler enforces the room's limit itself.
        .route("/api/attach", post(attach).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/api/attachments", post(attachments))
        .route("/api/poke", post(poke))
        .route("/api/is", post(is_room))
        .route("/api/seen", post(seen))
        .route("/api/rooms", get(rooms))
        .route("/api/rooms/open", post(open_room))
        .fallback(get(asset))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

async fn guard(State(app): State<Arc<App>>, req: Request<Body>, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    let mut res = if app.hosts.iter().any(|h| h == host) {
        next.run(req).await
    } else {
        (StatusCode::MISDIRECTED_REQUEST, "wrong host").into_response()
    };
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

static REPORT_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
static CONFIG_SEM: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

async fn spend_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::spend::summarize(&root)
    })
    .await;
    match res {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/spend failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not summarize spend").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/spend task panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not summarize spend").into_response()
        }
    }
}

async fn cache_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let (root, active_enabled) = {
        let room = app.room.lock().expect("room lock");
        (room.root.clone(), room.cfg.shared_cache.unwrap_or(true))
    };
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::cache::status(&root)
    })
    .await;
    match res {
        Ok(Ok(st)) => Json(serde_json::json!({
            "room": st.room,
            "enabled": st.enabled,
            "active_enabled": active_enabled,
            "restart_required": st.enabled != active_enabled,
            "root": st.root,
            "entries": st.entries,
        }))
        .into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/cache failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect cache").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/cache task panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect cache").into_response()
        }
    }
}

async fn tools_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::tools::inventory(&root)
    })
    .await;
    match res {
        Ok(Ok(inv)) => Json(inv).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/tools failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect tools").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/tools task panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect tools").into_response()
        }
    }
}

async fn automate_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::automate::analyze(&root, 2)
    })
    .await;
    match res {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/automate failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not analyze automations").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/automate task panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not analyze automations").into_response()
        }
    }
}

async fn context_api(State(app): State<Arc<App>>, Query(params): Query<HashMap<String, String>>) -> Response {
    let q = params.get("q").map(|s| s.trim()).unwrap_or("");
    if q.is_empty() {
        return (StatusCode::BAD_REQUEST, "missing query parameter `q`").into_response();
    }
    let budget = params
        .get("budget")
        .and_then(|b| b.parse::<usize>().ok())
        .unwrap_or(4000);
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let query = q.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::context::resolve(&root, &query, budget)
    })
    .await;
    match res {
        Ok(Ok(slice)) => Json(slice).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/context failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not resolve context").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/context task panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not resolve context").into_response()
        }
    }
}

#[derive(Deserialize)]
struct ConfigPostReq {
    token: String,
    #[serde(flatten)]
    patch: crate::config_edit::SafeConfigPatch,
}

async fn config_get(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::config_edit::read_safe(&root)
    })
    .await;
    match res {
        Ok(Ok(cfg)) => Json(cfg).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/config GET failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not read config").into_response()
        }
        Err(e) => {
            eprintln!("trio: /api/config GET panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not read config").into_response()
        }
    }
}

async fn config_post(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<ConfigPostReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = CONFIG_SEM.acquire().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "config lock closed").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let patch = r.patch;
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::config_edit::update_safe(&root, patch)
    })
    .await;
    match res {
        Ok(Ok(cfg)) => {
            let (rev, restart_required) = {
                let mut room = app.room.lock().expect("room lock");
                let prev_cache = room.cfg.shared_cache.unwrap_or(true);
                room.cfg.hop_budget = cfg.hop_budget;
                room.cfg.disabled_tools = cfg.disabled_tools.clone();
                room.cfg.cache_ttl = Some(cfg.cache_ttl.clone());
                room.cfg.local_keep_alive = Some(cfg.local_keep_alive.clone());
                room.rev = room.rev.wrapping_add(1);
                (room.rev, prev_cache != cfg.shared_cache)
            };
            let _ = app.tx.send(rev);
            Json(serde_json::json!({ "config": cfg, "restart_required": restart_required }))
                .into_response()
        }
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(e) => {
            eprintln!("trio: /api/config POST panicked: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not update config").into_response()
        }
    }
}

async fn files_list_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::files::list_source_files(&root)
    })
    .await;
    match res {
        Ok(Ok(files)) => Json(serde_json::json!({ "files": files })).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/files failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not list files").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not list files").into_response(),
    }
}

async fn file_read_api(State(app): State<Arc<App>>, Query(params): Query<HashMap<String, String>>) -> Response {
    let rel = params.get("path").map(String::as_str).unwrap_or("");
    if rel.is_empty() {
        return (StatusCode::BAD_REQUEST, "missing `path` query parameter").into_response();
    }
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let rel_owned = rel.to_string();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::files::read_source_file(&root, &rel_owned)
    })
    .await;
    match res {
        Ok(Ok(view)) => Json(view).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not read file").into_response(),
    }
}

#[derive(Deserialize)]
struct FileWriteReq {
    token: String,
    path: String,
    content: String,
}

async fn file_write_api(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<FileWriteReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = CONFIG_SEM.acquire().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "config lock closed").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::files::write_source_file(&root, &r.path, &r.content)
    })
    .await;
    match res {
        Ok(Ok(view)) => Json(view).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not save file").into_response(),
    }
}

async fn worktrees_get_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        let worktrees = crate::files::list_worktrees(&root);
        let cache = crate::cache::status(&root).ok();
        let storage_env = crate::files::detect_storage_env(&root);
        (worktrees, cache, storage_env)
    })
    .await;
    match res {
        Ok((worktrees, cache, storage_env)) => Json(serde_json::json!({
            "worktrees": worktrees,
            "cache": cache,
            "storage_env": storage_env,
        }))
        .into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect worktrees").into_response(),
    }
}

#[derive(Deserialize)]
struct WorktreePostReq {
    token: String,
    action: String,
    #[serde(default)]
    name: String,
}

async fn worktrees_post_api(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<WorktreePostReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = CONFIG_SEM.acquire().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "config lock closed").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        match r.action.as_str() {
            "create" => {
                crate::files::create_thin_worktree(&root, &r.name)?;
                Ok(crate::files::list_worktrees(&root))
            }
            "prune" => {
                crate::files::prune_worktrees(&root)?;
                Ok(crate::files::list_worktrees(&root))
            }
            "jj-workspace" => {
                crate::files::create_jj_workspace(&root, &r.name)?;
                Ok(crate::files::list_worktrees(&root))
            }
            _ => Err::<Vec<crate::files::WorktreeInfo>, String>("action must be `create`, `prune`, or `jj-workspace`".to_string()),
        }
    })
    .await;
    match res {
        Ok(Ok(worktrees)) => Json(serde_json::json!({ "worktrees": worktrees })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not update worktrees").into_response(),
    }
}

#[derive(Deserialize)]
struct PtyQuery {
    token: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
}

async fn pty_ws_api(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<PtyQuery>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> Response {
    if !allowed(&app, &headers, &q.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = crate::pty::PTY_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many open terminals (max 4)").into_response();
    };
    let (root, shared_cache, toolchains) = {
        let room = app.room.lock().expect("room lock");
        (room.root.clone(), room.cfg.shared_cache.unwrap_or(true), room.cfg.toolchains.clone())
    };
    let cwd = match crate::pty::resolve_pty_cwd(&root, q.cwd.as_deref()) {
        Ok(c) => c,
        Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
    };
    let cols = q.cols.unwrap_or(80);
    let rows = q.rows.unwrap_or(24);
    ws.on_upgrade(move |socket| {
        crate::pty::handle_socket(socket, root, cwd, shared_cache, toolchains, cols, rows, permit)
    })
}

async fn lsp_status_api() -> Response {
    Json(serde_json::json!({ "servers": crate::lsp::status() })).into_response()
}

#[derive(Deserialize)]
struct LspQuery {
    token: String,
}

async fn lsp_ws_api(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    axum::extract::Path(lang): axum::extract::Path<String>,
    Query(q): Query<LspQuery>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> Response {
    if !allowed(&app, &headers, &q.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = crate::lsp::LSP_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many open LSP sessions (max 6)").into_response();
    };
    let (root, toolchains) = {
        let room = app.room.lock().expect("room lock");
        (room.root.clone(), room.cfg.toolchains.clone())
    };
    ws.on_upgrade(move |socket| crate::lsp::handle_ws(socket, root, lang, toolchains, permit))
}

async fn diff_files_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::files::git_diff_files(&root)
    })
    .await;
    match res {
        Ok(Ok(files)) => Json(serde_json::json!({ "files": files })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect diff files").into_response(),
    }
}

async fn route_api(State(app): State<Arc<App>>, Query(params): Query<HashMap<String, String>>) -> Response {
    let task = params.get("task").map(String::as_str).unwrap_or("");
    let root = app.room.lock().expect("room lock").root.clone();
    match crate::route::route_task(&root, task) {
        Ok(decision) => Json(decision).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn toolchains_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let (root, selected) = {
        let room = app.room.lock().expect("room lock");
        (room.root.clone(), room.cfg.toolchains.clone())
    };
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        let detected = crate::toolchains::discover(&root);
        let run_configs = crate::extensions::discover_run_configs(&root);
        (detected, run_configs)
    })
    .await;
    match res {
        Ok((detected, run_configs)) => Json(serde_json::json!({
            "detected": detected,
            "selected": selected,
            "run_configs": run_configs,
        }))
        .into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not discover toolchains").into_response(),
    }
}

async fn extensions_get_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        serde_json::json!({
            "themes": crate::extensions::list_themes(&root),
            "run_configs": crate::extensions::discover_run_configs(&root),
            "external_ides": crate::extensions::detect_external_ides(),
        })
    })
    .await;
    match res {
        Ok(val) => Json(val).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not list extensions").into_response(),
    }
}

#[derive(Deserialize)]
struct ExtImportReq {
    token: String,
    kind: String,
    name: String,
    content: String,
}

async fn extensions_import_api(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(r): Json<ExtImportReq>,
) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = CONFIG_SEM.acquire().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "config lock closed").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::extensions::import_theme(&root, &r.kind, &r.name, &r.content)
    })
    .await;
    match res {
        Ok(Ok(theme)) => Json(serde_json::json!({ "theme": theme })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not import theme").into_response(),
    }
}

#[derive(Deserialize)]
struct OpenIdeReq {
    token: String,
    ide: String,
    path: String,
    #[serde(default = "default_one")]
    line: u32,
}

fn default_one() -> u32 {
    1
}

async fn extensions_open_ide_api(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(r): Json<OpenIdeReq>,
) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let root = app.room.lock().expect("room lock").root.clone();
    match crate::extensions::open_in_external_ide(&r.ide, &root, &r.path, r.line) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

async fn diff_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::files::git_diff(&root)
    })
    .await;
    match res {
        Ok(Ok(d)) => Json(d).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/diff failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not compute diff").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not compute diff").into_response(),
    }
}

#[derive(Deserialize)]
struct GroupsPostReq {
    token: String,
    action: String,
    name: String,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    skills: Option<Vec<String>>,
}

async fn groups_get(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::groups::list(&root)
    })
    .await;
    match res {
        Ok(Ok(groups)) => Json(serde_json::json!({ "groups": groups })).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/groups GET failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not read groups").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not read groups").into_response(),
    }
}

async fn groups_post(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<GroupsPostReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(permit) = CONFIG_SEM.acquire().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "config lock closed").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        match r.action.as_str() {
            "set" => crate::groups::upsert_patch(&root, &r.name, r.folders, r.context, r.skills),
            "remove" => crate::groups::remove(&root, &r.name),
            _ => Err("action must be `set` or `remove`".into()),
        }
    })
    .await;
    match res {
        Ok(Ok(groups)) => {
            let rev = {
                let mut room = app.room.lock().expect("room lock");
                room.cfg.groups = groups.clone();
                room.rev = room.rev.wrapping_add(1);
                room.rev
            };
            let _ = app.tx.send(rev);
            Json(serde_json::json!({ "groups": groups })).into_response()
        }
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not update groups").into_response(),
    }
}

async fn pr_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::pr::status(&root)
    })
    .await;
    match res {
        Ok(Ok(mut st)) => {
            // Keep review bodies out of unauthenticated loopback status JSON; use `trio pr sync-reviews`.
            for r in &mut st.reviews {
                r.body.clear();
            }
            Json(st).into_response()
        }
        Ok(Err(e)) => {
            eprintln!("trio: /api/pr failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect pull request").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect pull request").into_response(),
    }
}

async fn storage_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::storage::inspect(&root)
    })
    .await;
    match res {
        Ok(report) => Json(report).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not inspect storage").into_response(),
    }
}

fn otel_authorized(app: &App, headers: &HeaderMap) -> bool {
    let got = headers
        .get(crate::otel::OTEL_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    !got.is_empty() && got == app.token
}

async fn otel_traces_ingest(
    State(app): State<Arc<App>>,
    req: Request<Body>,
) -> Response {
    if !otel_authorized(&app, req.headers()) {
        return (StatusCode::FORBIDDEN, "invalid or missing x-trio-otel header").into_response();
    }
    let bytes = match axum::body::to_bytes(req.into_body(), crate::otel::MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "payload exceeds 512 KiB").into_response(),
    };
    let payload: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, "invalid JSON").into_response(),
    };
    let mut store = app.otel.lock().expect("otel lock");
    let _ = store.ingest_traces(&payload);
    (StatusCode::OK, Json(serde_json::json!({}))).into_response()
}

async fn otel_metrics_ingest(
    State(app): State<Arc<App>>,
    req: Request<Body>,
) -> Response {
    if !otel_authorized(&app, req.headers()) {
        return (StatusCode::FORBIDDEN, "invalid or missing x-trio-otel header").into_response();
    }
    let bytes = match axum::body::to_bytes(req.into_body(), crate::otel::MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::PAYLOAD_TOO_LARGE, "payload exceeds 512 KiB").into_response(),
    };
    let payload: serde_json::Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return (StatusCode::BAD_REQUEST, "invalid JSON").into_response(),
    };
    let mut store = app.otel.lock().expect("otel lock");
    let _ = store.ingest_metrics(&payload);
    (StatusCode::OK, Json(serde_json::json!({}))).into_response()
}

async fn otel_api(State(app): State<Arc<App>>) -> Response {
    let report = app.otel.lock().expect("otel lock").report();
    let host = app.hosts.first().map(String::as_str).unwrap_or("127.0.0.1:8964");
    let mut v = serde_json::to_value(&report).unwrap_or_else(|_| serde_json::json!({}));
    if let Some(obj) = v.as_object_mut() {
        obj.insert("otlp_endpoint".into(), serde_json::json!(format!("http://{host}")));
        obj.insert("header_name".into(), serde_json::json!(crate::otel::OTEL_HEADER));
    }
    Json(v).into_response()
}

async fn codemap_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        let mut map = crate::codemap::load(&root);
        // Auto-build the codebase graph on first view for any newly opened folder.
        if map.files.is_empty()
            && let Ok((fresh, _)) = crate::codemap::refresh(&root)
        {
            map = fresh;
        }
        crate::codemap::overview(&map, 15)
    })
    .await;
    match res {
        Ok(ov) => Json(ov).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not read codemap").into_response(),
    }
}

async fn profile_api(State(app): State<Arc<App>>) -> Response {
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || crate::profile::load(&root)).await;
    match res {
        Ok(p) => Json(p).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not read profile").into_response(),
    }
}

async fn hygiene_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::hygiene::analyze(&root)
    })
    .await;
    match res {
        Ok(Ok(report)) => Json(report).into_response(),
        Ok(Err(e)) => {
            eprintln!("trio: /api/hygiene failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not analyze hygiene").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not analyze hygiene").into_response(),
    }
}

async fn handoff_api(State(app): State<Arc<App>>) -> Response {
    let Ok(permit) = REPORT_SEM.try_acquire() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "report busy").into_response();
    };
    let root = app.room.lock().expect("room lock").root.clone();
    let res = tokio::task::spawn_blocking(move || {
        let _p = permit;
        crate::profile::handoff(&root)
    })
    .await;
    match res {
        Ok(Ok(snap)) => {
            let markdown = crate::profile::format_handoff_markdown(&snap);
            Json(serde_json::json!({ "handoff": snap, "markdown": markdown })).into_response()
        }
        Ok(Err(e)) => {
            eprintln!("trio: /api/handoff failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, "could not build handoff").into_response()
        }
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "could not build handoff").into_response(),
    }
}

async fn version_api() -> Response {
    Json(serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "update_cmd": "trio update --apply",
    }))
    .into_response()
}

async fn state(State(app): State<Arc<App>>) -> Response {
    let mut room = app.room.lock().expect("room lock");
    // Catch up on demand (the loop may have been asleep). Whatever this tick consumes is
    // broadcast too, so other open pages never miss a change the requester saw first.
    if room.tick() {
        let _ = app.tx.send(room.rev);
    }
    // Every change bumps `rev`, so one serialization serves every client until the next one.
    let mut cache = app.snapshot.lock().expect("snapshot lock");
    let bytes = match &*cache {
        Some((rev, bytes)) if *rev == room.rev => bytes.clone(),
        _ => {
            let bytes = Bytes::from(serde_json::to_vec(&snapshot(&room, &app.token, &app.room_id)).unwrap_or_default());
            *cache = Some((room.rev, bytes.clone()));
            bytes
        }
    };
    ([(header::CONTENT_TYPE, HeaderValue::from_static("application/json"))], bytes).into_response()
}

fn snapshot(room: &Room, token: &str, room_id: &str) -> serde_json::Value {
    let mut v = serde_json::json!({
        "room": room.name(),
        // The native window checks this before showing state or writing, so a stale port that
        // now belongs to another room's server is never taken for this room.
        "room_id": room_id,
        "rev": room.rev,
        "paused": room.cfg.paused,
        "gates": room.gates.iter().map(|(name, g)| serde_json::json!({ "name": name, "agent": g.agent, "item": g.item, "branch": g.branch().unwrap_or_default(), "id": g.id(), "files": g.files, "summary": g.summary })).collect::<Vec<_>>(),
        "holds": room.holds.values().collect::<Vec<_>>(),
        "constraints": room.constraints.values().collect::<Vec<_>>(),
        "hop": room.hop(),
        "budget": room.cfg.hop_budget,
        "attachments": room.cfg.attachments.enabled,
        "attach_max_mb": room.cfg.attachments.max_mb.min(crate::attach::MAX_MB_CAP),
        "me": room.me(),
        "token": token,
        "agents": room.agent_states(),
    });
    let obj = v.as_object_mut().expect("object");
    if let serde_json::Value::Object(chat) = ChatView.snapshot(room) {
        obj.extend(chat);
    }
    let work = crate::work::all(&room.graph, &room.me());
    obj.insert("graph".into(), graph_snapshot(room, &work));
    // Each agent's availability for the island bars and for "held until" on cards.
    let usage: serde_json::Map<String, serde_json::Value> = room
        .agent_names()
        .iter()
        .map(|a| {
            let mut u = serde_json::json!(room.usage(a));
            u["held"] = serde_json::json!(room.held_for(a));
            // Context fill after its latest run, where its harness reports it; absent: unknown.
            if let Some(t) = room.context_of(a) {
                u["context"] = serde_json::json!({
                    "used": t.context, "window": t.window,
                    "cache_read": t.cache_read, "cache_write": t.cache_write,
                    "cache_write_1h": t.cache_write_1h, "cache_write_5m": t.cache_write_5m,
                    "input": t.input, "output": t.output
                });
            }
            (a.to_string(), u)
        })
        .collect();
    obj.insert("usage".into(), serde_json::Value::Object(usage));
    if let Some(c) = room.catchup(&work) {
        obj.insert("catchup".into(), serde_json::json!(c));
    }
    v
}

async fn detail(State(app): State<Arc<App>>, Query(q): Query<HashMap<String, String>>) -> Response {
    let room = app.room.lock().expect("room lock");
    match q.get("id").and_then(|id| room.detail(id)) {
        Some(d) => Json(serde_json::json!({ "detail": d })).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn events(State(app): State<Arc<App>>) -> Sse<impl tokio_stream::Stream<Item = Result<SseEvent, Infallible>>> {
    let rev = app.room.lock().expect("room lock").rev;
    let first = tokio_stream::once(Ok(SseEvent::default().data(rev.to_string())));
    let rest = BroadcastStream::new(app.tx.subscribe()).filter_map(|r| r.ok().map(|rev| Ok(SseEvent::default().data(rev.to_string()))));
    app.wake.notify_one();
    // The keep-alive write is also how a closed page is noticed, which lets the loop sleep again.
    Sse::new(first.chain(rest)).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(5)))
}

fn same_origin(app: &App, headers: &HeaderMap) -> bool {
    let origin = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()).unwrap_or("");
    app.hosts.iter().any(|h| origin == format!("http://{h}"))
}

#[derive(Deserialize)]
struct SayReq {
    token: String,
    text: String,
    #[serde(default)]
    detail: Option<String>,
}

async fn say(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<SayReq>) -> Response {
    if r.token != app.token || !same_origin(&app, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let detail = r.detail.filter(|d| !d.trim().is_empty());
    let result = {
        let room = app.room.lock().expect("room lock");
        room.say(&room.me(), &r.text, detail)
    };
    app.wake.notify_one(); // route the mention now, even if the page closes right after
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

#[derive(Deserialize)]
struct PauseReq {
    token: String,
    paused: bool,
}

/// A change from the window: this page's token, from this page's origin.
fn allowed(app: &App, headers: &HeaderMap, token: &str) -> bool {
    token == app.token && same_origin(app, headers)
}

/// Change the room under its lock, then tell every page and the wake loop.
fn change<T>(app: &App, f: impl FnOnce(&mut Room) -> T) -> T {
    let (out, rev) = {
        let mut room = app.room.lock().expect("room lock");
        let out = f(&mut room);
        (out, room.rev)
    };
    let _ = app.tx.send(rev);
    app.wake.notify_one();
    out
}

async fn pause(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<PauseReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    change(&app, |room| room.set_paused(r.paused));
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
struct AttachQuery {
    name: String,
}

/// At most two files are received at once; each streams to disk in small pieces, so memory stays
/// flat however large or many the files are.
static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

/// Save one attached file into the room; the reply is the line its message carries.
///
/// The body is the file's raw bytes (no base64), the token rides in `X-Trio-Token`, and the name
/// in the query. Nothing of the body is read before the token, origin, setting and declared size
/// are checked; then it streams to disk and stops at the room's limit.
async fn attach(State(app): State<Arc<App>>, headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<AttachQuery>, body: axum::body::Body) -> Response {
    let token = headers.get("x-trio-token").and_then(|v| v.to_str().ok()).unwrap_or_default();
    if !allowed(&app, &headers, token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let (root, cfg) = {
        let room = app.room.lock().expect("room lock");
        (room.root.clone(), room.cfg.attachments.clone())
    };
    let max = cfg.max_bytes();
    let too_big = || (StatusCode::PAYLOAD_TOO_LARGE, format!("{}: over this room's {} MB limit", q.name, cfg.max_mb.min(crate::attach::MAX_MB_CAP))).into_response();
    let declared = headers.get(axum::http::header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > max) {
        return too_big();
    }
    let Ok(_slot) = UPLOADS.acquire().await else { return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    let incoming = {
        let (root, cfg, name) = (root.clone(), cfg.clone(), q.name.clone());
        match tokio::task::spawn_blocking(move || crate::attach::begin(&root, &cfg, &name)).await {
            Ok(Ok(i)) => i,
            Ok(Err(e)) => return (StatusCode::BAD_REQUEST, e).into_response(),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    };
    let path = incoming.path.clone();
    let Ok(dup) = incoming.file.try_clone() else {
        incoming.abandon();
        return (StatusCode::INTERNAL_SERVER_ERROR, "could not write the file").into_response();
    };
    let mut out = tokio::fs::File::from_std(dup);
    let mut stream = body.into_data_stream();
    let mut got: u64 = 0;
    use tokio::io::AsyncWriteExt;
    let failed: Option<Response> = loop {
        match stream.next().await {
            None => break out.flush().await.err().map(|_| (StatusCode::INTERNAL_SERVER_ERROR, "could not write the file").into_response()),
            Some(Err(_)) => break Some((StatusCode::BAD_REQUEST, "the file did not arrive whole").into_response()),
            Some(Ok(chunk)) => {
                got += chunk.len() as u64;
                if got > max {
                    break Some(too_big());
                }
                if out.write_all(&chunk).await.is_err() {
                    break Some((StatusCode::INTERNAL_SERVER_ERROR, "could not write the file").into_response());
                }
            }
        }
    };
    drop(out);
    if let Some(resp) = failed {
        incoming.abandon();
        return resp;
    }
    if declared.is_some_and(|n| n != got) {
        incoming.abandon();
        return (StatusCode::BAD_REQUEST, "the file did not arrive whole").into_response();
    }
    match incoming.finish(&cfg, got).await {
        Ok(s) => Json(serde_json::json!({ "line": s.line(), "path": crate::roomid::display(&s.path), "kind": s.kind })).into_response(),
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            (StatusCode::BAD_REQUEST, e).into_response()
        }
    }
}

#[derive(Deserialize)]
struct AttachmentsReq {
    token: String,
    enabled: bool,
}

/// One change to the setting at a time, start to finish.
static TOGGLE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Turn attachments on or off for this room (written to room.toml).
async fn attachments(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<AttachmentsReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let _one = TOGGLE.lock().await;
    // The file is written off the async threads and without the room lock held.
    let root = app.room.lock().expect("room lock").root.clone();
    let enabled = r.enabled;
    match tokio::task::spawn_blocking(move || crate::attach::set_enabled(&root, enabled)).await {
        Ok(Ok(())) => {
            change(&app, |room| room.attachments_set(enabled));
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(Err(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct ControlReq {
    token: String,
    verb: String,
    item: String,
    #[serde(default)]
    text: Option<String>,
}

/// Steer the work: hold, resume, constrain or clear an item.
async fn control(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<ControlReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match change(&app, |room| room.control(&r.verb, &r.item, r.text.as_deref())) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

#[derive(Deserialize)]
struct GateReq {
    token: String,
    name: String,
    id: String,
    approve: bool,
}

/// Approve (Trio commits it) or reject a supervised agent's changes.
async fn gate(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<GateReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match change(&app, |room| room.decide(&r.name, &r.id, r.approve)) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::CONFLICT, e).into_response(),
    }
}

#[derive(Deserialize)]
struct InterruptReq {
    token: String,
    agent: String,
    #[serde(default)]
    steer: Option<String>,
}

/// Stop a running agent mid-run, optionally posting a corrective steer message.
async fn interrupt(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<InterruptReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match change(&app, |room| room.interrupt(&r.agent, r.steer.as_deref())) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

#[derive(Deserialize)]
struct RewindReq {
    token: String,
    id: String,
    #[serde(default)]
    force: bool,
}

/// Rewind the room to an earlier message, restoring affected worktrees.
async fn rewind(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<RewindReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    match change(&app, |room| room.rewind(&r.id, r.force)) {
        Ok(report) => Json(report).into_response(),
        Err(crate::room::RewindError::Dirty(e)) => (StatusCode::CONFLICT, e).into_response(),
        Err(crate::room::RewindError::Other(e)) => (StatusCode::BAD_REQUEST, e).into_response(),
    }
}

/// The cached model lists, for the roster's model picker. Never starts a CLI to refresh them
/// (`trio models --refresh` does that).
async fn models_list() -> Response {
    let cats: serde_json::Map<String, serde_json::Value> = crate::models::HARNESSES
        .iter()
        .filter_map(|h| crate::models::cached(h).map(|c| (h.to_string(), serde_json::to_value(c).unwrap_or_default())))
        .collect();
    Json(cats).into_response()
}

#[derive(Deserialize)]
struct AgentReq {
    token: String,
    handle: String,
    model: Option<String>,
    effort: Option<String>,
}

/// Change an agent's model and effort from the window: the same change as `trio agent set`,
/// checked against the cached list, kept in room.toml, and said in the chat.
async fn agent_model(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<AgentReq>) -> Response {
    if !allowed(&app, &headers, &r.token) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let root = app.room.lock().expect("room lock").root.clone();
    let handle = r.handle.to_ascii_lowercase();
    let h = handle.clone();
    let res = tokio::task::spawn_blocking(move || crate::switch::set(&root, &h, r.model.as_deref(), r.effort.as_deref(), true)).await;
    let picked = match res {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return (StatusCode::BAD_REQUEST, e).into_response(),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let taken = change(&app, |room| room.agent_changed(&handle, &picked));
    if taken { StatusCode::NO_CONTENT.into_response() } else { (StatusCode::CONFLICT, "saved, but the open room cannot take it: see the chat").into_response() }
}

/// Every room you have, for the project switcher. Replays each room's files off the runtime.
async fn rooms(State(app): State<Arc<App>>) -> Response {
    let root = app.room.lock().expect("room lock").root.clone();
    match tokio::task::spawn_blocking(move || crate::projects::all(&root)).await {
        Ok(list) => Json(list).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct OpenReq {
    token: String,
    path: String,
    /// The browser asks for a URL to go to; the native window lets the room open its own.
    #[serde(default)]
    web: bool,
}

/// Open another of your rooms: only one registered in `~/.trio/rooms.txt`.
async fn open_room(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<OpenReq>) -> Response {
    if r.token != app.token || !same_origin(&app, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(root) = crate::projects::known(&r.path) else {
        return (StatusCode::NOT_FOUND, "not one of your rooms").into_response();
    };
    match tokio::task::spawn_blocking(move || crate::projects::open(&root, r.web)).await {
        Ok(Ok(url)) => Json(serde_json::json!({ "url": url })).into_response(),
        Ok(Err(e)) => (StatusCode::BAD_GATEWAY, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[derive(Deserialize)]
struct SeenReq {
    token: String,
    /// `catchup.upto` of the strip being dismissed.
    #[serde(default)]
    upto: Option<u64>,
}

/// "Dismiss" on the catch-up: move the seen mark to now.
async fn seen(State(app): State<Arc<App>>, headers: HeaderMap, Json(r): Json<SeenReq>) -> Response {
    if r.token != app.token || !same_origin(&app, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let rev = {
        let mut room = app.room.lock().expect("room lock");
        match room.mark_seen_upto(r.upto) {
            Ok(true) => {}
            // Something new arrived after the strip was drawn: keep the mark, show the newer strip.
            Ok(false) => return StatusCode::CONFLICT.into_response(),
            Err(e) => {
                eprintln!("trio: could not save the seen mark: {e}");
                return (StatusCode::INTERNAL_SERVER_ERROR, "could not save the seen mark").into_response();
            }
        }
        room.rev
    };
    let _ = app.tx.send(rev);
    StatusCode::NO_CONTENT.into_response()
}

/// A hook appended to the ledger: tick now so the line is routed and shown even while idle.
/// It changes no state beyond what the loop would read anyway. The custom header forces a CORS
/// preflight, which this server never grants, so a web page cannot send it.
async fn poke(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    let status = poke_status(headers.get("x-trio-poke").map(|v| v.as_bytes()), &app.room_id);
    if status == StatusCode::NO_CONTENT {
        app.wake.notify_one();
    }
    status.into_response()
}

/// "Are you this room's server?" The same answer as a poke, with no tick.
async fn is_room(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    poke_status(headers.get("x-trio-poke").map(|v| v.as_bytes()), &app.room_id).into_response()
}

/// No header: 403 (not a hook). Another room's id: 409, and nothing wakes.
fn poke_status(header: Option<&[u8]>, room_id: &str) -> StatusCode {
    match header {
        None => StatusCode::FORBIDDEN,
        Some(id) if id == room_id.as_bytes() => StatusCode::NO_CONTENT,
        Some(_) => StatusCode::CONFLICT,
    }
}


async fn asset(req: Request<Body>) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    match Assets::get(path).or_else(|| Assets::get("index.html")) {
        Some(file) => {
            let mime = mime_guess::from_path(if Assets::get(path).is_some() { path } else { "index.html" }).first_or_octet_stream();
            ([(header::CONTENT_TYPE, mime.as_ref().to_string())], file.data.into_owned()).into_response()
        }
        None if path == "index.html" => (StatusCode::NOT_FOUND, "This trio was built without its web UI: run `npm ci && npm run build` in web/, then rebuild. The native window (trio-app) does not need it.").into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_poke_must_name_this_room() {
        let id = crate::hook::room_id(std::path::Path::new("Z:/one/refactor"));
        assert_ne!(id, crate::hook::room_id(std::path::Path::new("Z:/two/refactor")));
        assert_eq!(poke_status(None, &id), StatusCode::FORBIDDEN);
        assert_eq!(poke_status(Some(b"1"), &id), StatusCode::CONFLICT);
        assert_eq!(poke_status(Some(id.as_bytes()), &id), StatusCode::NO_CONTENT);
    }

    #[test]
    fn the_exported_state_and_work_use_the_branch_verdict_after_a_late_link() {
        use crate::model::{Body, Event};
        let mut g = crate::graph::Graph::default();
        let derivers = crate::graph::derivers();
        let apply = |g: &mut crate::graph::Graph, id: &str, at: &str, body| {
            g.apply(&Event { id: id.into(), at: at.into(), from: "codex".into(), body }, &derivers);
        };
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("trio-state-link-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut room = Room::open(&root).unwrap();
        apply(&mut g, "changes", "2026-11-23T09:00", Body::Verdict { item: "XF1".into(), outcome: "changes".into() });
        apply(&mut g, "pass", "2026-11-23T10:00", Body::Verdict { item: "claude/x".into(), outcome: "pass".into() });
        let tip = |branch: &str, subject: &str| Body::Commit {
            branch: branch.into(), sha: "a".into(), subject: subject.into(), touches: vec![], merged: false, gone: false,
        };
        apply(&mut g, "link", "2026-11-23T10:00", tip("claude/x", "XF1 work"));
        apply(&mut g, "tie", "2026-11-23T10:00", tip("claude/a", "other work"));
        room.graph = g;
        let snap = snapshot(&room, "t", "r");
        let nodes = snap["graph"]["items"].as_array().unwrap();
        assert_eq!(nodes.iter().map(|n| n["id"].as_str().unwrap()).collect::<Vec<_>>(), ["XF1", "claude/a", "claude/x"]);
        assert_eq!((&nodes[0]["state"], &nodes[0]["work"]["lane"]), (&serde_json::json!("pass"), &serde_json::json!("done")));
        assert_eq!(nodes[1]["state"], "branch");
        assert_eq!(nodes[2]["state"], "pass");
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn seen_post_reports_a_failed_save_without_advancing_the_mark() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("trio-seen-http-{}-{nanos}", std::process::id()));
        let blocked = crate::seen::path(&root);
        std::fs::create_dir_all(&blocked).unwrap();
        let mut room = Room::open(&root).unwrap();
        room.tick();
        let before = room.seen.clone();
        let rev = room.rev;
        let (tx, mut rx) = broadcast::channel(16);
        let app = Arc::new(App { room: Mutex::new(room), token: "t".into(), hosts: vec!["localhost:8964".into()], tx, wake: tokio::sync::Notify::new(), room_id: "r".into(), snapshot: Mutex::new(None), otel: Mutex::new(crate::otel::OtelStore::new()) });
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, HeaderValue::from_static("http://localhost:8964"));
        let response = seen(State(app.clone()), headers.clone(), Json(SeenReq { token: "t".into(), upto: None })).await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        {
            let room = app.room.lock().unwrap();
            assert_eq!((room.seen.clone(), room.rev), (before, rev));
        }
        assert!(rx.try_recv().is_err());
        std::fs::remove_dir(blocked).unwrap();
        let response = seen(State(app), headers, Json(SeenReq { token: "t".into(), upto: None })).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(rx.try_recv().unwrap(), rev + 1);
        let _ = std::fs::remove_dir_all(root);
    }

    async fn body(app: &Arc<App>) -> Bytes {
        axum::body::to_bytes(state(State(app.clone())).await.into_body(), usize::MAX).await.unwrap()
    }

    /// One serialization per revision: unchanged rooms get the cached bytes, a change rebuilds.
    #[tokio::test]
    async fn the_snapshot_is_built_once_per_revision() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("trio-snap-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join(".trio")).unwrap();
        std::fs::write(root.join(".trio").join("room.toml"), "hop_budget = 3\n").unwrap();
        let (tx, _) = broadcast::channel(16);
        let app = Arc::new(App { room: Mutex::new(Room::open(&root).unwrap()), token: "t".into(), hosts: vec![], tx, wake: tokio::sync::Notify::new(), room_id: "r".into(), snapshot: Mutex::new(None), otel: Mutex::new(crate::otel::OtelStore::new()) });
        let a = body(&app).await;
        let b = body(&app).await;
        assert_eq!(a.as_ptr(), b.as_ptr(), "an unchanged room was serialized again");
        app.room.lock().unwrap().set_paused(true);
        let c = body(&app).await;
        let v: serde_json::Value = serde_json::from_slice(&c).unwrap();
        assert_eq!(v["paused"], true, "a change was served from the stale cache");
        let _ = std::fs::remove_dir_all(root);
    }

    /// A change consumed by a /api/state request reaches every other open page too.
    #[tokio::test]
    async fn a_state_request_broadcasts_what_it_consumed() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("trio-state-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join(".trio").join("attached")).unwrap();
        std::fs::write(root.join(".trio").join("room.toml"), "hop_budget = 3\n").unwrap();
        let mut room = Room::open(&root).unwrap();
        room.tick();
        let (tx, mut rx) = broadcast::channel(16);
        let app = Arc::new(App { room: Mutex::new(room), token: "t".into(), hosts: vec![], tx, wake: tokio::sync::Notify::new(), room_id: "r".into(), snapshot: Mutex::new(None), otel: Mutex::new(crate::otel::OtelStore::new()) });
        // A session joins while no ticker runs; the next state request sees it first.
        std::fs::write(root.join(".trio").join("attached").join("claude.json"), r#"{"surface":"claude","session":"s","since":"t"}"#).unwrap();
        let _ = state(State(app.clone())).await.into_response();
        let rev = app.room.lock().unwrap().rev;
        assert_eq!(rx.try_recv().ok(), Some(rev), "the join was not broadcast to other pages");
        let _ = std::fs::remove_dir_all(root);
    }
}
