//! Episode downloads, for both apps: on the PC kept in `Downloads\<series>\` next to the program (or the folder
//! set in Settings), on the phone in the app's own storage.
//!
//! Each series folder has `series.json` (the card + the episodes on disk) and one file per episode:
//! `E05 Episode 5.ts` (HLS: segments joined, decrypted when AES-128, fake image headers cut off — the same
//! clean-up the player's HLS proxy does) or `.mp4` (plain files, fMP4 HLS). A download writes `<name>.part`
//! and renames it when complete, so a half-finished file never looks like an episode.
//!
//! Jobs run one at a time (an episode's segments 4 in parallel); the link is found exactly as for playing
//! (servers best first, the next one when a download fails, then the same episode on other sources).

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use crate::player::Candidate;
use crate::{AnimeCard, Episode, SourceManager, StreamRank};

/// What the two apps do differently.
#[derive(Clone)]
pub struct Host {
    /// rmp's `hlsproxy::decode_playlist` and `ts_start` (each app builds that file its own way)
    pub playlist: fn(&[u8]) -> Option<String>,
    pub ts_start: fn(&[u8]) -> usize,
    /// called whenever a job has changed
    pub changed: Arc<dyn Fn() + Send + Sync>,
    /// also write `<file>.m3u8`, a playlist of the pieces inside the file: ExoPlayer finds its way in joined
    /// segments only with one
    pub index: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SeriesFile {
    pub card: AnimeCard,
    pub episodes: Vec<DlEpisode>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DlEpisode {
    #[serde(default = "first_season")]
    pub season: u32,
    pub num: f32,
    pub label: String,
    #[serde(default)]
    pub dub: bool,
    /// file name inside the series folder
    pub file: String,
    pub bytes: u64,
    /// the episode page it came from
    pub source_url: String,
}

fn first_season() -> u32 {
    1
}

/// Where downloads go: the folder from Settings, else `Downloads` next to the program.
pub fn root(setting: &str) -> PathBuf {
    if !setting.trim().is_empty() {
        return PathBuf::from(setting.trim());
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
}

/// The series' picture, for when there is no internet.
pub const POSTER: &str = "poster.img";

/// A name Windows accepts for a file or folder.
pub fn safe_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { ' ' } else { c })
        .collect();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    // Android counts a name in bytes (255 at most), and a Thai letter is three of them
    let room = if cfg!(windows) { usize::MAX } else { 180 };
    let mut bytes = 0;
    let t: String = t.trim_end_matches(['.', ' ']).chars().take(90).take_while(|c| { bytes += c.len_utf8(); bytes <= room }).collect();
    if t.is_empty() { "anime".into() } else { t }
}

pub fn series_dir(root: &Path, card: &AnimeCard) -> PathBuf {
    root.join(safe_name(&card.title))
}

/// Every downloaded series (folders with a `series.json`), A–Z.
pub fn load_all(root: &Path) -> Vec<(PathBuf, SeriesFile)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let dir = e.path();
        if let Some(mut s) = load_series(&dir) {
            // forget episodes whose file was deleted by hand
            s.episodes.retain(|ep| dir.join(&ep.file).is_file());
            if !s.episodes.is_empty() {
                s.episodes.sort_by(|a, b| a.dub.cmp(&b.dub).then(a.num.partial_cmp(&b.num).unwrap_or(std::cmp::Ordering::Equal)));
                out.push((dir, s));
            }
        }
    }
    out.sort_by_key(|(_, s)| s.card.title.to_lowercase());
    out
}

pub fn load_series(dir: &Path) -> Option<SeriesFile> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("series.json")).ok()?).ok()
}

fn save_series(dir: &Path, s: &SeriesFile) -> Result<()> {
    std::fs::write(dir.join("series.json"), serde_json::to_string_pretty(s)?)?;
    Ok(())
}

/// Remove one episode (file + entry); the folder goes when it was the last one.
pub fn delete_episode(dir: &Path, file: &str) {
    let _ = std::fs::remove_file(dir.join(file));
    let _ = std::fs::remove_file(dir.join(format!("{file}.m3u8")));
    if let Some(mut s) = load_series(dir) {
        s.episodes.retain(|e| e.file != file);
        if s.episodes.is_empty() {
            let _ = std::fs::remove_file(dir.join("series.json"));
            let _ = std::fs::remove_file(dir.join(POSTER));
            let _ = std::fs::remove_dir(dir);
        } else {
            let _ = save_series(dir, &s);
        }
    }
}

