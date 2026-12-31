//! Accounts and sync for the Waku apps: username + password, a small profile, and one opaque blob per user
//! (the apps merge, see waku-core's `account.rs`). One thread and one SQLite file, made to run beside other
//! programs on a small server. TLS and the public address are Caddy's job.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: u64 = 24 * 3600;
const MAX_BLOB: usize = 512 * 1024;
const MAX_AVATAR: usize = 128 * 1024;
/// a device not seen for this long has to sign in again
const SESSION: u64 = 180 * DAY;

mod friends;

struct App {
    db: Mutex<Connection>,
    /// attempts per key: (how many, when the counting started)
    tries: Mutex<HashMap<String, (u32, u64)>>,
    /// password checks waiting or running; each takes 19 MB while it runs, and they run one at a time
    hashing: tokio::sync::Semaphore,
    max_users: i64,
}
type Ctx = State<Arc<App>>;

/// The apps turn the code into a sentence in the user's language.
struct Fail(StatusCode, &'static str);
type Res<T> = Result<T, Fail>;

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}
impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("database: {e}");
        Fail(StatusCode::INTERNAL_SERVER_ERROR, "server")
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    getrandom::fill(&mut b).expect("no randomness");
    b
}

impl App {
    fn open(db: Connection, max_users: i64) -> rusqlite::Result<App> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA secure_delete = ON;
             PRAGMA cache_size = -512; PRAGMA temp_store = FILE; PRAGMA journal_size_limit = 1048576;
             CREATE TABLE IF NOT EXISTS users (
                 id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE, hash TEXT NOT NULL, name TEXT NOT NULL,
                 created INTEGER NOT NULL, version INTEGER NOT NULL DEFAULT 0, avatar_v INTEGER NOT NULL DEFAULT 0,
                 avatar BLOB, data BLOB);
             CREATE TABLE IF NOT EXISTS sessions (
                 token BLOB PRIMARY KEY, user INTEGER NOT NULL REFERENCES users ON DELETE CASCADE, used INTEGER NOT NULL) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS sessions_user ON sessions (user);
             -- a table of its own: the version before this one still works with the database if it has to come back
             CREATE TABLE IF NOT EXISTS devices (
                 token BLOB PRIMARY KEY REFERENCES sessions ON DELETE CASCADE, name TEXT NOT NULL, created INTEGER NOT NULL) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS recovery (user INTEGER PRIMARY KEY REFERENCES users ON DELETE CASCADE, code BLOB NOT NULL);",
        )?;
        db.execute_batch(friends::TABLES)?;
        db.execute("DELETE FROM sessions WHERE used < ?1", [now().saturating_sub(SESSION)])?;
        Ok(App { db: Mutex::new(db), tries: Mutex::default(), hashing: tokio::sync::Semaphore::new(8), max_users })
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Counts an attempt; an error once there were more than `max` within `window` seconds.
    fn limit(&self, key: String, max: u32, window: u64) -> Res<()> {
        let t = now();
        let mut m = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        if m.len() >= 10_000 {
            m.retain(|_, v| v.1 + 3600 > t);
            if m.len() >= 10_000 {
                m.clear();
            }
        }
        let v = m.entry(key).or_insert((0, t));
        if v.1 + window <= t {
            *v = (0, t);
        }
        v.0 += 1;
        if v.0 > max { Err(Fail(StatusCode::TOO_MANY_REQUESTS, "slow_down")) } else { Ok(()) }
    }

    /// Password work, off the thread that answers everybody else.
    async fn hashing<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
        let _turn = self.hashing.try_acquire().map_err(|_| Fail(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
        tokio::task::spawn_blocking(f).await.map_err(|_| Fail(StatusCode::INTERNAL_SERVER_ERROR, "server"))
    }

    async fn hash(&self, password: String) -> Res<String> {
        self.hashing(move || {
            let salt = SaltString::encode_b64(&random::<16>()).expect("salt");
            Argon2::default().hash_password(password.as_bytes(), &salt).expect("argon2").to_string()
        })
        .await
    }

    async fn check(&self, password: String, hash: Option<String>) -> Res<bool> {
        self.hashing(move || {
            // an unknown name takes as long as a wrong password: the time must not tell which names exist
            const NOBODY: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
            PasswordHash::new(hash.as_deref().unwrap_or(NOBODY)).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        })
        .await
    }

    /// The user's own password again, before something that cannot be undone.
    async fn confirm(&self, user: i64, password: String) -> Res<()> {
        self.limit(format!("c{user}"), 10, 600)?;
        let hash = self.db().query_row("SELECT hash FROM users WHERE id = ?1", [user], |r| r.get(0))?;
        if self.check(password, Some(hash)).await? { Ok(()) } else { Err(Fail(StatusCode::FORBIDDEN, "wrong_password")) }
    }

    fn sign_in(&self, user: i64, h: &HeaderMap) -> Res<Json<Value>> {
        let token = hex(&random::<32>());
        let db = self.db();
        db.execute("INSERT INTO sessions VALUES (?1, ?2, ?3)", params![digest(&token), user, now()])?;
        db.execute("INSERT INTO devices VALUES (?1, ?2, ?3)", params![digest(&token), device(h), now()])?;
        // the newest 20 devices
        db.execute("DELETE FROM sessions WHERE user = ?1 AND token NOT IN (SELECT token FROM sessions WHERE user = ?1 ORDER BY used DESC LIMIT 20)", [user])?;
        let mut v = profile(&db, user)?;
        v["token"] = json!(token);
        Ok(Json(v))
    }
}

