use super::*;
use axum::body::{Body, to_bytes};
use axum::http::Request;
use tower::ServiceExt;

struct T(Router);
impl T {
    fn new(max: i64) -> T {
        T(router(Arc::new(App::open(Connection::open_in_memory().unwrap(), max).unwrap())))
    }
    async fn raw(&self, method: &str, path: &str, token: &str, extra: &[(&str, &str)], body: Vec<u8>) -> (u16, HeaderMap, Vec<u8>) {
        let mut r = Request::builder().method(method).uri(path).header("content-type", "application/json").header("authorization", format!("Bearer {token}"));
        for (k, v) in extra {
            r = r.header(*k, *v);
        }
        let a = self.0.clone().oneshot(r.body(Body::from(body)).unwrap()).await.unwrap();
        (a.status().as_u16(), a.headers().clone(), to_bytes(a.into_body(), usize::MAX).await.unwrap().to_vec())
    }
    async fn json(&self, method: &str, path: &str, token: &str, body: Value) -> (u16, Value) {
        let (s, _, b) = self.raw(method, path, token, &[], body.to_string().into_bytes()).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }
    async fn join(&self, name: &str) -> String {
        let (s, v) = self.json("POST", "/v1/signup", "", json!({"username": name, "password": "correct horse"})).await;
        assert_eq!(s, 200, "{v}");
        v["token"].as_str().unwrap().to_string()
    }
}

#[tokio::test]
async fn accounts() {
    let t = T::new(2);
    let a = t.join("Mizuki_1").await;
    assert_eq!(t.json("GET", "/v1/me", &a, json!({})).await.1["name"], "Mizuki_1");
    for (u, p, want) in [("mizuki_1", "correct horse", "taken"), ("ab", "correct horse", "bad_username"), ("มานี", "correct horse", "bad_username"), ("someone", "short", "bad_password")] {
        assert_eq!(t.json("POST", "/v1/signup", "", json!({"username": u, "password": p})).await.1["error"], want);
    }
    // the same answer for a wrong password and an unknown name
    for u in ["mizuki_1", "nobody"] {
        let r = t.json("POST", "/v1/login", "", json!({"username": u, "password": "wrong password"})).await;
        assert_eq!((r.0, r.1["error"].as_str()), (403, Some("wrong_login")));
    }
    let (s, v) = t.json("POST", "/v1/login", "", json!({"username": "MIZUKI_1", "password": "correct horse"})).await;
    assert_eq!(s, 200);
    let b = v["token"].as_str().unwrap().to_string();

    assert_eq!(t.json("PATCH", "/v1/me", &a, json!({"name": " มิซุกิ "})).await.1["name"], "มิซุกิ");
    assert_eq!(t.json("PATCH", "/v1/me", &a, json!({"name": "a\nb"})).await.0, 400);

    // a new password signs the other device out, not this one
    assert_eq!(t.json("POST", "/v1/password", &a, json!({"old": "nope nope", "new": "another horse"})).await.0, 403);
    assert_eq!(t.json("POST", "/v1/password", &a, json!({"old": "correct horse", "new": "another horse"})).await.0, 204);
    assert_eq!((t.json("GET", "/v1/me", &b, json!({})).await.0, t.json("GET", "/v1/me", &a, json!({})).await.0), (401, 200));

    t.join("second").await;
    assert_eq!(t.json("POST", "/v1/signup", "", json!({"username": "third", "password": "correct horse"})).await.1["error"], "full");

    assert_eq!(t.json("POST", "/v1/delete", &a, json!({"password": "correct horse"})).await.0, 403);
    assert_eq!(t.json("POST", "/v1/delete", &a, json!({"password": "another horse"})).await.0, 204);
    assert_eq!(t.json("GET", "/v1/me", &a, json!({})).await.0, 401);
    t.join("mizuki_1").await; // the name is free again
}

