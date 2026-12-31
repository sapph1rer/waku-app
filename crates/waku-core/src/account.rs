//! The optional Waku account: My List, history and resume points follow the user from one device to another.
//! The server (`server/`) keeps one packed `Library` per user; merging happens here. Everything works without it.

use crate::profile::config_dir;
use crate::store::{Library, Settings, SyncState, load_json, now, save_json};
use anyhow::{Context, Result, anyhow};
use reqwest::blocking::{Client, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};

const FILE: &str = "account.json";

/// Another address can be built in to test against a server on this PC.
fn server() -> &'static str {
    option_env!("WAKU_ACCOUNT_SERVER").unwrap_or("https://waku.ghostrelay.link")
}

/// Who is signed in on this device (no name: nobody).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub username: String,
    pub name: String,
    /// number of the profile picture, 0 = none; a new picture gets a new number
    pub avatar: u64,
    pub created: u64,
    /// there is a recovery code (servers before those say nothing: no)
    pub recovery: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub token: String,
}

/// What went wrong, as a code the server also uses. `Display` is the code; `text` is for people.
#[derive(Debug, Clone, PartialEq)]
pub struct Problem(pub String);
impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Problem {}

/// (English, Thai) for an error of this module.
pub fn explain(e: &anyhow::Error) -> (&'static str, &'static str) {
    match e.downcast_ref::<Problem>().map(|p| p.0.as_str()).unwrap_or("") {
        "taken" => ("This username is already taken.", "ชื่อผู้ใช้นี้ถูกใช้แล้ว"),
        "bad_username" => ("Use 3-20 characters: a-z, 0-9 and _", "ชื่อผู้ใช้ต้องมี 3-20 ตัวอักษร ใช้ได้เฉพาะ a-z, 0-9 และ _"),
        "bad_password" => ("Use at least 8 characters.", "รหัสผ่านต้องมีอย่างน้อย 8 ตัวอักษร"),
        "bad_name" => ("Names can have 1-30 characters.", "ชื่อที่แสดงต้องมี 1-30 ตัวอักษร"),
        "bad_picture" => ("This picture cannot be used.", "ไม่สามารถใช้รูปนี้ได้"),
        "wrong_login" => ("Incorrect username or password.", "ชื่อผู้ใช้หรือรหัสผ่านไม่ถูกต้อง"),
        "wrong_recovery" => ("Incorrect username or recovery code.", "ชื่อผู้ใช้หรือรหัสกู้คืนไม่ถูกต้อง"),
        "wrong_password" => ("Incorrect password.", "รหัสผ่านไม่ถูกต้อง"),
        "signed_out" => ("Your session has expired. Please sign in again.", "เซสชันหมดอายุ โปรดเข้าสู่ระบบอีกครั้ง"),
        "no_user" => ("No account has this username.", "ไม่พบชื่อผู้ใช้นี้"),
        "yourself" => ("This is your own username.", "นี่คือชื่อผู้ใช้ของคุณเอง"),
        "too_many_friends" => ("The friend limit has been reached.", "จำนวนเพื่อนถึงขีดจำกัดแล้ว"),
        "not_friends" => ("You are no longer friends.", "คุณไม่ได้เป็นเพื่อนกับผู้ใช้นี้แล้ว"),
        "slow_down" => ("Too many attempts. Please try again later.", "ลองหลายครั้งเกินไป โปรดลองอีกครั้งภายหลัง"),
        "full" => ("Sign-up is currently closed.", "ขณะนี้ปิดรับสมัครสมาชิก"),
        "offline" => ("Unable to connect. Check your internet connection.", "เชื่อมต่อไม่ได้ โปรดตรวจสอบอินเทอร์เน็ต"),
        _ => ("Something went wrong. Please try again later.", "เกิดข้อผิดพลาด โปรดลองอีกครั้งภายหลัง"),
    }
}

pub(crate) static HTTP: LazyLock<Client> = LazyLock::new(|| {
    let s = std::time::Duration::from_secs;
    Client::builder().connect_timeout(s(10)).timeout(s(30)).pool_max_idle_per_host(1).redirect(reqwest::redirect::Policy::none()).build().expect("http client")
});

