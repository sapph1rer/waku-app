//! JNI bridge: `Core.call(op, jsonArgs)` in Kotlin -> waku-core. One JSON in, one JSON out
//! (`{"ok": …}` or `{"error": "…"}`), always called from a background thread.

use anyhow::{Context, Result, bail};
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::jstring;
use jni::{JNIEnv, JavaVM};
use serde_json::{Value, json};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use waku_core::account::{self, Account};
use waku_core::http::{Browser, Sniffed};
use waku_core::party::{Act, Now, Room, Wire};
use waku_core::download::{self, Downloader, Status};
use waku_core::release::{self, Release};
use waku_core::{relay, share};
use waku_core::meta::{self, MetaStore, anilist, aniskip, parts};
use waku_core::store::{Library, Settings};
use waku_core::{AnimeCard, AnimeDetail, Episode, SourceManager, Stream, StreamRank};

macro_rules! logln {
    ($($t:tt)*) => { waku_core::http::note(&format!($($t)*)) };
}
pub(crate) use logln;

// the desktop player's HLS proxy (disguised playlists / segments), shared as source
#[allow(dead_code)]
#[path = "../../../../rmp/crates/rmp-core/src/dns.rs"]
mod dns;
#[allow(dead_code)]
#[path = "../../../../rmp/crates/rmp-core/src/hlsproxy.rs"]
mod hlsproxy;

/// The Kotlin WebView (WebBrowser.kt), for Cloudflare checks and players that build links in JS.
struct WebView {
    vm: JavaVM,
    obj: GlobalRef,
}