fn ep_file_stem(ep: &Episode) -> String {
    let n = if ep.num.fract() == 0.0 { format!("E{:02}", ep.num as i64) } else { format!("E{}", ep.num) };
    // a page can list several seasons: their first episodes are different files
    let n = if ep.season > 1 { format!("S{}{n}", ep.season) } else { n };
    let dub = if ep.dub { " (Dub)" } else { "" };
    let label = ep.label.trim();
    let label = if label.is_empty() || label.chars().all(|c| c.is_ascii_digit()) { String::new() } else { format!(" {label}") };
    safe_name(&format!("{n}{dub}{label}"))
}

// ------------------------------------------------------------------ jobs

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Queued,
    Resolving,
    Downloading,
    Done,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct JobState {
    pub status: Status,
    /// pieces (segments) or bytes done / total; total 0 = unknown
    pub done: u64,
    pub total: u64,
    pub bytes: u64,
    pub server: String,
}

pub struct Job {
    pub id: u64,
    pub card: AnimeCard,
    pub ep: Episode,
    pub st: Mutex<JobState>,
    pub cancel: AtomicBool,
    /// nothing is fetched while this is set (no network, or one the user does not want to use)
    pub hold: Arc<AtomicBool>,
    pub host: Host,
}

impl Job {
    pub fn state(&self) -> JobState {
        self.st.lock().unwrap().clone()
    }
    fn set(&self, f: impl FnOnce(&mut JobState)) {
        f(&mut self.st.lock().unwrap());
        (self.host.changed)();
    }
    /// Waiting or under way.
    pub fn active(&self) -> bool {
        matches!(self.st.lock().unwrap().status, Status::Queued | Status::Resolving | Status::Downloading)
    }
    /// Waits while downloads are held; an error once the job is cancelled.
    fn go_on(&self) -> Result<()> {
        loop {
            if self.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            if !self.hold.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    pub fn fraction(&self) -> f32 {
        let s = self.state();
        if s.total == 0 { 0.0 } else { (s.done as f32 / s.total as f32).clamp(0.0, 1.0) }
    }
}

pub struct Downloader {
    host: Host,
    pub jobs: Mutex<Vec<Arc<Job>>>,
    pub hold: Arc<AtomicBool>,
    running: AtomicBool,
    next_id: AtomicU64,
    /// bumped whenever a download finishes (the Downloads page reloads its list then)
    pub generation: AtomicU64,
}

impl Downloader {
    pub fn new(host: Host) -> Arc<Self> {
        Arc::new(Self { host, jobs: Default::default(), hold: Default::default(), running: Default::default(), next_id: Default::default(), generation: Default::default() })
    }

    /// Queue an episode (ignored when it is already queued / downloading or on disk).
    pub fn enqueue(self: &Arc<Self>, mgr: Arc<SourceManager>, root: PathBuf, card: AnimeCard, ep: Episode) -> bool {
        {
            let jobs = self.jobs.lock().unwrap();
            if jobs.iter().any(|j| j.ep.url == ep.url && j.active()) {
                return false;
            }
        }
        let dir = series_dir(&root, &card);
        if load_series(&dir).is_some_and(|s| s.episodes.iter().any(|e| e.source_url == ep.url && dir.join(&e.file).is_file())) {
            return false;
        }
        let job = Arc::new(Job {
            id: self.next_id.fetch_add(1, Ordering::Relaxed) + 1,
            card,
            ep,
            st: Mutex::new(JobState { status: Status::Queued, done: 0, total: 0, bytes: 0, server: String::new() }),
            cancel: AtomicBool::new(false),
            hold: self.hold.clone(),
            host: self.host.clone(),
        });
        self.jobs.lock().unwrap().push(job);
        if !self.running.swap(true, Ordering::SeqCst) {
            let me = self.clone();
            std::thread::Builder::new()
                .name("downloads".into())
                .spawn(move || me.worker(mgr, root))
                .ok();
        }
        true
    }

    /// Is this episode queued / downloading? (for the episode list)
    pub fn active_for(&self, ep_url: &str) -> Option<Arc<Job>> {
        self.jobs.lock().unwrap().iter().find(|j| j.ep.url == ep_url && j.active()).cloned()
    }

    /// Is an episode being downloaded, or waiting for its turn?
    pub fn busy(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn cancel(&self, id: u64) {
        if let Some(j) = self.jobs.lock().unwrap().iter().find(|j| j.id == id) {
            j.cancel.store(true, Ordering::Relaxed);
            if j.state().status == Status::Queued {
                j.set(|s| s.status = Status::Cancelled);
            }
        }
    }

    /// Drop finished / failed / cancelled jobs from the list.
    pub fn clear_finished(&self) {
        self.jobs.lock().unwrap().retain(|j| j.active());
    }

    fn worker(self: Arc<Self>, mgr: Arc<SourceManager>, root: PathBuf) {
        loop {
            let next = self.jobs.lock().unwrap().iter().find(|j| j.state().status == Status::Queued).cloned();
            let Some(job) = next else {
                self.running.store(false, Ordering::SeqCst);
                // a job queued between the look and the flag: go on
                if self.jobs.lock().unwrap().iter().any(|j| j.state().status == Status::Queued) && !self.running.swap(true, Ordering::SeqCst) {
                    continue;
                }
                return;
            };
            let r = run_job(&mgr, &root, &job);
            job.set(|s| {
                s.status = match &r {
                    Ok(()) => Status::Done,
                    Err(_) if job.cancel.load(Ordering::Relaxed) => Status::Cancelled,
                    Err(e) => Status::Failed(format!("{e:#}").lines().next().unwrap_or("").to_string()),
                }
            });
            crate::http::note(&format!("download {} {}: {:?}", job.card.title, job.ep.label, r.as_ref().err()));
            self.generation.fetch_add(1, Ordering::Relaxed);
            (self.host.changed)();
        }
    }
}

fn run_job(mgr: &SourceManager, root: &Path, job: &Job) -> Result<()> {
    job.set(|s| s.status = Status::Resolving);
    job.go_on()?;
    let dir = series_dir(root, &job.card);
    let mut last = match try_source(mgr, &dir, job, &job.card.source, &job.ep.url) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    if given_up(job, &last) {
        return Err(last);
    }
    // the same episode on the other sources, as the player does
    job.set(|s| s.status = Status::Resolving);
    let Ok(mine) = mgr.detail(&job.card.source, &job.card.url) else { return Err(last) };
    let mut tried = 0;
    for alt in mgr.alternatives(&mine.title, &mine.source) {
        let Ok(other) = mgr.detail(&alt.card.source, &alt.card.url) else { continue };
        let Some(ep) = SourceManager::match_episode(&mine, &job.ep, &other) else { continue };
        match try_source(mgr, &dir, job, &other.source, &ep.url) {
            Ok(()) => return Ok(()),
            Err(e) if given_up(job, &e) => return Err(e),
            Err(e) => last = e,
        }
        tried += 1;
        if tried == 3 {
            break;
        }
    }
    Err(last)
}

/// No other link can help: cancelled, or the files cannot be written.
fn given_up(job: &Job, e: &anyhow::Error) -> bool {
    job.cancel.load(Ordering::Relaxed) || e.chain().any(|c| c.downcast_ref::<std::io::Error>().is_some_and(|i| i.kind() == std::io::ErrorKind::StorageFull))
}

fn try_source(mgr: &SourceManager, dir: &Path, job: &Job, source: &str, ep_url: &str) -> Result<()> {
    let (streams, _) = mgr.streams(source, ep_url)?;
    std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    let stem = ep_file_stem(&job.ep);
    let title = format!("{} — {}", job.card.title, job.ep.label);
    let mut last = anyhow!("no server gave a downloadable link");
    for mut st in streams {
        job.go_on()?;
        if st.rank == StreamRank::Unknown {
            if crate::http::browser().is_none() {
                continue;
            }
            match mgr.deepen(&st) {
                Some(d) => st = d,
                None => continue,
            }
        }
        if st.rank != StreamRank::Direct {
            continue; // yt-dlp hosts: not downloaded here
        }
        let v = crate::stream::pick_variant(&st.variants, "best").clone();
        for c in crate::player::candidates(&st, &v, &title).into_iter().filter(|c| c.direct).map(Candidate::with_session) {
            job.set(|s| {
                s.status = Status::Downloading;
                s.server = st.server.clone();
                s.done = 0;
                s.total = 0;
                s.bytes = 0;
            });
            match download(&c, dir, &stem, job) {
                Ok((file, bytes)) => {
                    let picture = dir.join(POSTER);
                    if let Some(u) = job.card.poster.as_ref().filter(|_| !picture.exists())
                        && let Ok(b) = client().get(u).header("User-Agent", crate::http::UA).send().and_then(|r| r.error_for_status()).and_then(|r| r.bytes())
                    {
                        let _ = std::fs::write(&picture, b);
                    }
                    let mut s = load_series(dir).unwrap_or(SeriesFile { card: job.card.clone(), episodes: vec![] });
                    s.card = job.card.clone();
                    s.episodes.retain(|e| e.source_url != job.ep.url && e.file != file);
                    s.episodes.push(DlEpisode { season: job.ep.season, num: job.ep.num, label: job.ep.label.clone(), dub: job.ep.dub, file, bytes, source_url: job.ep.url.clone() });
                    return save_series(dir, &s);
                }
                Err(e) if given_up(job, &e) => return Err(e),
                Err(e) => {
                    crate::http::note(&format!("download via {} failed: {e:#}", st.server));
                    last = e;
                }
            }
        }
    }
    Err(last)
}

// ------------------------------------------------------------------ HTTP

fn client() -> &'static reqwest::blocking::Client {
    static C: std::sync::OnceLock<reqwest::blocking::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(60)) // each wait, not the whole download
            .gzip(true)
            .pool_max_idle_per_host(8)
            .build()
            .expect("http client")
    })
}

