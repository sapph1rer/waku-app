//! Friends: found by username, both sides have to agree. Friends see what the other shares (what they watch, only
//! if they turned that on) and can send each other an anime or an invitation to a watch party.

use super::*;
use axum::extract::Path;

/// each way: friends plus requests
const MAX_FRIENDS: i64 = 200;
/// the newest ones stay
const MAX_MAIL: i64 = 50;

pub const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS friends (
        user INTEGER NOT NULL REFERENCES users ON DELETE CASCADE, friend INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
        PRIMARY KEY (user, friend)) WITHOUT ROWID;
    CREATE INDEX IF NOT EXISTS friends_friend ON friends (friend);
    CREATE TABLE IF NOT EXISTS mail (
        id INTEGER PRIMARY KEY AUTOINCREMENT, user INTEGER NOT NULL REFERENCES users ON DELETE CASCADE,
        sender INTEGER NOT NULL REFERENCES users ON DELETE CASCADE, at INTEGER NOT NULL, body TEXT NOT NULL);
    CREATE INDEX IF NOT EXISTS mail_user ON mail (user);
    CREATE INDEX IF NOT EXISTS mail_sender ON mail (sender);
    CREATE TABLE IF NOT EXISTS watching (user INTEGER PRIMARY KEY REFERENCES users ON DELETE CASCADE, at INTEGER NOT NULL, body TEXT NOT NULL);";

/// A row (user, friend) is one side's yes: friends have one each way.
fn said_yes(db: &Connection, user: i64, friend: i64) -> rusqlite::Result<bool> {
    db.query_row("SELECT EXISTS (SELECT 1 FROM friends WHERE user = ?1 AND friend = ?2)", [user, friend], |r| r.get(0))
}

fn id_of(db: &Connection, username: &str) -> Res<i64> {
    let name = username.trim().trim_start_matches('@').to_ascii_lowercase();
    db.query_row("SELECT id FROM users WHERE username = ?1", [name], |r| r.get(0)).optional()?.ok_or(Fail(StatusCode::NOT_FOUND, "no_user"))
}

#[derive(Deserialize)]
pub struct Who {
    username: String,
}

/// Asks somebody to be friends, or agrees when they asked first.
pub async fn add(State(app): Ctx, u: User, Json(w): Json<Who>) -> Res<Json<Value>> {
    app.limit(format!("f{}", u.id), 30, 3600)?;
    let db = app.db();
    let friend = id_of(&db, &w.username)?;
    if friend == u.id {
        return Err(Fail(StatusCode::BAD_REQUEST, "yourself"));
    }
    let count = |sql: &str, id: i64| db.query_row(sql, [id], |r| r.get::<_, i64>(0));
    if count("SELECT count(*) FROM friends WHERE user = ?1", u.id)? >= MAX_FRIENDS || count("SELECT count(*) FROM friends WHERE friend = ?1", friend)? >= MAX_FRIENDS {
        return Err(Fail(StatusCode::CONFLICT, "too_many_friends"));
    }
    db.execute("INSERT OR IGNORE INTO friends VALUES (?1, ?2)", [u.id, friend])?;
    Ok(Json(all(&db, u.id)?))
}

/// Ends a friendship, turns a request down, or takes one back; with it goes what this person sent.
pub async fn remove(State(app): Ctx, u: User, Json(w): Json<Who>) -> Res<Json<Value>> {
    let db = app.db();
    let friend = id_of(&db, &w.username)?;
    db.execute("DELETE FROM friends WHERE (user = ?1 AND friend = ?2) OR (user = ?2 AND friend = ?1)", [u.id, friend])?;
    db.execute("DELETE FROM mail WHERE (user = ?1 AND sender = ?2) OR (user = ?2 AND sender = ?1)", [u.id, friend])?;
    Ok(Json(all(&db, u.id)?))
}

pub async fn list(State(app): Ctx, u: User) -> Res<Json<Value>> {
    Ok(Json(all(&app.db(), u.id)?))
}