/// The kind of device, as its app tells.
fn device(h: &HeaderMap) -> String {
    let name = h.get("x-device").and_then(|v| v.to_str().ok()).unwrap_or("");
    name.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(60).collect::<String>().trim().to_string()
}

/// A new recovery code, 100 random bits: `K7F3Q-9QMXA-…`. Only its digest is kept.
fn new_recovery(db: &Connection, user: i64) -> rusqlite::Result<String> {
    let code: String = random::<20>().iter().map(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ"[(b & 31) as usize] as char).collect();
    db.execute("INSERT OR REPLACE INTO recovery VALUES (?1, ?2)", params![user, digest(&code)])?;
    Ok([&code[..5], &code[5..10], &code[10..15], &code[15..]].join("-"))
}

/// The code as somebody typed it: any case, any dashes, and the letters that look like digits.
fn typed_code(s: &str) -> String {
    let c = s.chars().filter(char::is_ascii_alphanumeric).take(40).map(|c| c.to_ascii_uppercase());
    c.map(|c| match c { 'O' => '0', 'I' | 'L' => '1', c => c }).collect()
}

/// Only this is stored: a stolen database holds no usable token.
fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

fn profile(db: &Connection, user: i64) -> rusqlite::Result<Value> {
    db.query_row("SELECT username, name, avatar_v, avatar IS NOT NULL, created, EXISTS (SELECT 1 FROM recovery WHERE user = id) FROM users WHERE id = ?1", [user], |r| {
        let picture = if r.get(3)? { r.get(2)? } else { 0i64 };
        Ok(json!({"username": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "avatar": picture, "created": r.get::<_, i64>(4)?, "recovery": r.get::<_, bool>(5)?}))
    })
}

/// Who is asking, for counting attempts. Caddy puts the real address last; IPv6 homes get a whole /64.
fn address(h: &HeaderMap) -> String {
    let ip = h.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next()).unwrap_or("").trim();
    match ip.parse() {
        Ok(std::net::IpAddr::V6(v6)) => hex(&v6.octets()[..8]),
        _ => ip.to_string(),
    }
}

struct User {
    id: i64,
    token: [u8; 32],
}

impl FromRequestParts<Arc<App>> for User {
    type Rejection = Fail;
    async fn from_request_parts(p: &mut Parts, app: &Arc<App>) -> Res<User> {
        const OUT: Fail = Fail(StatusCode::UNAUTHORIZED, "signed_out");
        let token = p.headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).ok_or(OUT)?;
        let token = digest(token);
        let db = app.db();
        let t = now();
        let (id, used): (i64, u64) =
            db.query_row("SELECT user, used FROM sessions WHERE token = ?1 AND used > ?2", params![token, t.saturating_sub(SESSION)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.ok_or(OUT)?;
        if used + 3600 < t {
            db.execute("UPDATE sessions SET used = ?2 WHERE token = ?1", params![token, t])?;
        }
        // signed in with an app that did not tell yet
        let name = device(&p.headers);
        if !name.is_empty() {
            db.execute("INSERT INTO devices VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET name = ?2 WHERE name <> ?2", params![token, name, t])?;
        }
        Ok(User { id, token })
    }
}

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
    /// signing up: the app can show a recovery code
    #[serde(default)]
    recovery: bool,
}