fn request(c: &Candidate, url: &str) -> reqwest::blocking::RequestBuilder {
    let mut r = client().get(url).header("User-Agent", &c.user_agent).header("Accept", "*/*");
    if !c.referrer.is_empty() {
        r = r.header("Referer", &c.referrer);
    }
    for h in &c.headers {
        if let Some((k, v)) = h.split_once(':')
            && !k.trim().eq_ignore_ascii_case("user-agent")
        {
            r = r.header(k.trim(), v.trim());
        }
    }
    r
}

/// How long a download that was under way outlasts a lost connection (a phone changes networks all the time).
const PATIENCE: Duration = Duration::from_secs(120);

/// A playlist, key or segment; also ends when `stop` is set.
fn get_bytes(c: &Candidate, url: &str, job: &Job, stop: &AtomicBool) -> Result<(Vec<u8>, String)> {
    let mut since = Instant::now();
    let mut attempt = 0u64;
    loop {
        if job.hold.load(Ordering::Relaxed) {
            job.go_on()?;
            since = Instant::now();
        }
        if stop.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let (e, lost) = match request(c, url).send() {
            Ok(mut r) if r.status().is_success() => {
                let fin = r.url().to_string();
                let mut body = Vec::new();
                // (not `bytes()`: that has one timeout for the whole body, too short on a slow network)
                match r.read_to_end(&mut body) {
                    Ok(_) => return Ok((body, fin)),
                    Err(e) => (anyhow!("{e}"), true),
                }
            }
            Ok(r) => (anyhow!("HTTP {} for {url}", r.status()), false),
            Err(e) => (anyhow!("{e}"), true),
        };
        attempt += 1;
        let under_way = job.state().done > 0;
        if if lost && under_way { since.elapsed() > PATIENCE } else { attempt >= 3 } {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(400 * attempt.min(5)));
    }
}