fn all(db: &Connection, user: i64) -> rusqlite::Result<Value> {
    let text = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(Value::Null);
    // `mine` / `theirs`: who said yes
    let mut people = db.prepare_cached(
        "SELECT u.username, u.name, CASE WHEN u.avatar IS NULL THEN 0 ELSE u.avatar_v END, p.mine, p.theirs, w.body, w.at FROM
           (SELECT id, max(mine) AS mine, max(theirs) AS theirs FROM
             (SELECT friend AS id, 1 AS mine, 0 AS theirs FROM friends WHERE user = ?1 UNION ALL SELECT user, 0, 1 FROM friends WHERE friend = ?1) GROUP BY id) p
         JOIN users u ON u.id = p.id LEFT JOIN watching w ON w.user = p.id ORDER BY u.name COLLATE NOCASE",
    )?;
    let (mut friends, mut asked, mut waiting) = (Vec::new(), Vec::new(), Vec::new());
    let mut rows = people.query([user])?;
    while let Some(r) = rows.next()? {
        let mut v = json!({"username": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "avatar": r.get::<_, i64>(2)?});
        match (r.get::<_, bool>(3)?, r.get::<_, bool>(4)?) {
            (true, true) => {
                (v["watching"], v["at"]) = (text(r.get(5)?), json!(r.get::<_, Option<i64>>(6)?.unwrap_or(0)));
                friends.push(v);
            }
            (false, _) => asked.push(v),
            _ => waiting.push(v),
        }
    }
    let mut mail = db.prepare_cached("SELECT m.id, u.username, u.name, m.at, m.body FROM mail m JOIN users u ON u.id = m.sender WHERE m.user = ?1 ORDER BY m.id DESC")?;
    let mail = mail
        .query_map([user], |r| Ok(json!({"id": r.get::<_, i64>(0)?, "username": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?, "at": r.get::<_, i64>(3)?, "body": text(r.get(4)?)})))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(json!({"friends": friends, "asked": asked, "waiting": waiting, "mail": mail}))
}

/// The apps check what is inside before they use it; here only its size counts.
fn small(v: &Value) -> Res<String> {
    let s = v.to_string();
    if v.is_object() && s.len() <= 2048 { Ok(s) } else { Err(Fail(StatusCode::BAD_REQUEST, "bad_message")) }
}

#[derive(Deserialize)]
pub struct Letter {
    to: String,
    body: Value,
}
pub async fn send(State(app): Ctx, u: User, Json(l): Json<Letter>) -> Res<StatusCode> {
    app.limit(format!("m{}", u.id), 60, 3600)?;
    let body = small(&l.body)?;
    let db = app.db();
    let to = id_of(&db, &l.to)?;
    if !said_yes(&db, u.id, to)? || !said_yes(&db, to, u.id)? {
        return Err(Fail(StatusCode::FORBIDDEN, "not_friends"));
    }
    // the same thing again only counts once
    db.execute("DELETE FROM mail WHERE user = ?1 AND sender = ?2 AND body = ?3", params![to, u.id, body])?;
    db.execute("INSERT INTO mail (user, sender, at, body) VALUES (?1, ?2, ?3, ?4)", params![to, u.id, now(), body])?;
    db.execute("DELETE FROM mail WHERE user = ?1 AND id NOT IN (SELECT id FROM mail WHERE user = ?1 ORDER BY id DESC LIMIT ?2)", [to, MAX_MAIL])?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct Read {
    id: i64,
}
pub async fn unsend(State(app): Ctx, u: User, Json(r): Json<Read>) -> Res<Json<Value>> {
    let db = app.db();
    db.execute("DELETE FROM mail WHERE user = ?1 AND id = ?2", [u.id, r.id])?;
    Ok(Json(all(&db, u.id)?))
}

/// What friends see as "watching"; null: nothing.
pub async fn watching(State(app): Ctx, u: User, Json(v): Json<Value>) -> Res<StatusCode> {
    app.limit(format!("w{}", u.id), 120, 3600)?;
    if v.is_null() {
        app.db().execute("DELETE FROM watching WHERE user = ?1", [u.id])?;
    } else {
        let body = small(&v)?;
        app.db().execute("INSERT OR REPLACE INTO watching VALUES (?1, ?2, ?3)", params![u.id, now(), body])?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The picture of a friend, or of somebody who asked to be one.
pub async fn picture(State(app): Ctx, u: User, Path(username): Path<String>) -> Res<Response> {
    const NONE: Fail = Fail(StatusCode::NOT_FOUND, "no_picture");
    let db = app.db();
    let id = id_of(&db, &username).map_err(|_| NONE)?;
    if !said_yes(&db, id, u.id)? {
        return Err(NONE);
    }
    let b: Option<Vec<u8>> = db.query_row("SELECT avatar FROM users WHERE id = ?1", [id], |r| r.get(0))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], b.ok_or(NONE)?).into_response())
}