fn good_password(p: &str) -> Res<()> {
    if p.chars().count() < 8 || p.len() > 256 { Err(Fail(StatusCode::BAD_REQUEST, "bad_password")) } else { Ok(()) }
}

async fn signup(State(app): Ctx, h: HeaderMap, Json(l): Json<Login>) -> Res<Json<Value>> {
    let name = l.username.trim();
    let username = name.to_ascii_lowercase();
    if !(3..=20).contains(&username.len()) || !username.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(Fail(StatusCode::BAD_REQUEST, "bad_username"));
    }
    good_password(&l.password)?;
    app.limit(format!("s{}", address(&h)), 10, 3600)?;
    {
        let db = app.db();
        if db.query_row("SELECT 1 FROM users WHERE username = ?1", [&username], |_| Ok(())).optional()?.is_some() {
            return Err(Fail(StatusCode::CONFLICT, "taken"));
        }
        if db.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))? >= app.max_users {
            return Err(Fail(StatusCode::SERVICE_UNAVAILABLE, "full"));
        }
    }
    let hash = app.hash(l.password.clone()).await?;
    let id = {
        let db = app.db();
        // somebody else may have taken the name meanwhile
        if db.execute("INSERT OR IGNORE INTO users (username, hash, name, created) VALUES (?1, ?2, ?3, ?4)", params![username, hash, name, now()])? == 0 {
            return Err(Fail(StatusCode::CONFLICT, "taken"));
        }
        db.last_insert_rowid()
    };
    let code = if l.recovery { Some(new_recovery(&app.db(), id)?) } else { None };
    let mut v = app.sign_in(id, &h)?;
    v["code"] = json!(code);
    Ok(v)
}