pub fn join(base: &str, rel: &str) -> String {
    let rel = rel.trim();
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let (scheme, rest) = base.split_once("://").unwrap_or(("https", base));
    if let Some(r) = rel.strip_prefix("//") {
        return format!("{scheme}://{r}");
    }
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    if rel.starts_with('/') {
        return format!("{scheme}://{host}{rel}");
    }
    let path = rest[host_end..].split(['?', '#']).next().unwrap_or("/");
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "/",
    };
    format!("{scheme}://{host}{dir}{rel}")
}

fn attr(attrs: &str, key: &str) -> Option<String> {
    // KEY=value / KEY="value", comma separated outside quotes
    let mut rest = attrs;
    while !rest.is_empty() {
        let (k, after) = rest.split_once('=')?;
        let k = k.trim().trim_start_matches(',').trim();
        let (v, tail) = if let Some(q) = after.strip_prefix('"') {
            let end = q.find('"')?;
            (&q[..end], q[end + 1..].trim_start_matches(','))
        } else {
            let end = after.find(',').unwrap_or(after.len());
            (&after[..end], after[end..].trim_start_matches(','))
        };
        if k.eq_ignore_ascii_case(key) {
            return Some(v.to_string());
        }
        rest = tail;
    }
    None
}

// ------------------------------------------------------------------ download one link

