use crate::sync::LockExt;
use crate::{App, assets, auth, auth::Check, settings, terminal, wifi};
use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{
        ConnectInfo, DefaultBodyLimit, Multipart, Path, Query, Request, State, ws::WebSocketUpgrade,
    },
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{net::SocketAddr, sync::atomic::Ordering, time::Duration};
use tower_http::{
    services::{ServeDir, ServeFile},
    set_header::SetResponseHeaderLayer,
};

type ApiResult<T> = Result<T, (StatusCode, Json<Value>)>;
fn bad(e: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"error":e.to_string()})),
    )
}
fn guard(h: &HeaderMap) -> ApiResult<()> {
    crate::guard(h).map_err(|_| {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"error":"Missing control header"})),
        )
    })
}
fn session_token(h: &HeaderMap) -> Option<String> {
    let raw = h.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == "session").then(|| v.to_owned())
    })
}
fn error(status: StatusCode, message: impl std::fmt::Display) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"error":message.to_string()})))
}
fn locked_out(remaining: Duration) -> (StatusCode, Json<Value>) {
    error(
        StatusCode::TOO_MANY_REQUESTS,
        format!(
            "Too many wrong passwords. Try again in {} minute(s).",
            remaining.as_secs().div_ceil(60)
        ),
    )
}
/// `auth::Store::check`, off the async runtime.
async fn check_password(a: &App, ip: std::net::IpAddr, password: String) -> ApiResult<Check> {
    // Answered straight away, so a locked-out address hammering away doesn't
    // queue up behind the checks (`check` decides again under its lock).
    if let Some(remaining) = a.auth.locked_out(ip) {
        return Ok(Check::LockedOut(remaining));
    }
    let auth = a.auth.clone();
    tokio::task::spawn_blocking(move || auth.check(ip, &password))
        .await
        .map_err(bad)
}
fn session_cookie(token: &str, secure: bool) -> String {
    // `Secure` whenever the TLS listener is on: port 80 then only redirects,
    // and without the flag a browser sends the cookie in clear text with
    // the first plain-HTTP request (a bookmark, a typed address) before it
    // sees that redirect. Not with `--tls-listen ""` (see README): a
    // `Secure` cookie would silently never be sent over plain HTTP.
    let secure = if secure { "; Secure" } else { "" };
    format!("session={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=2592000{secure}")
}
/// Brings the Pi's root/SSH password in line with the control password
/// `password` (see `system_password`), off the async runtime. A failure only
/// goes to the log: the control password works either way, and the next
/// login tries again.
async fn sync_system_password(a: &App, password: String) {
    let auth = a.auth.clone();
    let _ =
        tokio::task::spawn_blocking(move || match crate::system_password::set_root(&password) {
            Ok(()) => {
                if let Err(e) = auth.mark_system_synced(&password) {
                    eprintln!("Could not record the system password as set: {e:#}");
                }
            }
            Err(e) => eprintln!("Could not set the system (SSH) password: {e:#}"),
        })
        .await;
}
/// Gates everything except `/watch.html`, `/api/stream.ts` and the few
/// `/api/auth/*` routes a spectator or a not-yet-logged-in owner can reach —
/// see `router()`. A session cookie is the only thing checked here; the
/// `x-dji-control` header guard on individual handlers below is unrelated
/// (CSRF, not who's allowed in) and stays in place independently.
async fn require_auth(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if a.auth
        .authenticated(session_token(req.headers()).as_deref(), addr.ip())
    {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Not logged in"})),
        )
            .into_response()
    }
}
/// Same as `require_auth`, except a request from loopback is let through
/// regardless of session — see the comment on `/api/status`'s own route
/// registration in `router()` for why this one route needs that.
async fn require_auth_or_loopback(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if addr.ip().is_loopback()
        || a.auth
            .authenticated(session_token(req.headers()).as_deref(), addr.ip())
    {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error":"Not logged in"})),
        )
            .into_response()
    }
}
async fn get_status(State(a): State<App>) -> Json<Value> {
    Json(a.snapshot())
}
#[derive(Deserialize)]
struct Password {
    password: String,
}
async fn auth_status(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    h: HeaderMap,
) -> Json<Value> {
    Json(json!({
        "configured": a.auth.configured(),
        "authenticated": a.auth.authenticated(session_token(&h).as_deref(), addr.ip()),
    }))
}
/// Doubles as first-time setup: with no password configured yet, whatever is
/// submitted here becomes it (the frontend shows this as "Set a password"
/// rather than "Log in" by checking `/api/auth` first).
async fn login(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<std::net::SocketAddr>,
    Json(p): Json<Password>,
) -> ApiResult<Response> {
    let ip = addr.ip();
    if let Some(remaining) = a.auth.locked_out(ip) {
        return Err(locked_out(remaining));
    }
    if a.auth.damaged() {
        return Err(error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The saved password file is damaged, so nobody can log in. See Help, \"Control password\", for how to reset it.",
        ));
    }
    if !a.auth.configured() {
        auth::check_new_password(&p.password).map_err(bad)?;
        let auth = a.auth.clone();
        let password = p.password.clone();
        let created = tokio::task::spawn_blocking(move || auth.set_password_if_unset(&password))
            .await
            .map_err(bad)?
            .map_err(bad)?;
        if created {
            sync_system_password(&a, p.password).await;
            return session_response(&a);
        }
        // Someone else set the first password a moment earlier: this is an
        // ordinary login now.
    }
    let password = p.password.clone();
    match check_password(&a, ip, p.password).await? {
        Check::Right => {}
        Check::Wrong => return Err(error(StatusCode::UNAUTHORIZED, "Wrong password")),
        Check::LockedOut(remaining) => return Err(locked_out(remaining)),
    }
    // Passwords set before the SSH password followed the control password
    // are brought in line the first time the owner logs in after the update.
    if a.auth.needs_system_sync() {
        sync_system_password(&a, password).await;
    }
    session_response(&a)
}
/// A fresh session, as a response that also sets the cookie.
fn session_response(a: &App) -> ApiResult<Response> {
    let token = a.auth.login().map_err(bad)?;
    Ok((
        [(header::SET_COOKIE, session_cookie(&token, a.secure_cookie))],
        Json(json!({"ok":true})),
    )
        .into_response())
}
async fn logout(State(a): State<App>, h: HeaderMap) -> Json<Value> {
    if let Some(token) = session_token(&h) {
        a.auth.logout(&token);
    }
    Json(json!({"ok":true}))
}
#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    new: String,
}
/// The current password is checked under the same lockout as the login page:
/// otherwise anyone holding a session (a phone left unlocked) could guess it
/// here without limit, and the same password opens the terminal.
async fn change_password(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(p): Json<ChangePassword>,
) -> ApiResult<Response> {
    auth::check_new_password(&p.new).map_err(bad)?;
    match check_password(&a, addr.ip(), p.current).await? {
        Check::Right => {}
        Check::Wrong => {
            return Err(error(StatusCode::UNAUTHORIZED, "Current password is wrong"));
        }
        Check::LockedOut(remaining) => return Err(locked_out(remaining)),
    }
    let auth = a.auth.clone();
    let new = p.new.clone();
    tokio::task::spawn_blocking(move || auth.set_password(&new))
        .await
        .map_err(bad)?
        .map_err(bad)?;
    sync_system_password(&a, p.new).await;
    session_response(&a)
}
/// The three resources a spectator needs and nothing else: the page, its
/// player and the stream. They are public on HTTPS anyway; this serves them on
/// plain HTTP too, so a spectator's phone does not meet the browser's
/// "connection is not private" page (the Pi signs its own certificate). The
/// page needs no secure context. Everything else on the HTTP port still
/// redirects to HTTPS (`main.rs::http_router`).
pub fn spectator_router(app: App, web: std::path::PathBuf) -> Router {
    Router::new()
        .route("/api/stream.ts", get(stream_ts))
        .route("/api/watch-status", get(watch_status))
        .route_service("/watch.html", ServeFile::new(web.join("watch.html")))
        .route_service("/mpegts.js", ServeFile::new(web.join("mpegts.js")))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        ))
        .with_state(app)
}
pub fn router(app: App, web: std::path::PathBuf) -> Router {
    let protected = Router::new()
        .route("/api/history", get(history))
        .route("/api/diagnostics", get(|| async { Json(crate::doctor()) }))
        .route(
            "/api/hdmi-connectors",
            get(|| async { Json(crate::hdmi_connector_options()) }),
        )
        .route("/api/tls-cert.crt", get(tls_cert))
        .route("/api/support-bundle", get(support_bundle))
        .route("/api/start", post(crate::start))
        .route("/api/stop", post(crate::stop))
        .route("/api/restart", post(crate::restart))
        .route("/api/system/reboot", post(reboot))
        .route("/api/system/shutdown", post(shutdown))
        .route("/api/system/time", post(set_time))
        .route("/api/hardware/test-beeper", post(test_beeper))
        .route("/api/settings", get(get_settings).post(save_settings))
        .route("/api/diagnosis/summary", get(diagnosis_summary))
        .route("/api/health", get(health))
        .route("/api/recording/replay", post(replay_recording))
        .route("/api/settings/confirm-mode", post(confirm_mode))
        .route("/api/settings/export", get(export_settings))
        .route("/api/settings/import", post(import_settings))
        .route("/api/images", get(images).post(upload))
        .route("/api/images/{id}", get(image_file).delete(remove_image))
        .route("/api/images/{id}/thumbnail", get(image_thumbnail))
        .route("/api/preview.jpg", get(preview))
        .route("/api/wifi", get(get_wifi).post(save_wifi))
        .route("/api/wifi/share", get(share_wifi))
        .route("/api/stream/tv-qr", get(get_tv_qr).post(set_tv_qr))
        .route("/api/panel", get(panel_status))
        .route("/api/panel/restart", post(panel_restart))
        .route("/api/panel/install-browser", post(panel_install))
        .route(
            "/api/wifi/client",
            get(get_wifi_client)
                .post(join_wifi_client)
                .delete(leave_wifi_client),
        )
        .route("/api/wifi/scan", get(scan_wifi))
        .route("/api/usb-videos", get(usb_videos))
        .route("/api/usb-videos/status", get(usb_video_status))
        .route("/api/usb-videos/pause", post(pause_usb_video))
        .route("/api/usb-videos/seek", post(seek_usb_video))
        .route("/api/usb-videos/stop", post(stop_usb_video))
        .route("/api/usb-videos/{id}/play", post(play_usb_video))
        .route("/api/usb-videos/{id}/thumbnail", get(usb_video_thumbnail))
        .route(
            "/api/recording",
            get(recording_status).post(start_recording),
        )
        .route("/api/recording/stop", post(stop_recording))
        .route("/api/recording/save-buffer", post(save_recording_buffer))
        .route(
            "/api/recording/dismiss-warning",
            post(dismiss_recording_warning),
        )
        .route("/api/recordings", get(list_recordings))
        .route(
            "/api/recordings/{name}",
            get(recording_file).delete(remove_recording),
        )
        .route("/api/recordings/{name}/mp4", get(recording_mp4))
        .route("/api/recordings/{name}/play", post(play_recording))
        .route("/api/recordings/{name}/thumbnail", get(recording_thumbnail))
        .route("/api/auth/change-password", post(change_password))
        // A root shell: see terminal.rs for every safeguard. Protected like
        // everything else, and then some — the session cookie alone isn't
        // enough to open one.
        .route("/api/terminal", get(terminal_status))
        .route("/api/terminal/session", post(terminal_session))
        .route("/api/terminal/ws", get(terminal_ws))
        .layer(DefaultBodyLimit::max(assets::MAX_VIDEO_UPLOAD + 65536))
        .merge(crate::update::api::routes())
        // Applied here, before the merge below, so it covers every route
        // above (including the just-merged update routes) but not the
        // public routes merged in next — see `require_auth`.
        .route_layer(middleware::from_fn_with_state(app.clone(), require_auth));
    // A spectator given the `/watch.html` link never logs in: only these,
    // the `/static/*` build assets and the app shell below stay reachable
    // without a session.
    let public = Router::new()
        .route("/api/stream.ts", get(stream_ts))
        .route("/api/watch-status", get(watch_status))
        .route("/api/auth", get(auth_status))
        .route("/api/auth/login", post(login))
        .route("/api/auth/logout", post(logout));
    // `/api/status` also accepts an unauthenticated request, but only from
    // loopback: the update mechanism's own health check
    // (`update/install.rs::healthy`, `curl http://127.0.0.1/api/status`) is
    // a local process on the Pi with no session cookie to send, and
    // unconditionally requiring one here failed that check 100% of the
    // time, rolling every single update back (confirmed in the field,
    // 2026-11-01 — the cost of not having tested the real update path, only
    // hand-deploys that bypass it). A Wi-Fi client's TCP connection can
    // never appear as loopback; only a process already running on the Pi
    // can, so this doesn't reopen read access to spectators or anyone else
    // on the network — just the same read-only status this endpoint always
    // served, to the one caller that was always meant to reach it
    // unauthenticated.
    let status_router = Router::new()
        .route("/api/status", get(get_status))
        .route_layer(middleware::from_fn_with_state(
            app.clone(),
            require_auth_or_loopback,
        ));
    protected
        .merge(public)
        .merge(status_router)
        // `/static/*` filenames are content-hashed by the build, so they
        // never change under a given URL and can be cached indefinitely;
        // everything else (chiefly index.html) must always be revalidated,
        // or a browser that cached it before a deploy never notices the new
        // build exists and keeps running stale JS indefinitely.
        .nest_service(
            "/static",
            Router::new()
                .fallback_service(ServeDir::new(web.join("static")))
                .layer(SetResponseHeaderLayer::overriding(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                )),
        )
        .fallback_service(Router::new().fallback_service(ServeDir::new(web)).layer(
            SetResponseHeaderLayer::overriding(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache"),
            ),
        ))
        .with_state(app)
}
async fn reboot(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    power_action(a, h, "reboot").await
}
async fn shutdown(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    power_action(a, h, "poweroff").await
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClockChange {
    unix_ms: u64,
    timezone: Option<String>,
}
async fn set_time(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<ClockChange>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let worker = a.clone();
    tokio::task::spawn_blocking(move || {
        let a = worker;
        let _lock = a.operations.lock_ok();
        crate::update::api::ensure_idle()?;
        crate::clock::apply(c.unix_ms, c.timezone.as_deref())
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    a.time_synced.store(true, Ordering::Relaxed);
    crate::clock::mark_synced();
    let clock = crate::clock::now();
    Ok(Json(json!({
        "saved": true,
        "time_unix_ms": clock.as_ref().map(|t| t.unix_ms),
        "time": clock.as_ref().map(|t| t.display()),
        "timezone": clock.as_ref().map(|t| t.tz.clone()),
    })))
}
/// The operations lock for a handler that runs on the async runtime itself:
/// never waits for it (an upload can hold it for minutes, and a waiting
/// handler would park one of the few runtime threads), answers "busy" instead.
fn try_operations(a: &App) -> ApiResult<std::sync::MutexGuard<'_, ()>> {
    match a.operations.try_lock() {
        Ok(guard) => Ok(guard),
        Err(std::sync::TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => Err(error(
            StatusCode::CONFLICT,
            "Another operation (an upload or an update) is still running. Try again in a moment.",
        )),
    }
}
async fn power_action(a: App, h: HeaderMap, verb: &'static str) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let _operations = try_operations(&a)?;
    crate::update::api::ensure_power_allowed().map_err(bad)?;
    // Return before the connection this response travels over goes down.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let _ = tokio::process::Command::new("systemctl")
            .arg(verb)
            .status()
            .await;
    });
    Ok(Json(json!({"accepted":true})))
}
async fn test_beeper(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    if a.settings.get().beeper_pin.is_none() {
        return Err(bad("Enable the beeper and set its GPIO pin first"));
    }
    a.beeper_test.store(true, Ordering::Relaxed);
    Ok(Json(json!({"accepted":true})))
}
async fn get_settings(State(a): State<App>) -> Json<settings::Settings> {
    Json(a.settings.get())
}
async fn save_settings(
    State(a): State<App>,
    h: HeaderMap,
    Json(s): Json<settings::Settings>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    // Only re-validate when the mode is actually changing, and only while a
    // display currently supplies a mode list. Otherwise saving an unrelated
    // setting (a GPIO pin, the preview toggle, ...) would fail as soon as the
    // display advertising the already-saved mode isn't attached any more.
    if s.hdmi_mode != a.settings.get().hdmi_mode && s.hdmi_mode != "auto" {
        let status = a.snapshot();
        if let Some(modes) = status["hdmi_modes"].as_array()
            && !modes.is_empty()
            && !modes.iter().any(|v| v.as_str() == Some(&s.hdmi_mode))
        {
            return Err(bad(
                "This HDMI mode is not advertised by the connected display",
            ));
        }
    }
    let previous_mode = a.settings.get().hdmi_mode;
    let new_mode = s.hdmi_mode.clone();
    apply_settings(a.clone(), s).await?;
    note_mode_change(&a, &previous_mode, &new_mode);
    Ok(Json(json!({"saved":true})))
}
/// How long a just-applied 4K60 mode waits for "keep it" before the Pi goes
/// back by itself. The console counts 15 s; this is the backstop for a page
/// that was closed or reloaded meanwhile.
const MODE_CONFIRM_BACKSTOP: Duration = Duration::from_secs(20);
/// A new HDMI mode cancels a revert that was waiting; a new 4K60 mode starts
/// one, to the mode it replaced.
fn note_mode_change(a: &App, previous: &str, new: &str) {
    if previous == new {
        return;
    }
    *a.mode_revert.lock_ok() = None;
    if !settings::is_4k60(new) {
        return;
    }
    let token = a.mode_changes.fetch_add(1, Ordering::Relaxed) + 1;
    *a.mode_revert.lock_ok() = Some((token, previous.to_owned()));
    let app = a.clone();
    let new = new.to_owned();
    tokio::spawn(async move {
        tokio::time::sleep(MODE_CONFIRM_BACKSTOP).await;
        let back = {
            let mut pending = app.mode_revert.lock_ok();
            pending.take_if(|(t, _)| *t == token).map(|(_, m)| m)
        };
        if let Some(previous) = back {
            eprintln!("HDMI mode {new} was not confirmed: back to {previous}");
            let mut s = app.settings.get();
            s.hdmi_mode = previous;
            let _ = apply_settings(app, s).await;
        }
    });
}
/// "Keep it": the 4K60 mode that was just applied stays.
async fn confirm_mode(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let was_waiting = a.mode_revert.lock_ok().take().is_some();
    Ok(Json(json!({"confirmed": was_waiting})))
}
/// Saves `s` (not while an update runs) and does what a changed setting needs
/// besides: the Wi-Fi client profile follows `wifi_always_ap`, the receiver
/// restarts for a new goggles type.
async fn apply_settings(a: App, s: settings::Settings) -> ApiResult<()> {
    let always_ap_changed = s.wifi_always_ap != a.settings.get().wifi_always_ap;
    let always_ap = s.wifi_always_ap;
    let goggles_changed = s.goggles != a.settings.get().goggles;
    tokio::task::spawn_blocking(move || {
        let _lock = a.operations.lock_ok();
        crate::update::api::ensure_idle()?;
        let result = a.settings.save(s);
        // Keeps a client profile saved from an earlier join in sync with a
        // toggle flipped afterwards; a no-op if none has been created yet.
        if result.is_ok() && always_ap_changed {
            wifi::set_client_autoconnect(always_ap);
        }
        // The receiver reads the goggles type when it starts: restart it, so
        // the goggles connect again with the new choice.
        if result.is_ok() && goggles_changed {
            a.restart.fetch_add(1, Ordering::Relaxed);
        }
        result
    })
    .await
    .map_err(bad)?
    .map_err(bad)
}
/// The health rows of the System tab (power, heat, card space and errors,
/// clock, tools). A few quick commands, so off the async runtime.
async fn health(State(a): State<App>) -> ApiResult<Json<Value>> {
    let status = a.snapshot();
    let rows = tokio::task::spawn_blocking(move || crate::health::collect(&status))
        .await
        .map_err(bad)?;
    Ok(Json(rows))
}
/// What happened to the receiver in the last 30 days, counted from the log
/// (for the goggles test): pictures started and lost, time to the first
/// picture, USB and HDMI drop-outs, power problems.
async fn diagnosis_summary() -> ApiResult<Json<Value>> {
    let value = tokio::task::spawn_blocking(crate::diagnosis::from_journal)
        .await
        .map_err(bad)?;
    Ok(Json(value))
}
/// The settings as a file, to keep before flashing a new image or to put on
/// another Pi. No secrets in it: the password is in its own file, the Wi-Fi
/// key in NetworkManager.
async fn export_settings(State(a): State<App>) -> Response {
    match serde_json::to_vec_pretty(&a.settings.get()) {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/json"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"ungoggled-settings.json\"",
                ),
                (header::CACHE_CONTROL, "no-store"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
/// Takes a settings file (an export, or one from an older release) through
/// the same tolerant reading as an update does: what does not fit comes back
/// as a warning and the default is used for it.
async fn import_settings(
    State(a): State<App>,
    h: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let images = a.settings.dir.join("images");
    let (mut s, mut warnings) =
        tokio::task::spawn_blocking(move || settings::parse_import(&body, &images))
            .await
            .map_err(bad)?
            .map_err(bad)?;
    // A mode the connected display does not offer is as unwelcome here as in
    // a normal save.
    if s.hdmi_mode != "auto"
        && let Some(modes) = a.snapshot()["hdmi_modes"].as_array()
        && !modes.is_empty()
        && !modes.iter().any(|v| v.as_str() == Some(&s.hdmi_mode))
    {
        warnings.push(format!(
            "hdmi_mode: {} is not offered by the connected display; automatic used",
            s.hdmi_mode
        ));
        s.hdmi_mode = "auto".into();
    }
    apply_settings(a, s).await?;
    Ok(Json(json!({"imported":true,"warnings":warnings})))
}
#[derive(Deserialize)]
struct HistoryQuery {
    since: Option<f64>,
}
async fn history(State(a): State<App>, Query(q): Query<HistoryQuery>) -> Json<Value> {
    Json(a.history.lock_ok().snapshot(q.since))
}
async fn images(State(a): State<App>) -> ApiResult<Json<Value>> {
    let dir = a.settings.dir.join("images");
    tokio::task::spawn_blocking(move || {
        Json(json!({"images":assets::list(&dir),"limits":assets::limits(&dir)}))
    })
    .await
    .map_err(bad)
}
/// A small JPEG for the idle-screen list, made on first request if the
/// upload didn't already leave one (see `assets::thumbnail`).
async fn image_thumbnail(State(a): State<App>, Path(id): Path<String>) -> Response {
    let dir = a.settings.dir.join("images");
    let thumb = tokio::task::spawn_blocking(move || {
        assets::thumbnail(&dir, &id).and_then(|p| std::fs::read(p).ok())
    })
    .await;
    match thumb {
        Ok(Some(bytes)) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                // Ids are never reused for different content, and the
                // built-in posters only change with an update.
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn upload(
    State(a): State<App>,
    h: HeaderMap,
    mut multipart: Multipart,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let field = multipart
        .next_field()
        .await
        .map_err(bad)?
        .ok_or_else(|| bad("Select an image or video"))?;
    let name = field.file_name().map(str::to_owned);
    let bytes = field.bytes().await.map_err(bad)?;
    let result = tokio::task::spawn_blocking(move || {
        let _lock = a.operations.lock_ok();
        crate::update::api::ensure_idle()?;
        assets::upload(&a.settings.dir.join("images"), &bytes, name.as_deref())
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    Ok(Json(result))
}
/// Lets a device trust the self-signed TLS certificate as a CA (Android:
/// Settings → Security → Encryption & credentials → Install a certificate),
/// which turns the one-time "connection isn't private" warning into a
/// properly trusted connection and unlocks Chrome's real "Install app"
/// prompt instead of just a home-screen shortcut. The certificate itself
/// isn't sensitive — it has no matching private key exposure, it's exactly
/// what every visiting browser already receives during the TLS handshake.
/// A downloadable diagnostics bundle for reporting a problem — gathers
/// recent logs, update history, hardware diagnostics and the current
/// settings/status into one `.tar.gz`, so it can be pulled even from a
/// phone and shared without SSH access.
async fn support_bundle(State(a): State<App>) -> Response {
    let settings = serde_json::to_value(a.settings.get()).unwrap_or_default();
    let status = a.snapshot();
    match tokio::task::spawn_blocking(move || crate::support::build(&settings, &status)).await {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "application/gzip"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"ungoggled-diagnostics.tar.gz\"",
                ),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
async fn tls_cert(State(a): State<App>) -> Response {
    match tokio::fs::read(a.settings.dir.join("tls-cert.pem")).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, "application/x-x509-ca-cert"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=\"ungoggled-ca.crt\"",
                ),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn image_file(State(a): State<App>, Path(id): Path<String>) -> Response {
    if !settings::valid_id(&id) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let kind = if assets::is_video_id(&id) {
        "video/h264"
    } else {
        "image/png"
    };
    match tokio::task::spawn_blocking(move || std::fs::read(a.settings.dir.join("images").join(id)))
        .await
    {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, kind),
                (header::CACHE_CONTROL, "private, max-age=3600"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn remove_image(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    if !settings::valid_id(&id) {
        return Err(bad("Invalid image"));
    }
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let _lock = a.operations.lock_ok();
        crate::update::api::ensure_idle()?;
        if a.settings.get().fallback_image.as_deref() == Some(&id) {
            anyhow::bail!("Pick another idle screen before deleting this one");
        }
        assets::remove(&a.settings.dir.join("images"), &id)?;
        Ok(())
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    Ok(Json(json!({"deleted":true})))
}
async fn preview(State(a): State<App>) -> Response {
    let frame = a.preview.lock_ok();
    if let Some((time, bytes)) = &*frame
        && time.elapsed() < Duration::from_secs(2)
    {
        return (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            Bytes::copy_from_slice(bytes),
        )
            .into_response();
    }
    (
        StatusCode::NO_CONTENT,
        [(header::CACHE_CONTROL, "no-store")],
    )
        .into_response()
}
async fn usb_videos(State(a): State<App>) -> ApiResult<Json<Value>> {
    let videos = tokio::task::spawn_blocking(move || a.storage.list_videos())
        .await
        .map_err(bad)?;
    Ok(Json(json!({"videos":videos})))
}
async fn usb_video_thumbnail(State(a): State<App>, Path(id): Path<String>) -> Response {
    let Some(path) = a.storage.thumbnail(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn play_usb_video(
    State(a): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let path = a
        .storage
        .resolve(&id)
        .ok_or_else(|| bad("Unknown video; rescan the USB drive"))?;
    let already_loaded = a.usb_playback.lock_ok().as_deref() == Some(path.as_path());
    if already_loaded {
        // mpv stays running (and idle) after reaching EOF by design, so this
        // same path is indistinguishable from "nothing changed" to the
        // player-spawn loop, which only reacts to a *change* — replaying a
        // just-finished (or still-playing) clip needs telling the already-
        // running mpv directly instead.
        let socket = a.usb_mpv_socket.clone();
        let target = path.to_string_lossy().into_owned();
        tokio::task::spawn_blocking(move || {
            crate::video::mpv_command(&socket, json!(["loadfile", target]))
        })
        .await
        .map_err(bad)?
        .map_err(bad)?;
    } else {
        *a.usb_playback.lock_ok() = Some(path);
    }
    Ok(Json(json!({"accepted":true})))
}
async fn stop_usb_video(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    *a.usb_playback.lock_ok() = None;
    Ok(Json(json!({"accepted":true})))
}
/// Position and duration come from mpv's IPC socket, so they are only asked
/// for while something is actually playing; otherwise this is a cheap check
/// of the requested-playback path with no process to talk to.
async fn usb_video_status(State(a): State<App>) -> Json<Value> {
    let drives = a.storage.drives();
    let scan = a
        .storage
        .scan_progress()
        .map(|(done, total)| json!({"done":done,"total":total}));
    let playing = a.usb_playback.lock_ok().clone();
    let Some(playing) = playing else {
        return Json(json!({"playing":false,"drives":drives,"scan":scan}));
    };
    let name = playing
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    // mpv cannot seek in a raw recording (it falls idle, the clip ends).
    let seekable = crate::recording::raw_fps(&playing).is_none();
    let socket = a.usb_mpv_socket.clone();
    let (paused, position, duration) = tokio::task::spawn_blocking(move || {
        let get = |prop: &str| {
            crate::video::mpv_command(&socket, json!(["get_property", prop]))
                .ok()
                .and_then(|r| r.get("data").cloned())
        };
        (
            get("pause").and_then(|v| v.as_bool()),
            get("time-pos").and_then(|v| v.as_f64()),
            // A raw recording has none for mpv: counted from the file.
            get("duration")
                .and_then(|v| v.as_f64())
                .or_else(|| crate::recording::raw_duration(&playing)),
        )
    })
    .await
    .unwrap_or_default();
    Json(
        json!({"playing":true,"name":name,"paused":paused,"position":position,"duration":duration,"seekable":seekable,"drives":drives,"scan":scan}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TvQrChange {
    mode: crate::tv_qr::Mode,
}
/// The spectator QR codes on the TV: how they are shown, whether there is a
/// screen to show them on, and what the picture will say (a Wi-Fi to join,
/// an address at all).
async fn tv_qr_state(a: &App) -> Json<Value> {
    let spec = a.tv_qr_spec().await;
    let screen = matches!(
        a.status.lock_ok()["hdmi"].as_str(),
        Some("fallback" | "starting" | "playing")
    );
    let mode = *a.tv_qr.lock_ok();
    Json(json!({
        "mode": mode,
        "available": screen,
        "wifi": spec.as_ref().is_some_and(|s| s.wifi.is_some()),
        "address": spec.is_some(),
    }))
}
async fn get_tv_qr(State(a): State<App>) -> Json<Value> {
    tv_qr_state(&a).await
}
async fn set_tv_qr(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<TvQrChange>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    *a.tv_qr.lock_ok() = c.mode;
    a.refresh_tv_qr().await;
    Ok(tv_qr_state(&a).await)
}
/// The touch panel on the DSI port (`panel/`): what it shows and why, the
/// browser, the touch controller. The switch itself is the `panel_enabled`
/// setting.
async fn panel_status(State(a): State<App>) -> ApiResult<Json<Value>> {
    let panel = a.panel.clone();
    tokio::task::spawn_blocking(move || Json(panel.status()))
        .await
        .map_err(bad)
}
async fn panel_restart(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    a.panel.restart();
    Ok(Json(json!({"accepted":true})))
}
/// Installs Chromium with apt (needs internet; the Pi has it only when it
/// joined a Wi-Fi). Not while an update installs.
async fn panel_install(h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    crate::update::api::ensure_idle().map_err(|e| error(StatusCode::CONFLICT, e))?;
    tokio::task::spawn_blocking(crate::panel::install_browser)
        .await
        .map_err(bad)?
        .map_err(|e| error(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({"accepted":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PauseChange {
    paused: bool,
}
async fn pause_usb_video(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<PauseChange>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let socket = a.usb_mpv_socket.clone();
    tokio::task::spawn_blocking(move || {
        crate::video::mpv_command(&socket, json!(["set_property", "pause", c.paused]))
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    Ok(Json(json!({"accepted":true})))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SeekChange {
    position: f64,
}
async fn seek_usb_video(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<SeekChange>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    if !c.position.is_finite() || c.position < 0.0 {
        return Err(bad("Invalid position"));
    }
    let raw = a
        .usb_playback
        .lock_ok()
        .as_deref()
        .is_some_and(|p| crate::recording::raw_fps(p).is_some());
    if raw {
        return Err(bad("A raw recording cannot be skipped through"));
    }
    let socket = a.usb_mpv_socket.clone();
    tokio::task::spawn_blocking(move || {
        // mpv's IPC command array rejects a combined "absolute+exact" flag
        // string; plain "absolute" is exact by default for absolute seeks.
        crate::video::mpv_command(&socket, json!(["seek", c.position, "absolute"]))
    })
    .await
    .map_err(bad)?
    .map_err(bad)?;
    Ok(Json(json!({"accepted":true})))
}
pub(crate) fn recordings_dir(a: &App) -> std::path::PathBuf {
    if a.settings.get().record_to_usb
        && let Some(mountpoint) = a.storage.recording_mountpoint()
    {
        return mountpoint.join("ungoggled-recordings");
    }
    a.settings.dir.join("recordings")
}
/// The last storage summary and when it was made, so the many panels that
/// poll the recording status do not each touch the disk.
static STORAGE_CACHE: std::sync::Mutex<Option<(std::time::Instant, std::path::PathBuf, Value)>> =
    std::sync::Mutex::new(None);
/// Set while a probe of the recordings directory runs.
static STORAGE_PROBE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct ProbeDone;
impl Drop for ProbeDone {
    fn drop(&mut self) {
        STORAGE_PROBE.store(false, Ordering::Release);
    }
}
/// Room left, recordings' size and the rules that make room (`null` when it
/// cannot be said). `statvfs` and a directory listing on a USB drive that has
/// hung would wait forever: only one probe runs at a time, the answer waits at
/// most two seconds, and a recent result is reused for a few seconds.
async fn storage_summary(dir: std::path::PathBuf, on_usb: bool) -> Value {
    const FRESH: Duration = Duration::from_secs(4);
    let cached = STORAGE_CACHE.lock_ok().clone();
    if let Some((at, cached_dir, value)) = &cached
        && cached_dir == &dir
        && at.elapsed() < FRESH
    {
        return value.clone();
    }
    // A probe is still running (a slow or hung drive): the old answer will do,
    // if it is about the same directory.
    let stale = || {
        cached
            .as_ref()
            .filter(|(_, d, _)| d == &dir)
            .map_or(Value::Null, |(_, _, v)| v.clone())
    };
    if STORAGE_PROBE.swap(true, Ordering::AcqRel) {
        return stale();
    }
    let probe_dir = dir.clone();
    let job = tokio::task::spawn_blocking(move || {
        let _done = ProbeDone;
        crate::recording::storage_info(&probe_dir, on_usb)
    });
    match tokio::time::timeout(Duration::from_secs(2), job).await {
        Ok(Ok(value)) => {
            *STORAGE_CACHE.lock_ok() = Some((std::time::Instant::now(), dir, value.clone()));
            value
        }
        _ => stale(),
    }
}
async fn recording_status(State(a): State<App>) -> Json<Value> {
    let mut status = a.recording.status();
    let dir = recordings_dir(&a);
    let on_usb = dir != a.settings.dir.join("recordings");
    status["storage"] = storage_summary(dir, on_usb).await;
    Json(status)
}
/// Saves the last ~30 seconds and shows them on the screen (the "Replay on
/// TV" button; the same as a GPIO button set to replay).
async fn replay_recording(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let message = tokio::task::spawn_blocking(move || a.replay_last())
        .await
        .map_err(bad)?
        .map_err(bad)?;
    Ok(Json(json!({"accepted":true,"message":message})))
}
async fn start_recording(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let dir = recordings_dir(&a);
    let result = tokio::task::spawn_blocking(move || a.recording.start(&dir))
        .await
        .map_err(bad)?
        .map_err(bad)?;
    *a.disk_warning.lock_ok() = None;
    Ok(Json(result))
}
async fn stop_recording(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    Ok(Json(
        a.recording.stop().unwrap_or(json!({"recording":false})),
    ))
}
async fn dismiss_recording_warning(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    *a.disk_warning.lock_ok() = None;
    Ok(Json(json!({"accepted":true})))
}
async fn save_recording_buffer(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let dir = recordings_dir(&a);
    let result = tokio::task::spawn_blocking(move || a.recording.save_buffer(&dir))
        .await
        .map_err(bad)?
        .map_err(bad)?;
    Ok(Json(result))
}
async fn list_recordings(State(a): State<App>) -> Json<Value> {
    let dir = recordings_dir(&a);
    let recordings = tokio::task::spawn_blocking(move || a.recording.list(&dir))
        .await
        .unwrap_or_default();
    Json(json!({"recordings":recordings}))
}
async fn recording_thumbnail(State(a): State<App>, Path(name): Path<String>) -> Response {
    let Some(path) = a.recording.thumbnail(&name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match tokio::task::spawn_blocking(move || std::fs::read(path)).await {
        Ok(Ok(bytes)) => (
            [
                (header::CONTENT_TYPE, "image/jpeg"),
                (header::CACHE_CONTROL, "private, max-age=86400"),
            ],
            bytes,
        )
            .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
async fn recording_file(State(a): State<App>, Path(name): Path<String>, req: Request) -> Response {
    if !crate::recording::valid_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = recordings_dir(&a).join(&name);
    // A regular file only: a link on a drive must not turn a download into a
    // way to read some other file of the Pi.
    match tokio::fs::symlink_metadata(&path).await {
        Ok(meta) if meta.is_file() => {}
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    // Streamed from disk in chunks (a flight is often several GiB, far more
    // than the Pi has memory for), and with `Range` support so a download
    // that breaks on a weak Wi-Fi link can continue where it stopped.
    let Ok(served) = ServeFile::new(&path).try_call(req).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = served.into_response();
    if response.status().is_success() {
        let headers = response.headers_mut();
        let kind = if name.ends_with(".mp4") {
            "video/mp4"
        } else {
            "video/h264"
        };
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=3600"),
        );
        if let Ok(disposition) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
        {
            headers.insert(header::CONTENT_DISPOSITION, disposition);
        }
    }
    response
}
/// One MP4 conversion at a time: it copies a recording that may be
/// gigabytes, and a Pi has one SD card.
static MP4_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct Mp4Done;
impl Drop for Mp4Done {
    fn drop(&mut self) {
        MP4_BUSY.store(false, Ordering::Release);
    }
}
/// The recording as an MP4 (no re-encoding), which a phone can play and share.
/// Recordings are saved as MP4; this makes one of a raw `.h264` (cut short by a
/// power loss, or from before 0.3.54) for the download and never keeps it.
async fn recording_mp4(State(a): State<App>, Path(name): Path<String>) -> Response {
    if !crate::recording::valid_name(&name) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let dir = recordings_dir(&a);
    match tokio::fs::symlink_metadata(dir.join(&name)).await {
        Ok(meta) if meta.is_file() => {}
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    if MP4_BUSY.swap(true, Ordering::AcqRel) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error":"Another MP4 is being made; try again in a moment"})),
        )
            .into_response();
    }
    let made = tokio::task::spawn_blocking(move || {
        let _done = Mp4Done;
        crate::recording::to_mp4(&dir, &name)
    })
    .await;
    let (file, download_name) = match made {
        Ok(Ok(made)) => made,
        Ok(Err(e)) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error":e.to_string()})),
            )
                .into_response();
        }
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let length = file.metadata().map_or(0, |m| m.len());
    // Read in chunks by a task of its own, so a long download never holds a
    // whole recording in memory.
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
    tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut file = tokio::fs::File::from_std(file);
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            match file.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(Ok(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    break;
                }
            }
        }
    });
    let mut response = Response::new(Body::from_stream(
        tokio_stream::wrappers::ReceiverStream::new(rx),
    ));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(len) = HeaderValue::from_str(&length.to_string()) {
        headers.insert(header::CONTENT_LENGTH, len);
    }
    if let Ok(disposition) =
        HeaderValue::from_str(&format!("attachment; filename=\"{download_name}\""))
    {
        headers.insert(header::CONTENT_DISPOSITION, disposition);
    }
    response
}
async fn remove_recording(
    State(a): State<App>,
    h: HeaderMap,
    Path(name): Path<String>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    let dir = recordings_dir(&a);
    tokio::task::spawn_blocking(move || crate::recording::remove(&dir, &name))
        .await
        .map_err(bad)?
        .map_err(bad)?;
    Ok(Json(json!({"deleted":true})))
}
async fn play_recording(
    State(a): State<App>,
    h: HeaderMap,
    Path(name): Path<String>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    if !crate::recording::valid_name(&name) {
        return Err(bad("Invalid recording"));
    }
    let path = recordings_dir(&a).join(&name);
    if !path.is_file() {
        return Err(bad("Unknown recording"));
    }
    *a.usb_playback.lock_ok() = Some(path);
    Ok(Json(json!({"accepted":true})))
}
async fn get_wifi(State(a): State<App>) -> ApiResult<Json<Value>> {
    let mut s = tokio::task::spawn_blocking(wifi::status)
        .await
        .map_err(bad)?;
    s["applying"] = json!(a.wifi_busy.load(Ordering::Relaxed));
    s["error"] = json!(a.wifi_error.lock_ok().clone());
    Ok(Json(s))
}
/// The access point's SSID and password, for the spectator share sheet's
/// Wi-Fi QR code. Its own route rather than a field of `/api/wifi`, which the
/// Settings tab polls every few seconds: the password only crosses the
/// network when someone actually opens the share sheet.
async fn share_wifi() -> ApiResult<Response> {
    let share = tokio::task::spawn_blocking(wifi::share)
        .await
        .map_err(bad)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(share)).into_response())
}
async fn save_wifi(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<wifi::Change>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    wifi::validate(&c).map_err(bad)?;
    {
        // Only the check and the claim need the lock; the work itself is
        // guarded by `wifi_busy`, which updates and other changes look at.
        let _operations = try_operations(&a)?;
        crate::update::api::ensure_idle().map_err(bad)?;
        if a.wifi_busy.swap(true, Ordering::SeqCst) {
            return Err(bad("Wi-Fi change already in progress"));
        }
    }
    *a.wifi_error.lock_ok() = None;
    // Return before restarting the AP that carries this HTTP connection.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let result = tokio::task::spawn_blocking(move || wifi::apply(c)).await;
        if let Err(e) = result
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            *a.wifi_error.lock_ok() = Some(e);
        }
        a.wifi_busy.store(false, Ordering::Relaxed);
    });
    Ok(Json(
        json!({"accepted":true,"message":"Wi-Fi changes in two seconds. Reconnect using the new credentials."}),
    ))
}
async fn scan_wifi(State(a): State<App>) -> ApiResult<Json<Value>> {
    // Shares wifi_busy with join/leave so a scan (nmcli itself) never runs
    // concurrently with those against the same radio.
    if a.wifi_busy.swap(true, Ordering::SeqCst) {
        return Err(bad("Wi-Fi change already in progress"));
    }
    // The flag is cleared inside the blocking task, which always runs to the
    // end: if the browser gives up and this handler is dropped at the
    // `.await`, clearing it after the await would never happen and every later
    // Wi-Fi change would be refused until the service restarts.
    let busy = a.wifi_busy.clone();
    let result = tokio::task::spawn_blocking(move || {
        let scanned = wifi::scan();
        busy.store(false, Ordering::SeqCst);
        scanned
    })
    .await;
    result.map_err(bad)?.map(Json).map_err(bad)
}
async fn get_wifi_client(State(a): State<App>) -> ApiResult<Json<Value>> {
    // `nmcli` can take many seconds when NetworkManager is slow, and the
    // Settings tab polls this: never on a runtime thread.
    let mut s = tokio::task::spawn_blocking(wifi::client_status)
        .await
        .map_err(bad)?;
    s["applying"] = json!(a.wifi_busy.load(Ordering::Relaxed));
    s["error"] = json!(a.wifi_error.lock_ok().clone());
    Ok(Json(s))
}
async fn join_wifi_client(
    State(a): State<App>,
    h: HeaderMap,
    Json(c): Json<wifi::JoinRequest>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    wifi::validate_join(&c).map_err(bad)?;
    {
        // Only the check and the claim need the lock; the work itself is
        // guarded by `wifi_busy`, which updates and other changes look at.
        let _operations = try_operations(&a)?;
        crate::update::api::ensure_idle().map_err(bad)?;
        if a.wifi_busy.swap(true, Ordering::SeqCst) {
            return Err(bad("Wi-Fi change already in progress"));
        }
    }
    *a.wifi_error.lock_ok() = None;
    let always_ap = a.settings.get().wifi_always_ap;
    // Return before switching away from the AP that carries this HTTP connection.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let result = tokio::task::spawn_blocking(move || wifi::join(&c, always_ap)).await;
        if let Err(e) = result
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            *a.wifi_error.lock_ok() = Some(e);
        }
        a.wifi_busy.store(false, Ordering::Relaxed);
    });
    Ok(Json(
        json!({"accepted":true,"message":"Joining the network in two seconds. Reconnect from a device on that network."}),
    ))
}
async fn leave_wifi_client(State(a): State<App>, h: HeaderMap) -> ApiResult<Json<Value>> {
    guard(&h)?;
    {
        // Only the check and the claim need the lock; the work itself is
        // guarded by `wifi_busy`, which updates and other changes look at.
        let _operations = try_operations(&a)?;
        crate::update::api::ensure_idle().map_err(bad)?;
        if a.wifi_busy.swap(true, Ordering::SeqCst) {
            return Err(bad("Wi-Fi change already in progress"));
        }
    }
    *a.wifi_error.lock_ok() = None;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let result = tokio::task::spawn_blocking(wifi::leave_client).await;
        if let Err(e) = result
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
        {
            *a.wifi_error.lock_ok() = Some(e);
        }
        a.wifi_busy.store(false, Ordering::Relaxed);
    });
    Ok(Json(
        json!({"accepted":true,"message":"Returning to the access point in two seconds."}),
    ))
}
// ---------------------------------------------------------------------------
// Terminal: a root shell in the browser. Every safeguard is listed at the top
// of terminal.rs; the ones that need the request live here.
// ---------------------------------------------------------------------------
async fn terminal_status(State(a): State<App>) -> Json<Value> {
    let limits = terminal::Limits::from_env();
    Json(json!({
        "enabled": a.settings.get().terminal_enabled,
        "active": a.terminals.active(),
        "idle_seconds": limits.idle.as_secs(),
        "max_seconds": limits.max.as_secs(),
    }))
}
fn terminal_off() -> (StatusCode, Json<Value>) {
    error(
        StatusCode::FORBIDDEN,
        "The terminal is turned off (Settings → Terminal)",
    )
}
fn terminal_busy() -> (StatusCode, Json<Value>) {
    error(
        StatusCode::CONFLICT,
        "A terminal is already open (one at a time). Close it, or wait until it times out.",
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepUp {
    password: String,
}
/// Step-up: the password once more, however fresh the session, in exchange
/// for a ticket that opens one terminal over `terminal_ws`. Wrong passwords
/// count against the same lockout as the login page.
async fn terminal_session(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    Json(p): Json<StepUp>,
) -> ApiResult<Json<Value>> {
    guard(&h)?;
    if !a.settings.get().terminal_enabled {
        return Err(terminal_off());
    }
    crate::update::api::ensure_idle().map_err(|e| error(StatusCode::CONFLICT, e))?;
    // `require_auth` already accepted this cookie; the ticket is bound to it.
    let session =
        session_token(&h).ok_or_else(|| error(StatusCode::UNAUTHORIZED, "Not logged in"))?;
    // Checked again when the ticket is issued; this just spares a password
    // attempt that couldn't lead anywhere.
    if a.terminals.active() {
        return Err(terminal_busy());
    }
    let ip = addr.ip();
    match check_password(&a, ip, p.password).await? {
        Check::Right => {}
        Check::Wrong => {
            eprintln!("terminal: wrong password from {ip}");
            return Err(error(StatusCode::UNAUTHORIZED, "Wrong password"));
        }
        Check::LockedOut(remaining) => return Err(locked_out(remaining)),
    }
    let ticket = crate::auth::random_token().map_err(bad)?;
    a.terminals
        .issue(&session, ticket.clone())
        .map_err(|_| terminal_busy())?;
    Ok(Json(json!({
        "ticket": ticket,
        "expires_in": terminal::TICKET_TTL.as_secs(),
    })))
}
#[derive(Deserialize)]
struct TicketQuery {
    ticket: String,
}
/// The terminal's WebSocket. A browser can't put the `X-DJI-Control` header
/// on a WebSocket handshake, so the `Origin` check stands in for it here: it
/// is what stops a page on some other site from opening one with this
/// browser's cookie.
async fn terminal_ws(
    State(a): State<App>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    h: HeaderMap,
    uri: Uri,
    Query(q): Query<TicketQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let ip = addr.ip();
    if !terminal::same_origin(&h, &uri) {
        eprintln!("terminal: refused a handshake from another origin ({ip})");
        return error(StatusCode::FORBIDDEN, "Wrong origin").into_response();
    }
    if !a.settings.get().terminal_enabled {
        return terminal_off().into_response();
    }
    if let Err(e) = crate::update::api::ensure_idle() {
        return error(StatusCode::CONFLICT, e).into_response();
    }
    let Some(session) = session_token(&h) else {
        return error(StatusCode::UNAUTHORIZED, "Not logged in").into_response();
    };
    let slot = match a.terminals.open(&q.ticket, &session) {
        Ok(slot) => slot,
        Err(terminal::Refused::Busy) => {
            eprintln!("terminal: refused a second terminal from {ip}");
            return terminal_busy().into_response();
        }
        Err(terminal::Refused::InvalidTicket) => {
            eprintln!("terminal: refused an unknown, used or expired ticket from {ip}");
            return error(
                StatusCode::FORBIDDEN,
                "This terminal link is no longer valid. Open the terminal again.",
            )
            .into_response();
        }
    };
    let limits = terminal::Limits::from_env();
    let app = a.clone();
    let stop = move || {
        if app.shutdown.load(Ordering::Relaxed) {
            Some("shutdown")
        } else if !app.settings.get().terminal_enabled {
            Some("disabled")
        } else if !app.auth.authenticated(Some(&session), ip) {
            Some("signed-out")
        } else {
            None
        }
    };
    // The slot moves into the upgrade callback: if the upgrade never
    // completes, dropping the callback frees it again.
    ws.max_message_size(terminal::MAX_FRAME)
        .max_frame_size(terminal::MAX_FRAME)
        .on_upgrade(move |socket| terminal::serve(socket, slot, ip, limits, stop))
}
/// What the spectator page may tell a bystander: the stream is switched off,
/// is waiting for the pilot's picture, or is live. Public, takes no input and
/// shows nothing that the TV does not show anyway.
async fn watch_status(State(a): State<App>) -> Json<Value> {
    let live = a.status.lock_ok()["phase"].as_str() == Some("streaming");
    let state = if !a.settings.get().stream_enabled {
        "off"
    } else if live && a.stream.running() {
        "live"
    } else {
        "waiting"
    };
    Json(json!({"stream": state}))
}
/// MPEG-TS for the spectator page (`/watch.html`) over one long-lived HTTP
/// connection; each connected viewer gets its own copy from the one relay
/// `stream::Controller` runs, not a separate encode per viewer.
async fn stream_ts(State(a): State<App>) -> Response {
    let Some(rx) = a.stream.subscribe() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "Streaming is turned off in the web interface",
        )
            .into_response();
    };
    let body = Body::from_stream(tokio_stream::wrappers::BroadcastStream::new(rx));
    ([(header::CONTENT_TYPE, "video/mp2t")], body).into_response()
}