pub(crate) fn send(r: RequestBuilder) -> Result<Response> {
    let r = r.send().map_err(|_| Problem("offline".into()))?;
    if r.status().is_success() || r.status() == 304 {
        return Ok(r);
    }
    let status = r.status().as_u16();
    let code = r.json::<Value>().ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or_else(|| format!("http_{status}"));
    if code == "signed_out" {
        forget();
    }
    Err(Problem(code).into())
}

pub(crate) fn url(path: &str) -> String {
    format!("{}/v1/{path}", server())
}

fn forget() {
    let _ = std::fs::remove_file(config_dir().join(FILE));
    let _ = std::fs::remove_file(avatar_path());
    let _ = std::fs::remove_dir_all(crate::profile::cache_dir().join("friends"));
}

/// The profile picture on this device (there is one when `avatar` is not 0 and it was fetched).
pub fn avatar_path() -> PathBuf {
    config_dir().join("avatar.jpg")
}

/// What this device calls itself in the list of devices.
fn device() -> String {
    let name = std::env::var("WAKU_DEVICE").unwrap_or_else(|_| if cfg!(windows) { "Windows PC".into() } else { "Linux PC".into() });
    name.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(60).collect()
}

/// Somewhere the account is signed in.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub used: u64,
    pub here: bool,
}

/// What signing up and recovering answer: the profile, and the recovery code, shown this once.
#[derive(Deserialize)]
struct Entered {
    #[serde(flatten)]
    me: Account,
    #[serde(default)]
    code: Option<String>,
}

impl Account {
    pub fn load() -> Option<Account> {
        Some(load_json::<Account>(FILE)).filter(|a| !a.token.is_empty())
    }

    fn enter(path: &str, body: Value) -> Result<Option<String>> {
        let e: Entered = send(HTTP.post(url(path)).header("x-device", device()).json(&body))?.json()?;
        e.me.keep(None);
        Ok(e.code)
    }
    /// Answers the recovery code, to be shown to the user.
    pub fn sign_up(username: &str, password: &str) -> Result<Option<String>> {
        Self::enter("signup", json!({"username": username, "password": password, "recovery": true}))
    }
    pub fn sign_in(username: &str, password: &str) -> Result<()> {
        Self::enter("login", json!({"username": username, "password": password})).map(|_| ())
    }
    /// A forgotten password: sets a new one, signs every other device out, and answers the next recovery code.
    pub fn recover(username: &str, code: &str, new: &str) -> Result<Option<String>> {
        Self::enter("recover", json!({"username": username, "code": code, "new": new}))
    }

    pub(crate) fn auth(&self, r: RequestBuilder) -> RequestBuilder {
        r.bearer_auth(&self.token).header("x-device", device())
    }

    /// Another recovery code; the one before stops working.
    pub fn new_recovery(&self, password: &str) -> Result<String> {
        let v: Value = send(self.auth(HTTP.post(url("recovery")).json(&json!({"password": password}))))?.json()?;
        save_json(FILE, &Account { recovery: true, ..self.clone() });
        v["code"].as_str().map(String::from).context("no code")
    }
    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(send(self.auth(HTTP.get(url("devices"))))?.json()?)
    }
    /// None: every device but this one.
    pub fn sign_out_device(&self, id: Option<&str>) -> Result<Vec<Device>> {
        send(self.auth(HTTP.post(url("devices")).json(&json!({"id": id}))))?;
        self.devices()
    }

    /// Save the profile the server answered with, and fetch the picture if it is another one than `old`.
    fn keep(&self, old: Option<u64>) {
        if self.avatar == 0 {
            let _ = std::fs::remove_file(avatar_path());
        } else if (old != Some(self.avatar) || !avatar_path().exists())
            && let Ok(b) = send(self.auth(HTTP.get(url("avatar")))).and_then(|r| Ok(r.bytes()?))
        {
            let _ = std::fs::create_dir_all(config_dir());
            let _ = std::fs::write(avatar_path(), b);
        }
        save_json(FILE, self);
    }

    fn update(&self, r: RequestBuilder) -> Result<Account> {
        let mut a: Account = send(self.auth(r))?.json()?;
        a.token = self.token.clone();
        a.keep(Some(self.avatar));
        Ok(a)
    }

    pub fn rename(&self, name: &str) -> Result<Account> {
        self.update(HTTP.patch(url("me")).json(&json!({"name": name})))
    }
    /// A small JPEG; empty takes the picture away.
    pub fn set_avatar(&self, jpeg: Vec<u8>) -> Result<Account> {
        self.update(HTTP.put(url("avatar")).body(jpeg))
    }
    /// Signs the other devices out too.
    pub fn change_password(&self, old: &str, new: &str) -> Result<()> {
        send(self.auth(HTTP.post(url("password")).json(&json!({"old": old, "new": new}))))?;
        Ok(())
    }
    /// What is saved on this device stays.
    pub fn sign_out(&self) {
        let _ = send(self.auth(HTTP.post(url("logout"))));
        forget();
    }
    /// The account and everything the server has of it; what is saved on this device stays.
    pub fn delete(&self, password: &str) -> Result<()> {
        send(self.auth(HTTP.post(url("delete")).json(&json!({"password": password}))))?;
        forget();
        Ok(())
    }
}