/// Download `c` into `dir/stem.(ts|mp4)`; returns (file name, bytes).
fn download(c: &Candidate, dir: &Path, stem: &str, job: &Job) -> Result<(String, u64)> {
    let part = dir.join(format!("{stem}.part"));
    let r = fetch(c, &part, job).and_then(|(ext, bytes, index)| {
        let name = format!("{stem}.{ext}");
        if let Some(pieces) = index.filter(|_| job.host.index) {
            std::fs::write(dir.join(format!("{name}.m3u8")), index_of(&name, &pieces))?;
        }
        std::fs::rename(&part, dir.join(&name))?;
        Ok((name, bytes))
    });
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

/// Writes the video into `part`: the extension it should have, its size, and where its pieces are (HLS).
fn fetch(c: &Candidate, part: &Path, job: &Job) -> Result<(&'static str, u64, Option<Vec<Piece>>)> {
    let hls = |pl: &str, base: &str| download_hls(c, pl, base, part, job).map(|(ext, bytes, pieces)| (ext, bytes, Some(pieces)));
    let lower = c.url.to_lowercase();
    let path = lower.split('?').next().unwrap_or("");
    if c.force_hls || path.ends_with(".m3u8") {
        let (body, fin) = get_bytes(c, &c.url, job, &job.cancel)?;
        return hls(&(job.host.playlist)(&body).ok_or_else(|| anyhow!("the link is not a playlist"))?, &fin);
    }
    // a plain file — or a playlist without the extension
    let mut resp = request(c, &c.url).send()?;
    if !resp.status().is_success() {
        bail!("HTTP {} for {}", resp.status(), c.url);
    }
    let fin = resp.url().to_string();
    let total = resp.content_length().unwrap_or(0);
    let mut head = vec![0u8; 0];
    let mut buf = vec![0u8; 256 * 1024];
    // look at the start: a playlist is small text
    while head.len() < 8192 {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    if total < 4 << 20 && head.iter().take(512).all(|b| *b != 0) {
        resp.read_to_end(&mut head)?;
        if let Some(pl) = (job.host.playlist)(&head) {
            return hls(&pl, &fin);
        }
    }
    let ext = if lower.contains(".mkv") { "mkv" } else if lower.contains(".webm") { "webm" } else { "mp4" };
    let mut f = std::fs::File::create(part)?;
    f.write_all(&head)?;
    let mut done = head.len() as u64;
    let show = |done| {
        job.set(|s| {
            s.total = total;
            s.done = done;
            s.bytes = done;
        })
    };
    show(done);
    let mut last = Instant::now(); // when something came in
    loop {
        if job.hold.load(Ordering::Relaxed) {
            job.go_on()?;
            last = Instant::now();
        }
        if job.cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        match resp.read(&mut buf) {
            Ok(n) if n > 0 => {
                f.write_all(&buf[..n])?;
                done += n as u64;
                last = Instant::now();
                show(done);
            }
            Ok(_) if total == 0 || done >= total => break,
            // broke off: go on from the same place
            _ => {
                if last.elapsed() > PATIENCE {
                    bail!("the download stopped early ({done} of {total} bytes)");
                }
                std::thread::sleep(Duration::from_secs(1));
                if let Ok(r) = request(c, &c.url).header("Range", format!("bytes={done}-")).send() {
                    let here = r.headers().get("content-range").and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with(&format!("bytes {done}-")));
                    if !here {
                        bail!("the download stopped early ({done} of {total} bytes, then HTTP {})", r.status());
                    }
                    resp = r;
                }
            }
        }
    }
    Ok((ext, done, None))
}

/// One piece inside the joined file.
struct Piece {
    bytes: u64,
    /// seconds; None: the init segment of an fMP4 stream
    secs: Option<f64>,
    /// the clock starts anew here (an advertisement was put in)
    jump: bool,
}

/// An HLS playlist of a joined file's pieces.
fn index_of(name: &str, pieces: &[Piece]) -> String {
    let uri: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let longest = pieces.iter().filter_map(|p| p.secs).fold(1.0, f64::max).ceil();
    let mut out = format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{longest}\n#EXT-X-PLAYLIST-TYPE:VOD\n");
    let mut at = 0;
    for p in pieces {
        if p.jump {
            out += "#EXT-X-DISCONTINUITY\n";
        }
        out += &match p.secs {
            None => format!("#EXT-X-MAP:URI=\"{uri}\",BYTERANGE=\"{}@{at}\"\n", p.bytes),
            Some(s) => format!("#EXTINF:{s},\n#EXT-X-BYTERANGE:{}@{at}\n{uri}\n", p.bytes),
        };
        at += p.bytes;
    }
    out + "#EXT-X-ENDLIST\n"
}

struct Seg {
    url: String,
    /// AES-128 key URL + IV (None = from the sequence number)
    key: Option<(String, Option<[u8; 16]>)>,
    seq: u64,
    secs: f64,
    jump: bool,
}

fn parse_iv(s: &str) -> Option<[u8; 16]> {
    let h = s.trim().trim_start_matches("0x").trim_start_matches("0X");
    if h.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn download_hls(c: &Candidate, pl: &str, base: &str, part: &Path, job: &Job) -> Result<(&'static str, u64, Vec<Piece>)> {
    let (mut pl, mut base) = (pl.to_string(), base.to_string());
    // master playlist: the sharpest variant
    if pl.contains("#EXT-X-STREAM-INF") {
        // (picture and sound in separate files cannot be joined: another server then)
        if pl.lines().any(|l| l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO") && l.contains("URI=")) {
            bail!("the sound is a separate stream");
        }
        let mut best: Option<(u64, String)> = None;
        let mut attrs: Option<String> = None;
        for line in pl.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if let Some(a) = line.strip_prefix("#EXT-X-STREAM-INF:") {
                attrs = Some(a.to_string());
            } else if !line.starts_with('#')
                && let Some(a) = attrs.take()
            {
                let h = attr(&a, "RESOLUTION").and_then(|r| r.split(['x', 'X']).nth(1).and_then(|h| h.parse::<u64>().ok())).unwrap_or(0);
                let bw = attr(&a, "BANDWIDTH").and_then(|b| b.parse::<u64>().ok()).unwrap_or(0);
                let score = h * 1_000_000_000 + bw;
                if best.as_ref().is_none_or(|b| score > b.0) {
                    best = Some((score, join(&base, line)));
                }
            }
        }
        let (_, u) = best.ok_or_else(|| anyhow!("empty master playlist"))?;
        let (body, fin) = get_bytes(c, &u, job, &job.cancel)?;
        pl = (job.host.playlist)(&body).ok_or_else(|| anyhow!("variant is not a playlist"))?;
        base = fin;
    }
    let mut segs: Vec<Seg> = Vec::new();
    let mut key: Option<(String, Option<[u8; 16]>)> = None;
    let mut init: Option<String> = None;
    let mut seq: u64 = 0;
    let (mut secs, mut jump) = (0.0, false);
    for line in pl.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(v) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = v.trim().parse().unwrap_or(0);
        } else if let Some(a) = line.strip_prefix("#EXT-X-KEY:") {
            let method = attr(a, "METHOD").unwrap_or_default();
            key = match method.as_str() {
                "NONE" | "" => None,
                "AES-128" => Some((join(&base, &attr(a, "URI").ok_or_else(|| anyhow!("key without URI"))?), attr(a, "IV").and_then(|v| parse_iv(&v)))),
                m => bail!("encrypted stream ({m}) cannot be downloaded"),
            };
        } else if let Some(a) = line.strip_prefix("#EXT-X-MAP:") {
            init = attr(a, "URI").map(|u| join(&base, &u));
        } else if let Some(v) = line.strip_prefix("#EXTINF:") {
            secs = v.split(',').next().and_then(|v| v.trim().parse().ok()).unwrap_or(0.0);
        } else if line == "#EXT-X-DISCONTINUITY" {
            jump = true;
        } else if line.starts_with("#EXT-X-BYTERANGE") {
            bail!("a stream of byte ranges cannot be downloaded");
        } else if !line.starts_with('#') {
            segs.push(Seg { url: join(&base, line), key: key.clone(), seq, secs, jump: std::mem::take(&mut jump) });
            seq += 1;
        }
    }
    if segs.is_empty() {
        bail!("the playlist has no segments");
    }
    let mut f = std::io::BufWriter::new(std::fs::File::create(part)?);
    let mut pieces = Vec::with_capacity(segs.len() + 1);
    let mut written: u64 = 0;
    if let Some(u) = &init {
        let (b, _) = get_bytes(c, u, job, &job.cancel)?;
        f.write_all(&b)?;
        written += b.len() as u64;
        pieces.push(Piece { bytes: written, secs: None, jump: false });
    }
    job.set(|s| {
        s.total = segs.len() as u64;
        s.done = 0;
    });

    // 4 downloaders, one writer (in order); at most 16 finished pieces wait in memory
    let next = AtomicUsize::new(0);
    let ready: (Mutex<BTreeMap<usize, Result<Vec<u8>>>>, Condvar) = Default::default();
    let written_upto = AtomicUsize::new(0);
    let keys: Mutex<HashMap<String, Vec<u8>>> = Default::default();
    let stop = AtomicBool::new(false);
    let fmp4 = init.is_some();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    // do not run too far ahead of the writer
                    if next.load(Ordering::Relaxed) >= written_upto.load(Ordering::Relaxed) + 16 {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(s) = segs.get(i) else { return };
                    let r = fetch_segment(c, s, &keys, fmp4, job, &stop).with_context(|| format!("piece {}", i + 1));
                    ready.0.lock().unwrap().insert(i, r);
                    ready.1.notify_all();
                }
            });
        }
        let mut write = || -> Result<()> {
            for (i, seg) in segs.iter().enumerate() {
                let data = {
                    let mut g = ready.0.lock().unwrap();
                    loop {
                        if let Some(d) = g.remove(&i) {
                            break d?;
                        }
                        if job.cancel.load(Ordering::Relaxed) {
                            bail!("cancelled");
                        }
                        g = ready.1.wait_timeout(g, Duration::from_millis(300)).unwrap().0;
                    }
                };
                f.write_all(&data)?;
                written += data.len() as u64;
                pieces.push(Piece { bytes: data.len() as u64, secs: Some(seg.secs), jump: seg.jump });
                written_upto.store(i + 1, Ordering::Relaxed);
                job.set(|s| {
                    s.done = i as u64 + 1;
                    s.bytes = written;
                });
            }
            Ok(f.flush()?)
        };
        let r = write();
        stop.store(true, Ordering::Relaxed); // before the scope waits for the downloaders
        r
    })?;
    Ok((if fmp4 { "mp4" } else { "ts" }, written, pieces))
}