async fn login(State(app): Ctx, h: HeaderMap, Json(l): Json<Login>) -> Res<Json<Value>> {
    let username = l.username.trim().to_ascii_lowercase();
    app.limit(format!("l{}", address(&h)), 20, 600)?;
    app.limit(format!("u{:.40}", username), 60, 3600)?;
    if l.password.len() > 256 {
        return Err(Fail(StatusCode::FORBIDDEN, "wrong_login"));
    }
    let found: Option<(i64, String)> = app.db().query_row("SELECT id, hash FROM users WHERE username = ?1", [&username], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let (id, hash) = found.unzip();
    match (app.check(l.password, hash).await?, id) {
        (true, Some(id)) => app.sign_in(id, &h),
        _ => Err(Fail(StatusCode::FORBIDDEN, "wrong_login")),
    }
}

#[derive(Deserialize)]
struct Recover {
    username: String,
    code: String,
    new: String,
}
/// A new password for somebody who forgot theirs. The code works once: the answer has the next one.
async fn recover(State(app): Ctx, h: HeaderMap, Json(r): Json<Recover>) -> Res<Json<Value>> {
    const WRONG: Fail = Fail(StatusCode::FORBIDDEN, "wrong_recovery");
    good_password(&r.new)?;
    app.limit(format!("l{}", address(&h)), 20, 600)?;
    let code = digest(&typed_code(&r.code));
    let find = "SELECT id FROM users JOIN recovery ON user = id WHERE username = ?1 AND code = ?2";
    let username = r.username.trim().to_ascii_lowercase();
    let id: i64 = app.db().query_row(find, params![username, code], |r| r.get(0)).optional()?.ok_or(WRONG)?;
    let hash = app.hash(r.new).await?;
    let next = {
        let mut db = app.db();
        let t = db.transaction()?;
        // used meanwhile by somebody else?
        if t.execute("DELETE FROM recovery WHERE user = ?1 AND code = ?2", params![id, code])? == 0 {
            return Err(WRONG);
        }
        t.execute("UPDATE users SET hash = ?2 WHERE id = ?1", params![id, hash])?;
        t.execute("DELETE FROM sessions WHERE user = ?1", [id])?;
        let next = new_recovery(&t, id)?;
        t.commit()?;
        next
    };
    let mut v = app.sign_in(id, &h)?;
    v["code"] = json!(next);
    Ok(v)
}

/// Another recovery code; the one before stops working.
async fn recovery(State(app): Ctx, u: User, Json(d): Json<Delete>) -> Res<Json<Value>> {
    app.confirm(u.id, d.password).await?;
    Ok(Json(json!({"code": new_recovery(&app.db(), u.id)?})))
}

/// Where the user is signed in, the last used first.
async fn devices(State(app): Ctx, u: User) -> Res<Json<Value>> {
    let db = app.db();
    let mut q = db.prepare_cached("SELECT s.token, coalesce(d.name, ''), s.used, coalesce(d.created, 0) FROM sessions s LEFT JOIN devices d ON d.token = s.token WHERE s.user = ?1 ORDER BY s.used DESC")?;
    let rows = q.query_map([u.id], |r| {
        let token: [u8; 32] = r.get(0)?;
        // the start of the digest names a device; nothing can be done with it but this
        Ok(json!({"id": hex(&token[..8]), "name": r.get::<_, String>(1)?, "used": r.get::<_, i64>(2)?, "created": r.get::<_, i64>(3)?, "here": token == u.token}))
    })?;
    Ok(Json(Value::Array(rows.collect::<rusqlite::Result<_>>()?)))
}

#[derive(Deserialize)]
struct Out {
    /// none: every device but this one
    id: Option<String>,
}
async fn sign_out_device(State(app): Ctx, u: User, Json(o): Json<Out>) -> Res<StatusCode> {
    let db = app.db();
    match o.id {
        Some(id) => db.execute("DELETE FROM sessions WHERE user = ?1 AND lower(hex(substr(token, 1, 8))) = ?2", params![u.id, id])?,
        None => db.execute("DELETE FROM sessions WHERE user = ?1 AND token <> ?2", params![u.id, u.token])?,
    };
    Ok(StatusCode::NO_CONTENT)
}

async fn logout(State(app): Ctx, u: User) -> Res<StatusCode> {
    app.db().execute("DELETE FROM sessions WHERE token = ?1", [u.token])?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(app): Ctx, u: User) -> Res<Json<Value>> {
    Ok(Json(profile(&app.db(), u.id)?))
}

#[derive(Deserialize)]
struct Name {
    name: String,
}
async fn rename(State(app): Ctx, u: User, Json(n): Json<Name>) -> Res<Json<Value>> {
    let name = n.name.trim();
    if name.is_empty() || name.chars().count() > 30 || name.chars().any(char::is_control) {
        return Err(Fail(StatusCode::BAD_REQUEST, "bad_name"));
    }
    let db = app.db();
    db.execute("UPDATE users SET name = ?2 WHERE id = ?1", params![u.id, name])?;
    Ok(Json(profile(&db, u.id)?))
}

async fn set_avatar(State(app): Ctx, u: User, body: Bytes) -> Res<Json<Value>> {
    // the apps always send a small JPEG they made themselves; no body at all takes the picture away
    if !body.is_empty() && !body.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err(Fail(StatusCode::BAD_REQUEST, "bad_picture"));
    }
    let db = app.db();
    db.execute("UPDATE users SET avatar = ?2, avatar_v = avatar_v + 1 WHERE id = ?1", params![u.id, (!body.is_empty()).then_some(&body[..])])?;
    Ok(Json(profile(&db, u.id)?))
}

async fn avatar(State(app): Ctx, u: User) -> Res<Response> {
    let b: Option<Vec<u8>> = app.db().query_row("SELECT avatar FROM users WHERE id = ?1", [u.id], |r| r.get(0))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], b.ok_or(Fail(StatusCode::NOT_FOUND, "no_picture"))?).into_response())
}