fn pack(l: &Library) -> Result<Vec<u8>> {
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&serde_json::to_vec(l)?)?;
    Ok(z.finish()?)
}

fn unpack(b: &[u8]) -> Result<Library> {
    if b.is_empty() {
        return Ok(Library::default());
    }
    let mut s = String::new();
    flate2::read::GzDecoder::new(b).take(32 << 20).read_to_string(&mut s)?;
    serde_json::from_str(&s).context("the saved data cannot be read")
}

/// What a sync brought: give it to the library in use with `Library::synced`.
pub struct Synced {
    news: Library,
    state: SyncState,
}

impl Library {
    /// The copy `sync` works with.
    pub fn for_sync(&mut self, settings: &Settings) -> Library {
        self.note_settings(settings);
        self.clone()
    }

    /// Take in a sync's result. The library may have changed while it ran: that is kept, and goes with the next one.
    /// True when it changed the settings.
    pub fn synced(&mut self, s: Synced, settings: &mut Settings) -> bool {
        self.note_settings(settings);
        self.merge(&s.news);
        self.sync = s.state;
        self.save();
        let changed = self.apply_settings(settings);
        if changed {
            settings.save();
        }
        changed
    }
}

/// Exchange changes with the server. `private` names the sites whose shows never leave this device.
/// `local` comes from `Library::for_sync`.
pub fn sync(local: &Library, private: impl Fn(&str) -> bool) -> Result<Synced> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let me = Account::load().ok_or(Problem("signed_out".into()))?;
    let me = me.update(HTTP.get(url("me")))?; // changed on another device, perhaps
    let mut state = if local.sync.user == me.username { local.sync.clone() } else { SyncState { user: me.username.clone(), ..Default::default() } };
    let mut mine = local.clone();
    let mut news = Library::default();
    for _ in 0..4 {
        let r = send(me.auth(HTTP.get(url("sync"))).header("If-None-Match", state.version.to_string()))?;
        let fresh = r.status() != 304;
        if fresh {
            state.version = version(&r)?;
            news = unpack(&r.bytes().map_err(|_| Problem("offline".into()))?)?;
            state.sent = hash(&news)?;
            mine.merge(&news);
        }
        let out = mine.without(&private);
        let h = hash(&out)?;
        state.when = now();
        if h == state.sent {
            return Ok(Synced { news, state });
        }
        match send(me.auth(HTTP.put(url("sync"))).header("If-Match", state.version.to_string()).body(pack(&out)?)) {
            Ok(r) => {
                state.version = version(&r)?;
                state.sent = h;
                return Ok(Synced { news, state });
            }
            // another device was faster: fetch what it did and try again
            Err(e) if e.downcast_ref::<Problem>().is_some_and(|p| p.0 == "newer_data") => {}
            Err(e) => return Err(e),
        }
    }
    Err(anyhow!("other devices keep changing the data"))
}

fn version(r: &Response) -> Result<u64> {
    r.headers().get("etag").and_then(|v| v.to_str().ok()?.parse().ok()).context("no version")
}
fn hash(l: &Library) -> Result<String> {
    Ok(Sha256::digest(serde_json::to_vec(l)?).iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packing() {
        let mut l = Library::default();
        l.set_progress("https://x/1", 5.0, 9.0, false);
        let back = unpack(&pack(&l).unwrap()).unwrap();
        assert_eq!(hash(&l).unwrap(), hash(&back).unwrap());
        assert!(unpack(b"").unwrap().progress.is_empty());
        assert!(unpack(b"not gzip").is_err(), "damaged data is an error, never an empty library");
    }
}