fn fetch_segment(c: &Candidate, s: &Seg, keys: &Mutex<HashMap<String, Vec<u8>>>, fmp4: bool, job: &Job, stop: &AtomicBool) -> Result<Vec<u8>> {
    let (mut d, _) = get_bytes(c, &s.url, job, stop)?;
    if let Some((ku, iv)) = &s.key {
        let k = {
            let cached = keys.lock().unwrap().get(ku).cloned();
            match cached {
                Some(k) => k,
                None => {
                    let (k, _) = get_bytes(c, ku, job, stop)?;
                    keys.lock().unwrap().insert(ku.clone(), k.clone());
                    k
                }
            }
        };
        if k.len() != 16 {
            bail!("bad key ({} bytes)", k.len());
        }
        let iv = iv.unwrap_or_else(|| {
            let mut b = [0u8; 16];
            b[8..].copy_from_slice(&s.seq.to_be_bytes());
            b
        });
        use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
        let dec = cbc::Decryptor::<aes::Aes128>::new_from_slices(&k, &iv).map_err(|e| anyhow!("{e}"))?;
        let n = dec.decrypt_padded_mut::<Pkcs7>(&mut d).map_err(|_| anyhow!("could not decrypt a piece"))?.len();
        d.truncate(n);
    }
    if !fmp4 {
        // fake image header in front of the MPEG-TS data
        let off = (job.host.ts_start)(&d);
        if off > 0 {
            d.drain(..off);
        }
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_join() {
        assert_eq!(safe_name("Re:Zero / S2?"), "Re Zero S2");
        assert_eq!(join("https://h.com/a/b.m3u8?x=1", "s/1.ts"), "https://h.com/a/s/1.ts");
        assert_eq!(join("https://h.com/a/b.m3u8", "/o/1.ts"), "https://h.com/o/1.ts");
        assert_eq!(attr(r#"METHOD=AES-128,URI="k.bin",IV=0x01"#, "URI").as_deref(), Some("k.bin"));
        let e = Episode { season: 1, num: 5.0, label: "Episode 5".into(), url: String::new(), dub: false };
        assert_eq!(ep_file_stem(&e), "E05 Episode 5");
        assert_eq!(ep_file_stem(&Episode { season: 2, ..e }), "S2E05 Episode 5");
        assert_eq!(parse_iv("0x000102030405060708090a0b0c0d0e0f").unwrap()[15], 15);
    }
    fn job(index: bool) -> Job {
        Job {
            id: 1,
            card: AnimeCard { source: String::new(), url: String::new(), title: "t".into(), poster: None, badge: None },
            ep: Episode { season: 1, num: 1.0, label: String::new(), url: String::new(), dub: false },
            st: Mutex::new(JobState { status: Status::Downloading, done: 0, total: 0, bytes: 0, server: String::new() }),
            cancel: Default::default(),
            hold: Default::default(),
            host: Host {
                playlist: |b| String::from_utf8(b.to_vec()).ok().filter(|t| t.starts_with("#EXTM3U")),
                ts_start: |d| d.iter().position(|b| *b == 0x47).unwrap_or(0),
                changed: Arc::new(|| ()),
                index,
            },
        }
    }

    /// A server whose every answer to a first request for `cut` breaks off half-way.
    fn server(files: HashMap<&'static str, Vec<u8>>, cut: &'static str) -> String {
        use std::io::{BufRead, BufReader};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut seen = false;
            for s in l.incoming().flatten() {
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines().map_while(|l| l.ok()).take_while(|l| !l.is_empty());
                let path = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or("").to_string();
                let from: Option<usize> = lines.filter_map(|l| l.to_lowercase().strip_prefix("range: bytes=")?.trim_end_matches('-').parse().ok()).last();
                let mut s = s;
                let Some(body) = files.get(path.as_str()) else {
                    let _ = write!(s, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let rest = &body[from.unwrap_or(0)..];
                let head = from.map_or("200 OK".to_string(), |f| format!("206 Partial Content\r\nContent-Range: bytes {f}-{}/{}", body.len() - 1, body.len()));
                let _ = write!(s, "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let half = path == cut && !std::mem::replace(&mut seen, true);
                let _ = s.write_all(if half { &rest[..rest.len() / 2] } else { rest });
            }
        });
        base
    }

    fn link(url: String) -> Candidate {
        Candidate {
            url, referrer: String::new(), user_agent: "test".into(), force_hls: false, headers: vec![], direct: true, title: String::new(),
            source: String::new(), server: String::new(), height: None, variants: vec![],
        }
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("waku-dl-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn hls_is_joined_with_an_index() {
        let ts = |n: u8, len: usize| [vec![0x47], vec![n; len]].concat();
        let pl = "#EXTM3U\n#EXTINF:4.5,\na.ts\n#EXTINF:6,\nb.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\nc.ts\n#EXT-X-ENDLIST";
        let base = server(
            HashMap::from([
                ("/m.m3u8", b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,RESOLUTION=1x360\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2,RESOLUTION=1x720\nhigh.m3u8".to_vec()),
                ("/high.m3u8", pl.into()),
                ("/a.ts", [b"img".to_vec(), ts(1, 99)].concat()), // a fake picture header
                ("/b.ts", ts(2, 199)),
                ("/c.ts", ts(3, 49)),
            ]),
            "/b.ts",
        );
        let d = folder("hls");
        let (name, bytes) = download(&link(format!("{base}/m.m3u8")), &d, "E01 ตอน #1", &job(true)).unwrap();
        assert_eq!((name.as_str(), bytes), ("E01 ตอน #1.ts", 350));
        assert_eq!(std::fs::read(d.join(&name)).unwrap(), [ts(1, 99), ts(2, 199), ts(3, 49)].concat());
        let uri = "E01%20%E0%B8%95%E0%B8%AD%E0%B8%99%20%231.ts";
        assert_eq!(
            std::fs::read_to_string(d.join(format!("{name}.m3u8"))).unwrap(),
            format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:6\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXTINF:4.5,\n#EXT-X-BYTERANGE:100@0\n{uri}\n#EXTINF:6,\n#EXT-X-BYTERANGE:200@100\n{uri}\n#EXT-X-DISCONTINUITY\n#EXTINF:2,\n#EXT-X-BYTERANGE:50@300\n{uri}\n#EXT-X-ENDLIST\n")
        );
        // a missing piece fails the download and leaves nothing behind
        let gone = server(HashMap::from([("/x.m3u8", b"#EXTM3U\n#EXTINF:4,\nnone.ts".to_vec())]), "");
        assert!(download(&link(format!("{gone}/x.m3u8")), &d, "E02", &job(true)).unwrap_err().root_cause().to_string().contains("404"));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_cut_off_file_goes_on() {
        let film: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
        let base = server(HashMap::from([("/f.mp4", film.clone())]), "/f.mp4");
        let d = folder("mp4");
        let (name, bytes) = download(&link(format!("{base}/f.mp4")), &d, "E01", &job(false)).unwrap();
        assert_eq!((name.as_str(), bytes), ("E01.mp4", 5_000_000));
        assert!(std::fs::read(d.join(&name)).unwrap() == film);
        // cancelled: nothing stays
        let j = job(false);
        j.cancel.store(true, Ordering::Relaxed);
        assert!(download(&link(format!("{base}/f.mp4")), &d, "E02", &j).is_err());
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }
}