#[derive(Deserialize)]
struct Change {
    old: String,
    new: String,
}
/// Signs every other device out as well.
async fn password(State(app): Ctx, u: User, Json(c): Json<Change>) -> Res<StatusCode> {
    good_password(&c.new)?;
    app.confirm(u.id, c.old).await?;
    let hash = app.hash(c.new).await?;
    let db = app.db();
    db.execute("UPDATE users SET hash = ?2 WHERE id = ?1", params![u.id, hash])?;
    db.execute("DELETE FROM sessions WHERE user = ?1 AND token <> ?2", params![u.id, u.token])?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Delete {
    password: String,
}
async fn delete(State(app): Ctx, u: User, Json(d): Json<Delete>) -> Res<StatusCode> {
    app.confirm(u.id, d.password).await?;
    app.db().execute("DELETE FROM users WHERE id = ?1", [u.id])?;
    Ok(StatusCode::NO_CONTENT)
}

fn version(h: &HeaderMap, name: header::HeaderName) -> Option<i64> {
    h.get(name)?.to_str().ok()?.parse().ok()
}

/// The user's data, unless the device already has this version of it.
async fn pull(State(app): Ctx, u: User, h: HeaderMap) -> Res<Response> {
    let db = app.db();
    let v: i64 = db.query_row("SELECT version FROM users WHERE id = ?1", [u.id], |r| r.get(0))?;
    if version(&h, header::IF_NONE_MATCH) == Some(v) {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let data: Option<Vec<u8>> = db.query_row("SELECT data FROM users WHERE id = ?1", [u.id], |r| r.get(0))?;
    Ok(([(header::ETAG, v.to_string())], data.unwrap_or_default()).into_response())
}

/// Taken only from a device that has seen the newest version: otherwise it fetches and merges first.
async fn push(State(app): Ctx, u: User, h: HeaderMap, body: Bytes) -> Res<Response> {
    app.limit(format!("p{}", u.id), 120, 600)?;
    let Some(seen) = version(&h, header::IF_MATCH) else { return Err(Fail(StatusCode::BAD_REQUEST, "no_version")) };
    if app.db().execute("UPDATE users SET data = ?3, version = version + 1 WHERE id = ?1 AND version = ?2", params![u.id, seen, &body[..]])? == 0 {
        return Err(Fail(StatusCode::PRECONDITION_FAILED, "newer_data"));
    }
    Ok(([(header::ETAG, (seen + 1).to_string())], StatusCode::NO_CONTENT).into_response())
}

fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/signup", post(signup))
        .route("/v1/login", post(login))
        .route("/v1/logout", post(logout))
        .route("/v1/recover", post(recover))
        .route("/v1/recovery", post(recovery))
        .route("/v1/devices", get(devices).post(sign_out_device))
        .route("/v1/friends", get(friends::list).post(friends::add))
        .route("/v1/friends/remove", post(friends::remove))
        .route("/v1/mail", post(friends::send))
        .route("/v1/mail/remove", post(friends::unsend))
        .route("/v1/watching", put(friends::watching))
        .route("/v1/avatar/{username}", get(friends::picture))
        .route("/v1/me", get(me).patch(rename))
        .route("/v1/password", post(password))
        .route("/v1/delete", post(delete))
        .layer(DefaultBodyLimit::max(4096))
        .route("/v1/avatar", get(avatar).merge(put(set_avatar).layer(DefaultBodyLimit::max(MAX_AVATAR))))
        .route("/v1/sync", get(pull).merge(put(push).layer(DefaultBodyLimit::max(MAX_BLOB))))
        .route("/health", get(|| async { "ok" }))
        .with_state(app)
}

async fn stop() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("signals");
        tokio::select! { _ = term.recv() => {}, _ = tokio::signal::ctrl_c() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

fn main() {
    let path = std::env::var("WAKU_DB").unwrap_or_else(|_| "waku.db".into());
    let listen = std::env::var("WAKU_LISTEN").unwrap_or_else(|_| "127.0.0.1:8090".into());
    let max = std::env::var("WAKU_MAX_USERS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    let app = App::open(Connection::open(&path).expect("cannot open the database"), max).expect("cannot prepare the database");
    // one blocking thread: password checks wait for each other instead of piling up memory
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().max_blocking_threads(1).build().expect("runtime");
    rt.block_on(async {
        let l = tokio::net::TcpListener::bind(&listen).await.expect("cannot listen");
        println!("waku-server on {listen}");
        axum::serve(l, router(Arc::new(app))).with_graceful_shutdown(stop()).await.expect("server");
    });
}

#[cfg(test)]
mod tests;