impl WebView {
    fn ask(&self, req: Value) -> Result<Value> {
        let mut env = self.vm.attach_current_thread()?;
        let v = env.with_local_frame(8, |env| -> Result<Value> {
            let s = env.new_string(req.to_string())?;
            let r = env.call_method(&self.obj, "call", "(Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&s)]);
            if env.exception_check()? {
                env.exception_clear()?;
                bail!("browser failed");
            }
            let out: String = env.get_string(&JString::from(r?.l()?))?.into();
            Ok(serde_json::from_str(&out)?)
        })?;
        match v.get("error").and_then(Value::as_str) {
            Some(e) => bail!("{e}"),
            None => Ok(v),
        }
    }
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

impl Browser for WebView {
    fn fetch(&self, url: &str, referer: Option<&str>) -> Result<String> {
        let v = self.ask(json!({"op": "fetch", "url": url, "referer": referer}))?;
        Ok(str_of(&v, "html"))
    }
    fn cookies(&self, url: &str) -> Result<(String, String)> {
        let v = self.ask(json!({"op": "cookies", "url": url}))?;
        Ok((str_of(&v, "cookies"), str_of(&v, "ua")))
    }
    fn cookie_expiry(&self, url: &str) -> Option<u64> {
        self.ask(json!({"op": "cookies", "url": url})).ok()?.get("expires")?.as_u64()
    }
    fn sniff(&self, url: &str, referer: &str) -> Result<Sniffed> {
        let v = self.ask(json!({"op": "sniff", "url": url, "referer": referer}))?;
        let urls = v.get("urls").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        let page = str_of(&v, "page");
        let origin = page.split('/').take(3).collect::<Vec<_>>().join("/");
        let mut headers = vec![format!("Origin: {origin}")];
        let (c, ua) = (str_of(&v, "cookies"), str_of(&v, "ua"));
        if !c.is_empty() {
            headers.push(format!("Cookie: {c}"));
            headers.push(format!("User-Agent: {ua}"));
        }
        Ok(Sniffed { urls, headers, page, note: String::new() })
    }
}

static MANAGER: RwLock<Option<Arc<SourceManager>>> = RwLock::new(None);
static LIBRARY: OnceLock<Mutex<Library>> = OnceLock::new();
static METAS: OnceLock<Mutex<MetaStore>> = OnceLock::new();

/// Where the app keeps its files.
static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();

fn downloads_dir() -> std::path::PathBuf {
    DIR.get().cloned().unwrap_or_default().join("downloads")
}

/// The episode downloads. Held until the phone's download service says that it is running, so nothing is fetched
/// behind the user's back; what was still waiting when the app was closed is in `queue.json`.
fn downloads() -> Result<&'static Arc<Downloader>> {
    static D: OnceLock<Arc<Downloader>> = OnceLock::new();
    let m = mgr()?;
    Ok(D.get_or_init(|| {
        let d = Downloader::new(download::Host { playlist: hlsproxy::decode_playlist, ts_start: hlsproxy::ts_start, changed: Arc::new(|| ()), index: true });
        d.hold.store(true, Relaxed);
        let root = downloads_dir();
        // what a closed app left half-way
        for f in std::fs::read_dir(&root).into_iter().flatten().flatten().filter_map(|s| std::fs::read_dir(s.path()).ok()).flatten().flatten() {
            if f.path().extension().is_some_and(|x| x == "part") {
                let _ = std::fs::remove_file(f.path());
            }
        }
        let left: Vec<(AnimeCard, Episode)> = std::fs::read(root.join("queue.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for (card, ep) in left {
            d.enqueue(m.clone(), root.clone(), card, ep);
        }
        d
    }))
}

/// Remembers what is not downloaded yet.
fn keep_queue(d: &Downloader) -> Result<()> {
    let left: Vec<_> = d.jobs.lock().unwrap().iter().filter(|j| j.active()).map(|j| json!([j.card, j.ep])).collect();
    std::fs::create_dir_all(downloads_dir())?;
    Ok(std::fs::write(downloads_dir().join("queue.json"), json!(left).to_string())?)
}

/// The newer version found last, and how far its download is.
static UPDATE: Mutex<Option<Release>> = Mutex::new(None);
static UPDATE_PROGRESS: Mutex<(u64, u64)> = Mutex::new((0, 0));

/// The watch party this phone is in, and what its members said since the last look.
static PARTY: Mutex<Option<(Room, relay::Relay, std::sync::mpsc::Receiver<Wire>)>> = Mutex::new(None);

fn party() -> std::sync::MutexGuard<'static, Option<(Room, relay::Relay, std::sync::mpsc::Receiver<Wire>)>> {
    PARTY.lock().unwrap_or_else(|e| e.into_inner())
}
fn party_leave() {
    if let Some((room, relay, _)) = party().take() {
        relay.send(Wire::Bye { name: room.name });
        relay.close();
    }
}

fn mgr() -> Result<Arc<SourceManager>> {
    MANAGER.read().unwrap().clone().context("not initialised")
}
fn library() -> std::sync::MutexGuard<'static, Library> {
    LIBRARY.get_or_init(|| Mutex::new(Library::load())).lock().unwrap_or_else(|e| e.into_inner())
}
fn metas() -> std::sync::MutexGuard<'static, MetaStore> {
    METAS.get_or_init(|| Mutex::new(MetaStore::load())).lock().unwrap_or_else(|e| e.into_inner())
}
fn reload() {
    // an app update can carry newer scraping rules than the copy written by the last version
    let (revision, edited) = waku_core::profile::local_sources_state();
    let built_in = waku_core::profile::DEFAULT_SOURCES;
    if !edited && revision > 0 && waku_core::profile::sources_revision(built_in) > revision {
        let _ = waku_core::profile::apply_sources(built_in, false);
    }
    let m = Arc::new(SourceManager::load());
    m.warm();
    *MANAGER.write().unwrap() = Some(m);
}

fn arg<T: serde::de::DeserializeOwned>(a: &Value, k: &str) -> Result<T> {
    serde_json::from_value(a.get(k).cloned().unwrap_or(Value::Null)).with_context(|| format!("argument '{k}'"))
}

/// 18+ sources never show titles that sexualise minors. Keyword match on title / tags / synopsis.
fn underage(text: &str) -> bool {
    let t = text.to_lowercase();
    ["loli", "shota", "โลลิ", "โชตะ", "ロリ", "ショタ"].iter().any(|w| t.contains(w))
}

fn screened(m: &SourceManager, cards: Vec<AnimeCard>) -> Vec<AnimeCard> {
    cards.into_iter().filter(|c| !(m.is_adult(&c.source) && underage(&c.title))).collect()
}

/// My List and History, without 18+ entries while those sources are off.
fn library_json() -> Result<Value> {
    let m = mgr()?;
    let adult_on = Settings::load().adult_sources;
    let mut l = library().clone();
    if !adult_on {
        l.my_list.retain(|c| !m.is_adult(&c.source));
        l.history.retain(|h| !m.is_adult(&h.card.source));
    }
    l.stamps.clear(); // only for merging
    Ok(json!(l))
}