#[tokio::test]
async fn recovery_codes() {
    let t = T::new(9);
    let old = t.join("old_app").await;
    assert_eq!(t.json("GET", "/v1/me", &old, json!({})).await.1["recovery"], false);
    let (_, v) = t.json("POST", "/v1/signup", "", json!({"username": "mina", "password": "correct horse", "recovery": true})).await;
    let (token, code) = (v["token"].as_str().unwrap().to_string(), v["code"].as_str().unwrap().to_string());
    assert_eq!((code.len(), v["recovery"].as_bool()), (23, Some(true)));

    let ask = |u: &str, c: &str, p: &str| json!({"username": u, "code": c, "new": p});
    for (u, c) in [("mina", "AAAAA-AAAAA-AAAAA-AAAAA"), ("nobody", code.as_str()), ("old_app", code.as_str()), ("old_app", ""), ("mina", "")] {
        assert_eq!(t.json("POST", "/v1/recover", "", ask(u, c, "new password")).await.1["error"], "wrong_recovery");
    }
    assert_eq!(t.json("POST", "/v1/recover", "", ask("mina", &code, "short")).await.1["error"], "bad_password");
    // typed by hand
    let typed = code.to_lowercase().replace('-', " ").replace('0', "o").replace('1', "l");
    let (s, v) = t.json("POST", "/v1/recover", "", ask("Mina", &typed, "new password")).await;
    assert_eq!(s, 200, "{v}");
    let next = v["code"].as_str().unwrap().to_string();
    assert_eq!(t.json("GET", "/v1/me", &token, json!({})).await.0, 401, "the other devices are out");
    assert_eq!(t.json("GET", "/v1/me", v["token"].as_str().unwrap(), json!({})).await.0, 200);
    assert_eq!(t.json("POST", "/v1/login", "", json!({"username": "mina", "password": "new password"})).await.0, 200);
    assert_eq!(t.json("POST", "/v1/recover", "", ask("mina", &code, "new password")).await.0, 403, "works once");

    let token = v["token"].as_str().unwrap();
    assert_eq!(t.json("POST", "/v1/recovery", token, json!({"password": "wrong one"})).await.0, 403);
    let (_, v) = t.json("POST", "/v1/recovery", token, json!({"password": "new password"})).await;
    assert_eq!(t.json("POST", "/v1/recover", "", ask("mina", &next, "new password")).await.0, 403, "a newer code replaced it");
    assert_eq!(t.json("POST", "/v1/recover", "", ask("mina", v["code"].as_str().unwrap(), "new password")).await.0, 200);
}

