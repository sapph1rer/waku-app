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