/// Who is signed in (null: nobody), without the token.
fn account_json() -> Value {
    let Some(a) = Account::load() else { return Value::Null };
    let sync = library().sync.clone();
    json!({
        "username": a.username, "name": a.name, "avatar": a.avatar, "created": a.created, "recovery": a.recovery,
        "picture": (a.avatar > 0).then(account::avatar_path),
        "synced": if sync.user == a.username { sync.when } else { 0 },
    })
}

/// The signed-in account; errors of the account are shown as they are, so they are in the user's language.
fn with_account<T>(f: impl FnOnce(&Account) -> Result<T>) -> Result<T> {
    let me = Account::load().ok_or_else(|| account::Problem("signed_out".into()).into());
    me.and_then(|a| f(&a)).map_err(readable)
}
fn readable(e: anyhow::Error) -> anyhow::Error {
    anyhow::anyhow!("{}", account::explain(&e).1)
}

fn dispatch(op: &str, a: &Value) -> Result<Value> {
    Ok(match op {
        "sources" => {
            let m = mgr()?;
            json!(m.sources().iter().map(|s| json!({"id": s.id(), "name": s.name(), "adult": m.is_adult(s.id()), "base": m.base(s.id())})).collect::<Vec<_>>())
        }
        "latest" => {
            let m = mgr()?;
            json!(screened(&m, m.latest(&str_of(a, "source"), arg(a, "page")?)?))
        }
        // every source's answers, interleaved so each source's best hit comes first
        // one source at a time, so that the app can show answers as they come in
        "searchSource" => {
            let m = mgr()?;
            json!(screened(&m, m.search_names(&str_of(a, "source"), &arg::<Vec<String>>(a, "names")?)?))
        }
        // best matches first; loose (typo) matches only when nothing matches properly
        "rank" => {
            let q = str_of(a, "q");
            let alts: Vec<String> = arg(a, "alts")?;
            let cards: Vec<AnimeCard> = arg(a, "cards")?;
            let score = |c: &AnimeCard| {
                let slug = c.url.trim_end_matches('/').rsplit('/').next().unwrap_or("").replace('-', " ");
                let hay = format!("{} {slug}", c.title);
                alts.iter().map(|n| waku_core::text::score(n, &hay)).fold(waku_core::text::score(&q, &hay), f32::max)
            };
            let mut scored: Vec<(f32, AnimeCard)> = cards.into_iter().map(|c| (score(&c), c)).collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            let good = scored.first().is_some_and(|x| x.0 >= 0.85);
            let list: Vec<AnimeCard> = scored.into_iter().filter(|x| x.0 >= if good { 0.8 } else { 0.5 }).map(|x| x.1).collect();
            // the same show on several sites is one card (the best one first); the others ride along as "also"
            let mut groups: Vec<(AnimeCard, Vec<Value>)> = Vec::new();
            for c in list {
                match groups.iter_mut().find(|g| waku_core::text::same_show(&g.0.title, &c.title)) {
                    // a site that just failed does not stand for the show while another has it
                    Some(g) => {
                        let better = waku_core::health::source_down(&g.0.source) && !waku_core::health::source_down(&c.source);
                        let other = if better { std::mem::replace(&mut g.0, c) } else { c };
                        g.1.push(json!({"source": other.source, "url": other.url}));
                    }
                    None => groups.push((c, Vec::new())),
                }
            }
            let items: Vec<Value> = groups.into_iter().map(|(c, also)| { let mut v = json!(c); v["also"] = json!(also); v }).collect();
            json!({"items": items, "good": good})
        }
        // this show on the other sites (18+ ones only for an 18+ show), one card each
        "sameShow" => {
            let m = mgr()?;
            let (source, title) = (str_of(a, "source"), str_of(a, "title"));
            let adult = m.is_adult(&source);
            // some sites find nothing for a title with its Thai name attached: then the Latin part alone
            let latin = title.chars().take_while(char::is_ascii).collect::<String>().trim().to_string();
            let found: Vec<AnimeCard> = std::thread::scope(|scope| {
                let jobs: Vec<_> = m
                    .sources()
                    .iter()
                    .map(|s| s.id().to_string())
                    .filter(|id| *id != source && m.is_adult(id) == adult)
                    .map(|id| {
                        let (m, title, latin) = (&m, &title, &latin);
                        scope.spawn(move || {
                            let find = |q: &str| m.search(&id, q).ok()?.into_iter().find(|c| waku_core::text::same_show(title, &c.title));
                            find(title).or_else(|| if latin.len() >= 4 && latin != title { find(latin) } else { None })
                        })
                    })
                    .collect();
                jobs.into_iter().filter_map(|j| j.join().ok().flatten()).collect()
            });
            json!(screened(&m, found))
        }
        // the show's other names, for the sites that list it under one of those
        "names" => json!(mgr()?.other_names(&str_of(a, "q"), &arg::<Vec<String>>(a, "titles")?)),
        "detail" => {
            let d = mgr()?.detail(&str_of(a, "source"), &str_of(a, "url"))?;
            if mgr()?.is_adult(&d.source) && underage(&format!("{} {} {}", d.title, d.tags.join(" "), d.synopsis)) {
                bail!("เรื่องนี้ถูกซ่อน");
            }
            if let Some(p) = &d.poster {
                library().fill_poster(&d.url, p);
            }
            json!(d)
        }
        "meta" => {
            let (title, url, eps): (String, String, u32) = (arg(a, "title")?, arg(a, "url")?, arg(a, "eps")?);
            let cached = metas().get(&url, &title).filter(|m| !m.stale(meta::now())).cloned();
            let m = match cached {
                Some(m) if m.anizip || !m.matched => m,
                known => {
                    let http = mgr()?;
                    let m = match known {
                        Some(m) => m, // looked up for the recommendations: without episode names yet
                        None => meta::identify(http.http(), &title, &url, eps)?,
                    };
                    let m = meta::enrich(http.http(), m);
                    let mut store = metas();
                    store.set(&url, &title, m.clone());
                    store.save();
                    m
                }
            };
            json!(m)
        }
        // the season menu of a page: `id` its AniList entry (null: only the page's own seasons)
        "parts" => {
            let (id, seasons): (Option<u64>, Vec<u32>) = (arg(a, "id")?, arg(a, "seasons")?);
            let items = match id.map(|id| parts::franchise(mgr()?.http(), id)).transpose() {
                Err(e) if seasons.len() < 2 => return Err(e),
                r => r.ok().flatten().unwrap_or_default(), // the page's own seasons at least
            };
            json!(parts::choices(&items, id, &seasons))
        }
        // the page of another part: {card, season}, null when no source has it
        "findPart" => {
            let m = mgr()?;
            let items = parts::franchise(m.http(), arg(a, "id")?)?;
            json!(m.find_part(&str_of(a, "source"), &items, arg(a, "part")?).map(|(card, season)| json!({"card": card, "season": season})))
        }
        // shows to watch next, from My List and History
        "recommend" => {
            let m = mgr()?;
            let shows = library().known_shows(|s| m.is_adult(s));
            let shows = { let store = metas(); shows.into_iter().map(|(u, t)| { let k = store.get(&u, &t).cloned(); (u, t, k) }).collect() };
            let (list, looked_up) = meta::recommend::recommend(m.http(), shows)?;
            if !looked_up.is_empty() {
                let mut store = metas();
                looked_up.into_iter().for_each(|(u, t, k)| store.set(&u, &t, k));
                store.save();
            }
            json!(list)
        }
        "streams" => json!(mgr()?.streams(&str_of(a, "source"), &str_of(a, "url"))?.0),
        // links the player can try for one stream (a player page nobody could read is opened in the WebView)
        "candidates" => {
            let mut st: Stream = arg(a, "stream")?;
            if st.rank != StreamRank::Direct {
                st.rank = StreamRank::Unknown;
                st = mgr()?.deepen(&st).context("no video found on the player page")?;
            }
            let title = str_of(a, "title");
            let list: Vec<Value> = st
                .variants
                .iter()
                .flat_map(|var| waku_core::player::candidates(&st, var, &title))
                .map(waku_core::player::Candidate::with_session)
                .map(|c| json!({
                    "url": c.url, "referrer": c.referrer, "userAgent": c.user_agent, "headers": c.headers,
                    "forceHls": c.force_hls, "height": c.height, "server": c.server, "source": c.source,
                }))
                .collect();
            json!(list)
        }
        // HLS goes through the loopback proxy, which adds the headers and cleans disguised playlists / segments
        "proxy" => {
            let url = str_of(a, "url");
            let referrer = str_of(a, "referrer");
            let mut headers: Vec<String> = arg(a, "headers")?;
            if !headers.iter().any(|h| h.to_lowercase().starts_with("origin:")) {
                headers.push(format!("Origin: {}", referrer.split('/').take(3).collect::<Vec<_>>().join("/")));
            }
            let ctx = hlsproxy::Ctx { referrer: Some(referrer), user_agent: Some(str_of(a, "userAgent")), headers, fixed: false };
            json!(hlsproxy::wrap(&url, ctx)?)
        }
        "report" => {
            waku_core::health::record(&str_of(a, "url"), arg(a, "ok")?);
            Value::Null
        }
        // a whole episode: did any server of this source play it?
        "reportSource" => {
            waku_core::health::record_source(&str_of(a, "source"), arg(a, "ok")?);
            Value::Null
        }
        "isDown" => json!(waku_core::health::source_down(&str_of(a, "source"))),
        // which anime a screenshot is from (trace.moe); 18+ shows only while those sources are on
        "scene" => {
            let image = waku_core::stream::b64_decode(&str_of(a, "image")).context("bad image")?;
            let adult = Settings::load().adult_sources;
            json!(meta::tracemoe::search_image(mgr()?.http(), image)?
                .into_iter()
                .filter(|h| !h.adult || (adult && !underage(&format!("{} {}", h.title_romaji, h.title_native.as_deref().unwrap_or("")))))
                .map(|h| json!({"title": h.title(true), "romaji": h.title_romaji, "episode": h.episode, "at": h.at, "similarity": h.similarity, "image": h.image}))
                .collect::<Vec<_>>())
        }
        // the same episode on other sources, best first (searched only when every server failed)
        "alternatives" => {
            let (d, ep): (AnimeDetail, Episode) = (arg(a, "detail")?, arg(a, "ep")?);
            let m = mgr()?;
            let found: Vec<Value> = m
                .alternatives(&d.title, &d.source)
                .into_iter()
                .filter_map(|alt| {
                    let other = m.detail(&alt.card.source, &alt.card.url).ok()?;
                    let e = SourceManager::match_episode(&d, &ep, &other)?;
                    Some(json!({"source": other.source, "url": e.url}))
                })
                .take(3)
                .collect();
            // the ones that just failed last
            let (down, up): (Vec<Value>, Vec<Value>) = found.into_iter().partition(|x| waku_core::health::source_down(&str_of(x, "source")));
            json!([up, down].concat())
        }
        "library" => library_json()?,
        "toggleList" => {
            let card: AnimeCard = arg(a, "card")?;
            library().toggle_list(&card);
            library_json()?
        }
        "watched" => {
            let (card, ep): (AnimeCard, Episode) = (arg(a, "card")?, arg(a, "ep")?);
            library().watched(&card, ep.num, &ep.label, &ep.url, ep.dub);
            Value::Null
        }
        "progress" => {
            let mut l = library();
            l.set_progress(&str_of(a, "url"), arg(a, "pos")?, arg(a, "dur")?, arg(a, "ended")?);
            l.save();
            Value::Null
        }
        // marked by hand; with `card` and `ep` the last one also becomes the show's place in History
        "mark" => {
            let seen: bool = arg(a, "seen")?;
            if seen && !a["ep"].is_null() {
                let (card, ep): (AnimeCard, Episode) = (arg(a, "card")?, arg(a, "ep")?);
                library().watched(&card, ep.num, &ep.label, &ep.url, ep.dub);
            }
            let urls: Vec<String> = arg(a, "urls")?;
            let mut l = library();
            l.mark(&urls, seen);
            l.save();
            drop(l); // library_json locks it again
            library_json()?
        }
        // My List status and groups; null removes
        "note" => {
            let mut l = library();
            l.note(&str_of(a, "key"), a["value"].clone());
            l.save();
            Value::Null
        }
        "account" => account_json(),
        "signUp" => {
            json!(Account::sign_up(&str_of(a, "username"), &str_of(a, "password")).map_err(readable)?)
        }
        "recover" => json!(Account::recover(&str_of(a, "username"), &str_of(a, "code"), &str_of(a, "password")).map_err(readable)?),
        "newRecovery" => json!(with_account(|me| me.new_recovery(&str_of(a, "password")))?),
        "devices" => json!(with_account(Account::devices)?),
        "signOutDevice" => json!(with_account(|me| me.sign_out_device(a["id"].as_str()))?),
        "signIn" => {
            Account::sign_in(&str_of(a, "username"), &str_of(a, "password")).map_err(readable)?;
            Value::Null
        }
        "signOut" => {
            if let Some(me) = Account::load() {
                me.sign_out();
            }
            Value::Null
        }
        "rename" => {
            with_account(|me| me.rename(&str_of(a, "name")))?;
            account_json()
        }
        "setAvatar" => {
            let image = waku_core::stream::b64_decode(&str_of(a, "image")).context("bad image")?;
            with_account(|me| me.set_avatar(image))?;
            account_json()
        }
        "changePassword" => {
            with_account(|me| me.change_password(&str_of(a, "old"), &str_of(a, "new")))?;
            Value::Null
        }
        "deleteAccount" => {
            with_account(|me| me.delete(&str_of(a, "password")))?;
            Value::Null
        }
        "friends" => json!(with_account(Account::friends)?),
        "addFriend" => json!(with_account(|me| me.add_friend(&str_of(a, "username")))?),
        "removeFriend" => json!(with_account(|me| me.remove_friend(&str_of(a, "username")))?),
        "removeLetter" => json!(with_account(|me| me.remove_letter(arg(a, "id")?))?),
        "sendTo" => {
            let body = arg(a, "body")?;
            with_account(|me| me.send_to(&str_of(a, "username"), &body))?;
            Value::Null
        }
        "pictureOf" => json!(with_account(|me| me.picture_of(&str_of(a, "username"), arg(a, "avatar")?))?),
        // `url` null: stopped watching
        "watching" => {
            let (m, s) = (mgr()?, |k: &str| str_of(a, k));
            let (source, url, title, ep) = (s("source"), s("url"), s("title"), s("ep"));
            let on = Settings::load().share_watching && !url.is_empty();
            with_account(|me| me.tell_watching(&m, on.then_some((source.as_str(), url.as_str(), title.as_str(), ep.as_str()))))?;
            Value::Null
        }
        // `code` null: a new room
        "partyStart" => {
            let code = match arg::<Option<String>>(a, "code")? {
                Some(c) => relay::normalize(&c).context("รหัสห้องต้องมี 8 ตัวอักษร")?,
                None => relay::new_code(),
            };
            party_leave();
            let (tx, rx) = std::sync::mpsc::channel();
            let r = relay::start(&Settings::load().party_server, &code, true, Arc::new(move |w| drop(tx.send(w))));
            *party() = Some((Room::new(&str_of(a, "name"), a["code"].is_null(), true, true), r, rx));
            Value::Null
        }
        "partyLeave" => {
            party_leave();
            Value::Null
        }
        // several times a second: `now` is what the player shows (null: nothing), `say` a line for the chat,
        // `rejoin` goes to what the room is on; answers what the player has to do and how the room looks
        "party" => {
            let m = mgr()?;
            // neither tells about 18+ shows nor opens a page outside the sources' own sites
            let allowed = |i: &waku_core::party::Item| share::link(&m, &i.source, &i.series_url, "").is_some_and(|l| share::card(&m, &l).is_some());
            let now = arg::<Option<Now>>(a, "now")?.filter(|n| allowed(&n.item));
            let mut p = party();
            let Some((room, relay, rx)) = p.as_mut() else { return Ok(Value::Null) };
            let mut acts = Vec::new();
            while let Ok(w) = rx.try_recv() {
                acts.extend(room.on_wire(w, now.as_ref()));
            }
            acts.extend(room.tick(now.as_ref()));
            if a["rejoin"] == true {
                acts.extend(room.rejoin());
            }
            room.say(&str_of(a, "say"));
            for act in &mut acts {
                if let Act::Open { item, .. } = act
                    && !allowed(item)
                {
                    *act = room.about(&item.title.clone(), "", "เปิดบนอุปกรณ์นี้ไม่ได้");
                }
            }
            room.take_out().into_iter().for_each(|w| relay.send(w));
            let on = room.on.as_ref().filter(|i| allowed(i)).map(|i| i.title.as_str());
            json!({
                "acts": acts, "code": relay.code, "members": room.members, "gap": room.gap(now.as_ref()), "on": on, "said": room.said,
                "chat": (a["seen"] != room.said).then_some(&room.chat),
            })
        }
        "sync" => {
            let m = mgr()?;
            let copy = library().for_sync(&Settings::load()); // the library stays free while the network is slow
            let done = account::sync(&copy, |s| m.is_private(s)).map_err(readable)?;
            library().synced(done, &mut Settings::load());
            library_json()?
        }
        // a month, or without one the year (and which month it is now)
        "summary" => {
            let m = mgr()?;
            let adult_on = Settings::load().adult_sources;
            let (year, month) = waku_core::stats::this_month();
            let s = library().summary(arg::<Option<i64>>(a, "year")?.unwrap_or(year), arg(a, "month")?, |s| !adult_on && m.is_private(s));
            json!({"summary": s, "year": year, "month": month})
        }
        "resume" => json!(library().resume_point(&str_of(a, "url"))),
        "unwatch" => {
            library().unwatch(&str_of(a, "url"));
            library_json()?
        }
        "genres" => json!(anilist::GENRES),
        "discover" => {
            let f = anilist::Discover {
                search: str_of(a, "search"),
                genres: arg(a, "genres")?,
                year: arg(a, "year")?,
                season: arg(a, "season")?,
                formats: arg(a, "formats")?,
                status: arg(a, "status")?,
                sort: str_of(a, "sort"),
                min_score: None,
            };
            let (list, more) = anilist::discover(mgr()?.http(), &f, arg(a, "page")?)?;
            json!({"items": list, "more": more})
        }
        "schedule" => json!(anilist::schedule(mgr()?.http(), arg(a, "from")?, arg(a, "to")?)?
            .into_iter()
            .filter(|x| !x.adult)
            .map(|x| json!({"title": x.title, "romaji": x.title_romaji, "cover": x.cover, "episode": x.episode, "at": x.at}))
            .collect::<Vec<_>>()),
        "skips" => json!(aniskip::skip_times(mgr()?.http(), arg(a, "malId")?, arg(a, "ep")?, arg(a, "len")?)?
            .into_iter()
            .map(|x| json!({"kind": x.kind, "start": x.start, "end": x.end}))
            .collect::<Vec<_>>()),
        // episodes to keep on the phone: `eps` of `card`
        "dlAdd" => {
            let d = downloads()?;
            let card: AnimeCard = arg(a, "card")?;
            for ep in arg::<Vec<Episode>>(a, "eps")? {
                d.jobs.lock().unwrap().retain(|j| j.ep.url != ep.url || j.active()); // a new try replaces the failed one
                d.enqueue(mgr()?, downloads_dir(), card.clone(), ep);
            }
            keep_queue(d)?;
            Value::Null
        }
        // failed ones leave the list, the others stop
        "dlCancel" => {
            let (d, ids) = (downloads()?, arg::<Vec<u64>>(a, "ids")?);
            ids.iter().for_each(|id| d.cancel(*id));
            d.jobs.lock().unwrap().retain(|j| !ids.contains(&j.id) || matches!(j.state().status, Status::Resolving | Status::Downloading));
            keep_queue(d)?;
            Value::Null
        }
        "dlDelete" => {
            let dir = downloads_dir().join(std::path::Path::new(&str_of(a, "dir")).file_name().context("no folder")?);
            for file in arg::<Vec<String>>(a, "files")? {
                download::delete_episode(&dir, &file);
            }
            Value::Null
        }
        // how the downloads stand; `hold` (when given) stops or starts them; completed ones are counted once and forgotten
        "dl" => {
            let d = downloads()?;
            if let Some(on) = a["hold"].as_bool() {
                d.hold.store(on, Relaxed);
            }
            let mut finished = 0;
            d.jobs.lock().unwrap().retain(|j| {
                let s = j.state().status;
                finished += u32::from(s == Status::Done);
                !matches!(s, Status::Done | Status::Cancelled)
            });
            let generation = d.generation.load(Relaxed);
            static KEPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if KEPT.swap(generation, Relaxed) != generation {
                keep_queue(d)?;
            }
            let jobs: Vec<Value> = d.jobs.lock().unwrap().iter().map(|j| {
                let s = j.state();
                let (status, error) = match &s.status {
                    Status::Failed(e) => ("Failed".to_string(), Some(e.clone())),
                    other => (format!("{other:?}"), None),
                };
                json!({"id": j.id, "card": j.card, "ep": j.ep, "status": status, "error": error, "done": s.done, "total": s.total, "bytes": s.bytes})
            }).collect();
            json!({"jobs": jobs, "generation": generation, "finished": finished})
        }
        // the series on the phone, without 18+ ones while those sources are off
        "dlSeries" => {
            let m = mgr()?;
            let adult_on = Settings::load().adult_sources;
            let list = download::load_all(&downloads_dir()).into_iter().filter(|(_, s)| adult_on || !m.is_adult(&s.card.source));
            json!(list.map(|(dir, s)| {
                let eps: Vec<Value> = s.episodes.iter().map(|e| {
                    let (file, index) = (dir.join(&e.file), dir.join(format!("{}.m3u8", e.file)));
                    json!({
                        "season": e.season, "num": e.num, "label": e.label, "dub": e.dub, "url": e.source_url,
                        "file": e.file, "bytes": e.bytes, "path": if index.exists() { index } else { file },
                    })
                }).collect();
                let picture = Some(dir.join(download::POSTER)).filter(|p| p.exists());
                json!({"dir": dir.file_name().map(|n| n.to_string_lossy()), "card": s.card, "picture": picture, "episodes": eps})
            }).collect::<Vec<_>>())
        }
        "clearSessions" => {
            waku_core::http::clear_sessions();
            Value::Null
        }
        "settings" => json!(Settings::load()),
        "set" => {
            let mut v = json!(Settings::load());
            let key = str_of(a, "key");
            *v.get_mut(&key).context("unknown setting")? = a.get("value").cloned().unwrap_or(Value::Null);
            let s: Settings = serde_json::from_value(v)?;
            s.save();
            if key == "adult_sources" {
                reload();
            }
            json!(s)
        }
        // a newer version of the app: null when there is none
        "update" => {
            let found = release::newest(&Settings::load().update_repo, release::App::Android, &str_of(a, "current"))?;
            *UPDATE.lock().unwrap() = found.clone();
            json!(found)
        }
        // its file, once it is downloaded and checked
        "updateGet" => {
            let r = UPDATE.lock().unwrap().clone().context("no update")?;
            json!(release::download(&r, std::path::Path::new(&str_of(a, "dir")), &UPDATE_PROGRESS)?)
        }
        "updateProgress" => json!(*UPDATE_PROGRESS.lock().unwrap()),
        // newer scraping rules from GitHub, so a site redesign does not need a new APK
        "updateRules" => {
            let m = mgr()?;
            let found = waku_core::profile::check_remote_sources(m.http(), &Settings::load().update_repo)?;
            let changed = found.is_some();
            if let Some((text, _)) = found {
                waku_core::profile::apply_sources(&text, true)?;
                reload();
            }
            json!(changed)
        }
        _ => bail!("unknown op {op}"),
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_waku_app_Core_init(mut env: JNIEnv, _: JClass, dir: JString, browser: JObject) {
    let Ok(dir) = env.get_string(&dir).map(String::from) else { return };
    if let Some(s) = std::env::var("WAKU_UTC_OFFSET").ok().and_then(|s| s.parse().ok()) {
        waku_core::stats::UTC_OFFSET.store(s, std::sync::atomic::Ordering::Relaxed);
    }
    let _ = DIR.set(std::path::PathBuf::from(&dir));
    // SAFETY: called once from Application.onCreate, before any of our threads exist
    unsafe {
        std::env::set_var("XDG_CONFIG_HOME", format!("{dir}/config"));
        std::env::set_var("XDG_CACHE_HOME", format!("{dir}/cache"));
    }
    // the WebView's own cookie store survives restarts: no plain-text copy next to it
    waku_core::http::keep_sessions_in_memory();
    if let (Ok(vm), Ok(obj)) = (env.get_java_vm(), env.new_global_ref(browser)) {
        waku_core::http::set_browser(Box::new(WebView { vm, obj }));
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_waku_app_Core_call(mut env: JNIEnv, _: JClass, op: JString, args: JString) -> jstring {
    let op: String = env.get_string(&op).map(String::from).unwrap_or_default();
    let args: String = env.get_string(&args).map(String::from).unwrap_or_default();
    // a panic must not take the whole app down
    let r = std::panic::catch_unwind(|| {
        if MANAGER.read().unwrap().is_none() {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(reload);
        }
        dispatch(&op, &serde_json::from_str(&args).unwrap_or(Value::Null))
    });
    let out = match r {
        Ok(Ok(v)) => json!({"ok": v}),
        Ok(Err(e)) => json!({"error": format!("{e:#}")}),
        Err(_) => json!({"error": "internal error"}),
    };
    env.new_string(out.to_string()).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
}