#[tokio::test]
async fn devices_one_by_one() {
    let t = T::new(9);
    let first = t.join("alice").await; // an app that does not tell what it runs on
    let login = json!({"username": "alice", "password": "correct horse"}).to_string().into_bytes();
    let (_, _, b) = t.raw("POST", "/v1/login", "", &[("x-device", "Pixel 9")], login).await;
    let phone = serde_json::from_slice::<Value>(&b).unwrap()["token"].as_str().unwrap().to_string();
    let other = t.join("bob").await;
    let list = async |k: &str| t.json("GET", "/v1/devices", k, json!({})).await.1;
    let l = list(&phone).await;
    assert_eq!(l.as_array().unwrap().len(), 2);
    let find = |l: &Value, here: bool| l.as_array().unwrap().iter().find(|d| d["here"] == here).unwrap().clone();
    assert_eq!((&find(&l, true)["name"], &find(&l, false)["name"]), (&json!("Pixel 9"), &json!("")));
    t.raw("GET", "/v1/me", &first, &[("x-device", "Windows")], vec![]).await;
    let pc = find(&list(&phone).await, false);
    assert_eq!(pc["name"], "Windows");
    // nobody can sign out another person's device
    t.json("POST", "/v1/devices", &other, json!({"id": pc["id"]})).await;
    assert_eq!(t.json("GET", "/v1/me", &first, json!({})).await.0, 200);
    assert_eq!(t.json("POST", "/v1/devices", &phone, json!({"id": pc["id"]})).await.0, 204);
    assert_eq!((t.json("GET", "/v1/me", &first, json!({})).await.0, t.json("GET", "/v1/me", &phone, json!({})).await.0), (401, 200));
    t.json("POST", "/v1/login", "", json!({"username": "alice", "password": "correct horse"})).await;
    t.json("POST", "/v1/devices", &phone, json!({})).await;
    assert_eq!(list(&phone).await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn friends() {
    let t = T::new(9);
    let (a, b, c) = (t.join("alice").await, t.join("bob").await, t.join("carol").await);
    let list = async |k: &str| t.json("GET", "/v1/friends", k, json!({})).await.1;
    let add = async |k: &str, who: &str| t.json("POST", "/v1/friends", k, json!({"username": who})).await;
    let send = async |k: &str, to: &str, body: Value| t.json("POST", "/v1/mail", k, json!({"to": to, "body": body})).await.0;
    let jpeg = vec![0xFF, 0xD8, 0xFF, 1];
    t.raw("PUT", "/v1/avatar", &a, &[], jpeg.clone()).await;
    t.json("PUT", "/v1/watching", &a, json!({"link": "x", "ep": 3})).await;
    assert_eq!(add(&a, "nobody").await.1["error"], "no_user");
    assert_eq!(add(&a, "Alice").await.1["error"], "yourself");

    let l = add(&a, "@Bob").await.1;
    assert_eq!((l["waiting"][0]["username"].as_str(), l["friends"].as_array().unwrap().len()), (Some("bob"), 0));
    let l = list(&b).await;
    assert_eq!(l["asked"][0]["username"], "alice");
    assert!(l["asked"][0].get("watching").is_none(), "not friends yet");
    assert_eq!(send(&a, "bob", json!({"a": 1})).await, 403, "not friends yet");
    assert_eq!(t.raw("GET", "/v1/avatar/alice", &b, &[], vec![]).await.2, jpeg, "who asked shows a face");
    for k in [&c, &a] {
        assert_eq!(t.raw("GET", "/v1/avatar/bob", k, &[], vec![]).await.0, 404);
    }
    assert_eq!(t.raw("GET", "/v1/avatar/alice", &c, &[], vec![]).await.0, 404, "strangers see nothing");

    let l = add(&b, "alice").await.1;
    assert_eq!(l["friends"][0]["watching"]["ep"], 3);
    t.json("PUT", "/v1/watching", &a, Value::Null).await;
    assert_eq!(list(&b).await["friends"][0]["watching"], Value::Null);

    for _ in 0..2 {
        assert_eq!(send(&a, "bob", json!({"link": "waku://x"})).await, 204);
    }
    assert_eq!(send(&a, "bob", json!("text")).await, 400);
    assert_eq!(send(&a, "bob", json!({"x": "y".repeat(3000)})).await, 400);
    let l = list(&b).await;
    assert_eq!((l["mail"].as_array().unwrap().len(), l["mail"][0]["body"]["link"].as_str(), l["mail"][0]["name"].as_str()), (1, Some("waku://x"), Some("alice")));
    // only the one it was sent to can remove it
    t.json("POST", "/v1/mail/remove", &c, json!({"id": l["mail"][0]["id"]})).await;
    assert_eq!(list(&b).await["mail"].as_array().unwrap().len(), 1);
    let l = t.json("POST", "/v1/mail/remove", &b, json!({"id": l["mail"][0]["id"]})).await.1;
    assert_eq!(l["mail"], json!([]));

    send(&a, "bob", json!({"z": 1})).await;
    let l = t.json("POST", "/v1/friends/remove", &b, json!({"username": "alice"})).await.1;
    assert_eq!(l, json!({"friends": [], "asked": [], "waiting": [], "mail": []}));
    assert_eq!(list(&a).await["friends"], json!([]));

    // an account that goes away takes everything along
    add(&a, "bob").await;
    t.json("POST", "/v1/delete", &a, json!({"password": "correct horse"})).await;
    assert_eq!(list(&b).await["asked"], json!([]));
}

/// A database of the version before keeps its people signed in, and the old program can still use it afterwards.
#[test]
fn older_database() {
    let file = std::env::temp_dir().join(format!("waku-old-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let old = Connection::open(&file).unwrap();
    old.execute_batch(
        "CREATE TABLE users (id INTEGER PRIMARY KEY, username TEXT NOT NULL UNIQUE, hash TEXT NOT NULL, name TEXT NOT NULL,
             created INTEGER NOT NULL, version INTEGER NOT NULL DEFAULT 0, avatar_v INTEGER NOT NULL DEFAULT 0, avatar BLOB, data BLOB);
         CREATE TABLE sessions (token BLOB PRIMARY KEY, user INTEGER NOT NULL REFERENCES users ON DELETE CASCADE, used INTEGER NOT NULL) WITHOUT ROWID;
         INSERT INTO users (username, hash, name, created) VALUES ('mina', 'x', 'Mina', 1);",
    )
    .unwrap();
    old.execute("INSERT INTO sessions VALUES (?1, 1, ?2)", params![digest("key"), now()]).unwrap();
    drop(old);
    let app = App::open(Connection::open(&file).unwrap(), 9).unwrap();
    assert_eq!(profile(&app.db(), 1).unwrap()["name"], "Mina");
    app.db().execute("INSERT INTO sessions VALUES (?1, 1, ?2)", params![digest("another"), now()]).unwrap();
    drop(app);
    let _ = std::fs::remove_file(&file);
}

#[tokio::test]
async fn sync_and_picture() {
    let t = T::new(9);
    let (a, other) = (t.join("alice").await, t.join("other").await);
    let etag = |h: &HeaderMap| h["etag"].to_str().unwrap().to_string();
    assert_eq!(t.raw("GET", "/v1/sync", &a, &[("if-none-match", "0")], vec![]).await.0, 304);
    let (s, h, _) = t.raw("PUT", "/v1/sync", &a, &[("if-match", "0")], b"one".to_vec()).await;
    assert_eq!((s, etag(&h).as_str()), (204, "1"));
    // a device that did not see version 1 may not write over it
    assert_eq!(t.raw("PUT", "/v1/sync", &a, &[("if-match", "0")], b"two".to_vec()).await.0, 412);
    let (s, h, b) = t.raw("GET", "/v1/sync", &a, &[("if-none-match", "0")], vec![]).await;
    assert_eq!((s, etag(&h).as_str(), &b[..]), (200, "1", &b"one"[..]));
    assert_eq!(t.raw("GET", "/v1/sync", &other, &[], vec![]).await.2, b"", "nobody sees another's data");
    assert_eq!(t.raw("PUT", "/v1/sync", &a, &[("if-match", "1")], vec![0; MAX_BLOB + 1]).await.0, 413);
    assert_eq!(t.raw("PUT", "/v1/sync", "nonsense", &[("if-match", "1")], vec![]).await.0, 401);

    let jpeg = [&[0xFF, 0xD8, 0xFF][..], &[7; 9000]].concat();
    assert_eq!(t.raw("PUT", "/v1/avatar", &a, &[], b"<svg onload=1>".to_vec()).await.0, 400);
    assert_eq!(t.raw("PUT", "/v1/avatar", &a, &[], jpeg.clone()).await.0, 200);
    assert_eq!(t.json("GET", "/v1/me", &a, json!({})).await.1["avatar"], 1);
    assert_eq!(t.raw("GET", "/v1/avatar", &a, &[], vec![]).await.2, jpeg);
    assert_eq!(t.raw("GET", "/v1/avatar", &other, &[], vec![]).await.0, 404);
    assert_eq!(t.raw("PUT", "/v1/avatar", &a, &[], vec![]).await.0, 200);
    assert_eq!(t.json("GET", "/v1/me", &a, json!({})).await.1["avatar"], 0);
}

#[tokio::test]
async fn guessing_is_slowed_down() {
    let t = T::new(9);
    let mut last = 0;
    for i in 0..21 {
        // the client can write anything in front: only the address Caddy added counts
        let h = [("x-forwarded-for", format!("10.0.0.{i}, 203.0.113.5"))];
        let body = json!({"username": "x", "password": "y".repeat(300)}).to_string().into_bytes();
        last = t.raw("POST", "/v1/login", "", &[(h[0].0, &h[0].1)], body).await.0;
    }
    assert_eq!(last, 429);
    let from = |ip: &str| address(&HeaderMap::from_iter([(header::HeaderName::from_static("x-forwarded-for"), ip.parse().unwrap())]));
    assert_eq!(from("2001:db8:1:2:aaaa::1"), from("2001:db8:1:2:bbbb::9"));
}
