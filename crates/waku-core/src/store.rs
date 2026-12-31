//! Settings, "My List" and watch history, saved as JSON in the config folder.

use crate::model::AnimeCard;
use crate::profile::config_dir;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn load<T: DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(config_dir().join(name))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub(crate) fn load_json<T: DeserializeOwned + Default>(name: &str) -> T {
    load(name)
}

pub(crate) fn save_json<T: Serialize>(name: &str, v: &T) {
    save(name, v)
}

fn save<T: Serialize>(name: &str, v: &T) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(t) = serde_json::to_string_pretty(v) {
        let tmp: PathBuf = dir.join(format!("{name}.tmp"));
        if std::fs::write(&tmp, t).is_ok() {
            let _ = std::fs::rename(&tmp, dir.join(name));
        }
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// best | worst | 1080p | 720p …
    pub quality: String,
    /// mpv (default), a full path, or another player such as vlc.
    pub player_cmd: String,
    /// Source shown on the home page.
    pub home_source: String,
    /// When every server of a source fails, try the same episode on other sources.
    pub auto_failover: bool,
    /// Preferred order for failover (source ids). Missing ids go last.
    pub source_order: Vec<String>,
    pub ui_scale: f32,
    /// UI language: "en" (default) or "th".
    pub language: String,
    /// Which title to show when metadata is known: "english" (default) | "romaji" | "site".
    pub title_lang: String,
    /// Look titles up on AniList / Kitsu / Jikan (covers, banners, episode titles).
    pub fetch_meta: bool,
    /// Show 18+ titles in On Air.
    pub show_adult: bool,
    /// "builtin" (rmp inside the window, default) or "external" (`player_cmd`).
    pub player: String,
    /// Built-in player: "auto" (libmpv, else the native engine) | "mpv" | "native".
    pub engine: String,
    /// Built-in player: hardware decoding ("auto-safe", "d3d11va", "nvdec", "no" …).
    pub hwdec: String,
    pub volume: f64,
    pub muted: bool,
    pub sub_delay: f64,
    pub sub_scale: f64,
    pub sub_pos: f64,
    pub sub_file_style: bool,
    pub deband: bool,
    /// "auto" (speaker layout of the device) or "stereo"
    pub audio_channels: String,
    /// bitstream to an AV receiver, e.g. "ac3,eac3,truehd,dts-hd" ("" = off)
    pub audio_passthrough: String,
    /// "fast" | "balanced" | "high"
    pub video_quality: String,
    /// preferred audio / subtitle languages ("Japanese", "Thai" …; sub "off" = start without)
    pub audio_langs: String,
    pub sub_langs: String,
    pub autoplay_next: bool,
    /// Jump over openings / endings by themselves (AniSkip times); the "Skip" button shows either way.
    pub auto_skip: bool,
    /// Where downloads go ("" = `Downloads` next to the program).
    pub download_dir: String,
    /// Discord Rich Presence ("Watching …"), with the Discord application id whose name it shows
    pub discord_presence: bool,
    pub discord_app_id: String,
    /// name shown to the others in a watch party
    pub party_name: String,
    /// ntfy server for internet watch parties ("" = https://ntfy.sh; a self-hosted ntfy works too)
    pub party_server: String,
    /// GitHub repository the app updates and the sources' rules come from ("owner/repo")
    pub update_repo: String,
    /// look for a new version of the app on start
    pub check_updates: bool,
    /// 18+ (hentai) sources: off unless the user turned them on (and said they are 18 or older)
    pub adult_sources: bool,
    /// take new sources rules from the repository by themselves (when sources.toml was not edited by hand)
    pub auto_update_sources: bool,
    /// Resume episodes from where they were left.
    pub resume: bool,
    /// friends see what is being watched
    pub share_watching: bool,
    /// keep nothing about what is watched or searched
    pub incognito: bool,
    /// Latest searches, newest first (shown as shortcuts on the Search page).
    pub recent_searches: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quality: "best".into(),
            player_cmd: "mpv".into(),
            home_source: "waku".into(),
            auto_failover: true,
            source_order: Vec::new(),
            ui_scale: 1.0,
            language: "en".into(),
            title_lang: "english".into(),
            fetch_meta: true,
            show_adult: false,
            player: "builtin".into(),
            engine: "auto".into(),
            hwdec: "auto-safe".into(),
            volume: 100.0,
            muted: false,
            sub_delay: 0.0,
            sub_scale: 1.0,
            sub_pos: 100.0,
            sub_file_style: true,
            deband: true,
            audio_channels: "auto".into(),
            audio_passthrough: String::new(),
            video_quality: "balanced".into(),
            audio_langs: String::new(),
            sub_langs: "Thai, English".into(),
            autoplay_next: true,
            auto_skip: true,
            download_dir: String::new(),
            discord_presence: false,
            discord_app_id: String::new(),
            party_name: String::new(),
            party_server: String::new(),
            update_repo: "sapph1rer/waku-app".into(),
            check_updates: true,
            adult_sources: false,
            auto_update_sources: true,
            resume: true,
            share_watching: false,
            incognito: false,
            recent_searches: Vec::new(),
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        load("settings.json")
    }
    pub fn save(&self) {
        save("settings.json", self)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub card: AnimeCard,
    pub ep_num: f32,
    pub ep_label: String,
    pub ep_url: String,
    pub when: u64,
    /// the Thai-dub track (not the subbed one)
    #[serde(default)]
    pub dub: bool,
    /// where the built-in player stopped (seconds) and the episode length (0 = unknown)
    #[serde(default)]
    pub pos: f64,
    #[serde(default)]
    pub dur: f64,
}

/// Resume points per episode URL (built-in player).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Progress {
    pub pos: f64,
    pub dur: f64,
    pub when: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub my_list: Vec<AnimeCard>,
    pub history: Vec<HistoryEntry>,
    /// episode url -> how far it was watched
    pub progress: BTreeMap<String, Progress>,
    /// when something was added or taken away, so that another device can tell "removed" from "never had it":
    /// `l:` + series url (My List), `h:` + series url (history entry removed), `p:` + episode url (mark removed)
    pub stamps: BTreeMap<String, u64>,
    /// small things an app keeps with the library (My List status and groups); the newest value wins
    pub notes: BTreeMap<String, Note>,
    /// what the account's server has of this (see `account.rs`)
    pub sync: SyncState,
    /// this device's name in the watch time it counts (see `stats.rs`)
    pub device: String,
    /// where the counting is: episode, position, when
    #[serde(skip)]
    pub(crate) counting: Option<(String, f64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub value: serde_json::Value,
    pub when: u64,
}

/// Kept inside the library file: if that file is ever lost, this is lost too and the next sync fetches everything
/// instead of uploading an empty library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncState {
    pub user: String,
    pub version: u64,
    /// hash of what was uploaded last
    pub sent: String,
    pub when: u64,
}

impl Library {
    pub fn load() -> Self {
        let mut l: Library = load("library.json");
        let n = l.history.len();
        l.dedupe_history();
        if l.history.len() != n {
            l.save();
        }
        l
    }
    pub fn save(&self) {
        save("library.json", self)
    }

    pub fn in_list(&self, url: &str) -> bool {
        self.my_list.iter().any(|c| c.url == url)
    }

    pub fn toggle_list(&mut self, card: &AnimeCard) {
        if let Some(i) = self.my_list.iter().position(|c| c.url == card.url) {
            self.my_list.remove(i);
        } else {
            self.my_list.insert(0, card.clone());
        }
        self.stamp("l:", &card.url);
        self.save();
    }

    /// A series page brought its picture: cards saved without one (history, My List) get it.
    pub fn fill_poster(&mut self, url: &str, poster: &str) -> bool {
        let mut changed = false;
        for c in self.history.iter_mut().map(|h| &mut h.card).chain(self.my_list.iter_mut()) {
            if c.url == url && c.poster.as_deref() != Some(poster) && c.poster.is_none() {
                c.poster = Some(poster.to_string());
                changed = true;
            }
        }
        if changed {
            self.save();
        }
        changed
    }

    /// Record a watched episode (one entry per anime title, newest first).
    pub fn watched(&mut self, card: &AnimeCard, ep_num: f32, ep_label: &str, ep_url: &str, dub: bool) {
        // one entry per show, whichever site it was watched on; a card without a picture keeps the one it had
        let mut card = card.clone();
        if card.poster.is_none() {
            card.poster = self
                .history
                .iter()
                .find(|h| h.card.url == card.url)
                .and_then(|h| h.card.poster.clone())
                .or_else(|| self.my_list.iter().find(|c| c.url == card.url).and_then(|c| c.poster.clone()));
        }
        self.history.retain(|h| h.card.url != card.url && !crate::text::same_show(&h.card.title, &card.title));
        self.history.insert(
            0,
            HistoryEntry {
                card,
                ep_num,
                ep_label: ep_label.into(),
                ep_url: ep_url.into(),
                when: now(),
                dub,
                pos: 0.0,
                dur: 0.0,
            },
        );
        self.history.truncate(200);
        self.save();
    }

    /// Remember the position of an episode (saved by the caller with `save`, it changes often).
    pub fn set_progress(&mut self, ep_url: &str, pos: f64, dur: f64, ended: bool) {
        self.set_progress_at(ep_url, pos, dur, ended, now());
    }

    pub(crate) fn set_progress_at(&mut self, ep_url: &str, pos: f64, dur: f64, ended: bool, t: u64) {
        let done = |l: &Self| l.fraction(ep_url).is_some_and(|f| f >= 0.9);
        let before = done(self);
        self.put_progress(ep_url, if ended || (dur > 0.0 && dur - pos < 30.0) { dur } else { pos }, dur, t);
        self.count(ep_url, pos, !before && done(self), t);
    }

    fn put_progress(&mut self, ep_url: &str, pos: f64, dur: f64, when: u64) {
        self.progress.insert(ep_url.to_string(), Progress { pos, dur, when });
        if let Some(h) = self.history.iter_mut().find(|h| h.ep_url == ep_url) {
            h.pos = pos;
            h.dur = dur;
        }
        self.shrink();
    }

    /// Keep the file small: the newest 2000 episodes and 3000 stamps.
    fn shrink(&mut self) {
        fn newest<T>(m: &mut BTreeMap<String, T>, max: usize, when: impl Fn(&T) -> u64) {
            if m.len() > max {
                let mut v: Vec<(u64, String)> = m.iter().map(|(k, x)| (when(x), k.clone())).collect();
                v.sort_by(|a, b| b.cmp(a));
                for (_, k) in v.into_iter().skip(max) {
                    m.remove(&k);
                }
            }
        }
        newest(&mut self.progress, 2000, |p| p.when);
        newest(&mut self.stamps, 3000, |t| *t);
    }

    fn stamp(&mut self, kind: &str, url: &str) {
        self.stamps.insert(format!("{kind}{url}"), now());
    }

    /// Set a note; `Null` removes it on every device. Saved by the caller.
    pub fn note(&mut self, key: &str, value: serde_json::Value) {
        self.notes.insert(key.into(), Note { value, when: now() });
    }

    /// Settings that follow the user to other devices: notes `set:<name>`. What only fits one device (sound, window,
    /// notifications) and the 18+ switch stay where they were set.
    const SHARED: [&str; 11] =
        ["language", "title_lang", "fetch_meta", "auto_skip", "autoplay_next", "auto_failover", "resume", "audio_langs", "sub_langs", "sub_scale", "share_watching"];

    /// Notes the settings changed on this device since the last time.
    pub fn note_settings(&mut self, s: &Settings) {
        let (now_set, default) = (serde_json::json!(s), serde_json::json!(Settings::default()));
        for k in Self::SHARED {
            let key = format!("set:{k}");
            match self.notes.get(&key) {
                Some(n) if n.value == now_set[k] => {}
                Some(_) => self.note(&key, now_set[k].clone()),
                // first time: whatever the account already has goes first, and a choice goes before a default
                None => drop(self.notes.insert(key, Note { value: now_set[k].clone(), when: (now_set[k] != default[k]) as u64 })),
            }
        }
    }

    /// Takes over what another device set. True when something changed.
    pub fn apply_settings(&self, s: &mut Settings) -> bool {
        let old = serde_json::json!(s);
        let mut v = old.clone();
        for k in Self::SHARED {
            if let Some(n) = self.notes.get(&format!("set:{k}")) {
                v[k] = n.value.clone();
            }
        }
        match serde_json::from_value(v.clone()) {
            Ok(new) if v != old => {
                *s = new;
                true
            }
            _ => false,
        }
    }

    /// Where a My List show stands (watching, plan, done, hold); until one is picked it follows History.
    pub fn status(&self, url: &str) -> &str {
        let picked = self.notes.get(&format!("status:{url}")).and_then(|n| n.value.as_str());
        picked.unwrap_or(if self.history.iter().any(|h| h.card.url == url) { "watching" } else { "plan" })
    }

    /// Every show the user watched or saved (page, title), most recent first, without the sources `skip` names.
    pub fn known_shows(&self, skip: impl Fn(&str) -> bool) -> Vec<(String, String)> {
        let mut seen = std::collections::HashSet::new();
        let cards = self.history.iter().map(|h| &h.card).chain(&self.my_list);
        cards.filter(|c| !skip(&c.source) && seen.insert(&c.url)).map(|c| (c.url.clone(), c.title.clone())).collect()
    }

    /// The user's groups of My List shows (name, page addresses), in the order they were made.
    pub fn groups(&self) -> Vec<(String, Vec<String>)> {
        let mut all: Vec<_> = self.notes.iter().filter_map(|(k, n)| Some((k.strip_prefix("group:")?, n.value.as_object()?))).collect();
        all.sort_by_key(|(name, g)| (g.get("made").and_then(|m| m.as_u64()), *name));
        let urls = |g: &serde_json::Map<String, serde_json::Value>| g.get("urls").and_then(|u| u.as_array()).into_iter().flatten().filter_map(|u| u.as_str().map(String::from)).collect();
        all.into_iter().map(|(name, g)| (name.to_string(), urls(g))).collect()
    }

    /// These change notes: saved by the caller.
    pub fn create_group(&mut self, name: &str) {
        if self.groups().iter().all(|g| g.0 != name) {
            let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            self.note(&format!("group:{name}"), serde_json::json!({ "urls": [], "made": made }));
        }
    }

    pub fn put_in_group(&mut self, name: &str, url: &str, inside: bool) {
        let key = format!("group:{name}");
        let Some(mut g) = self.notes.get(&key).map(|n| n.value.clone()) else { return };
        let Some(urls) = g.get_mut("urls").and_then(|u| u.as_array_mut()) else { return };
        urls.retain(|u| u != url);
        if inside {
            urls.push(url.into());
        }
        self.note(&key, g);
    }

    /// Keeps its place and its shows.
    pub fn rename_group(&mut self, from: &str, to: &str) {
        let Some(g) = self.notes.get(&format!("group:{from}")).map(|n| n.value.clone()).filter(|_| from != to) else { return };
        self.note(&format!("group:{to}"), g);
        self.note(&format!("group:{from}"), serde_json::Value::Null);
    }

    /// Marked by hand: these episodes were watched to the end (somewhere else, perhaps), or were not watched at all.
    /// Saved by the caller.
    pub fn mark(&mut self, ep_urls: &[String], seen: bool) {
        if seen {
            for u in ep_urls {
                let dur = self.progress.get(u).map(|p| p.dur).filter(|d| *d > 0.0).unwrap_or(24.0 * 60.0); // not known yet: a usual one
                self.put_progress(u, dur, dur, now());
            }
        } else {
            for u in ep_urls.iter().filter(|u| self.progress.contains_key(*u)).cloned().collect::<Vec<_>>() {
                self.progress.remove(&u);
                self.stamp("p:", &u);
            }
            self.forget(|h| ep_urls.contains(&h.ep_url));
        }
    }

    /// Where to start an episode: the saved position unless it was (almost) finished.
    pub fn resume_point(&self, ep_url: &str) -> f64 {
        match self.progress.get(ep_url) {
            Some(p) if p.pos > 15.0 && (p.dur <= 0.0 || p.dur - p.pos > 30.0) => p.pos - 3.0,
            _ => 0.0,
        }
    }

    /// How much of an episode was watched (0..=1), from the player's saved position.
    pub fn fraction(&self, ep_url: &str) -> Option<f32> {
        self.progress.get(ep_url).filter(|p| p.dur > 0.0).map(|p| (p.pos / p.dur).clamp(0.0, 1.0) as f32)
    }

    pub fn last_watched(&self, url: &str, title: &str) -> Option<&HistoryEntry> {
        self.history.iter().find(|h| h.card.url == url).or_else(|| self.history.iter().find(|h| crate::text::same_show(&h.card.title, title)))
    }

    /// Forget a show's history entry (it was recorded but never really played).
    pub fn unwatch(&mut self, ep_url: &str) {
        if self.forget(|h| h.ep_url == ep_url) {
            self.save();
        }
    }

    /// Take these entries out of the history, on the account's other devices too.
    fn forget(&mut self, which: impl Fn(&HistoryEntry) -> bool) -> bool {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.history).into_iter().partition(|h| which(h));
        self.history = kept;
        for h in &gone {
            self.stamp("h:", &h.card.url);
        }
        !gone.is_empty()
    }

    pub fn clear_history(&mut self) {
        self.forget(|_| true);
        self.save();
    }

    /// Add what another device did. Both sides reach the same result whichever merges first: the newer change wins,
    /// and at the same second `other` (what the server has).
    // shortcut: trusts the devices' clocks; use the server's time if a wrong clock ever turns out to be a problem
    pub fn merge(&mut self, other: &Library) {
        fn pick<'a, T>(ours: Option<(u64, &'a T)>, theirs: Option<(u64, &'a T)>) -> Option<&'a T> {
            match (ours, theirs) {
                (Some(a), Some(b)) => Some(if a.0 > b.0 { a.1 } else { b.1 }),
                (a, b) => b.or(a).map(|x| x.1),
            }
        }
        // the same card without its picture on one side
        fn pictured(mut c: AnimeCard, a: &AnimeCard, b: Option<&AnimeCard>) -> AnimeCard {
            c.poster = c.poster.or_else(|| a.poster.clone()).or_else(|| b.and_then(|b| b.poster.clone()));
            c
        }

        let at = |l: &Library, u: &str| l.stamps.get(&format!("l:{u}")).copied().unwrap_or(0);
        let mut list: Vec<(u64, AnimeCard)> = Vec::new();
        for c in other.my_list.iter().chain(&self.my_list) {
            if list.iter().any(|x| x.1.url == c.url) {
                continue;
            }
            let (ours, theirs) = (self.my_list.iter().find(|x| x.url == c.url), other.my_list.iter().find(|x| x.url == c.url));
            let (a, b) = (at(self, &c.url), at(other, &c.url));
            let keep = match a.cmp(&b) {
                std::cmp::Ordering::Greater => ours.is_some(),
                std::cmp::Ordering::Less => theirs.is_some(),
                std::cmp::Ordering::Equal => true,
            };
            if keep {
                list.push((a.max(b), pictured(c.clone(), c, ours)));
            }
        }
        list.sort_by_key(|x| std::cmp::Reverse(x.0));

        for (k, t) in &other.stamps {
            let mine = self.stamps.entry(k.clone()).or_default();
            *mine = (*mine).max(*t);
        }
        self.my_list = list.into_iter().map(|x| x.1).collect();

        // at the same second the one that says more: what came back from the server is without the 18+ shows
        let rank = |n: &Note| (n.when, n.value.to_string().len(), n.value.to_string());
        for (k, n) in &other.notes {
            if self.notes.get(k).is_none_or(|m| m.when < n.when || m.when == n.when && rank(m) < rank(n)) {
                self.notes.insert(k.clone(), n.clone());
            }
        }

        for (k, p) in &other.progress {
            if self.progress.get(k).is_none_or(|m| m.when <= p.when) {
                self.progress.insert(k.clone(), p.clone());
            }
        }
        let stamps = &self.stamps;
        let gone = |kind: &str, url: &str, when: u64| stamps.get(&format!("{kind}{url}")).is_some_and(|t| *t >= when);
        self.progress.retain(|k, p| !gone("p:", k, p.when));

        let mut hist: Vec<HistoryEntry> = Vec::new();
        for h in other.history.iter().chain(&self.history) {
            if hist.iter().any(|x| x.card.url == h.card.url) {
                continue;
            }
            let ours = self.history.iter().find(|x| x.card.url == h.card.url);
            let theirs = other.history.iter().find(|x| x.card.url == h.card.url);
            let Some(best) = pick(ours.map(|x| (x.when, x)), theirs.map(|x| (x.when, x))) else { continue };
            if !gone("h:", &best.card.url, best.when) {
                let mut best = best.clone();
                best.card = pictured(best.card, &h.card, ours.map(|x| &x.card));
                if let Some(p) = self.progress.get(&best.ep_url) {
                    (best.pos, best.dur) = (p.pos, p.dur);
                }
                hist.push(best);
            }
        }
        self.history = hist;
        self.dedupe_history();
        self.history.truncate(200);
        self.shrink();
    }

    /// The library without what belongs to certain sites (`theirs`: is this source id, or address, one of them?),
    /// and without this device's own bookkeeping.
    pub fn without(&self, theirs: impl Fn(&str) -> bool) -> Library {
        let mut l = self.clone();
        l.sync = SyncState::default();
        l.device.clear();
        l.my_list.retain(|c| !theirs(&c.source) && !theirs(&c.url));
        l.history.retain(|h| !theirs(&h.card.source) && !theirs(&h.card.url) && !theirs(&h.ep_url));
        l.progress.retain(|k, _| !theirs(k));
        l.stamps.retain(|k, _| !theirs(k));
        l.notes.retain(|k, _| !theirs(k));
        for n in l.notes.values_mut() {
            if let Some(o) = n.value.as_object_mut() {
                o.retain(|k, _| !theirs(k));
            }
            for urls in n.value.as_object_mut().into_iter().flat_map(|o| o.values_mut()).filter_map(|v| v.as_array_mut()) {
                urls.retain(|u| !u.as_str().is_some_and(&theirs));
            }
        }
        l
    }

    /// Clean-up at start: older versions recorded an entry per site (also for sites that failed to play), so the
    /// same show could sit in Continue Watching several times. Keep the newest entry of each show; of entries
    /// equally new, prefer one with a saved position.
    pub fn dedupe_history(&mut self) {
        let mut kept: Vec<HistoryEntry> = Vec::new();
        let mut all = std::mem::take(&mut self.history);
        all.sort_by(|a, b| b.when.cmp(&a.when));
        for h in all {
            match kept.iter_mut().find(|k| crate::text::same_show(&k.card.title, &h.card.title)) {
                Some(k) => {
                    // the newer one stays unless it never played and the older one did
                    let played = |e: &HistoryEntry, lib: &BTreeMap<String, Progress>| lib.get(&e.ep_url).is_some_and(|p| p.pos > 5.0);
                    if !played(k, &self.progress) && played(&h, &self.progress) {
                        *k = h;
                    }
                }
                None => kept.push(h),
            }
        }
        kept.sort_by(|a, b| b.when.cmp(&a.when));
        self.history = kept;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marking_episodes() {
        let urls: Vec<String> = (1..=3).map(|n| format!("https://x/{n}")).collect();
        let mut l = Library::default();
        l.set_progress(&urls[1], 60.0, 1400.0, false);
        l.mark(&urls[..2], true);
        assert_eq!(l.fraction(&urls[0]), Some(1.0));
        assert_eq!(l.progress[&urls[1]].dur, 1400.0, "a known length stays");
        assert_eq!(l.resume_point(&urls[1]), 0.0, "watched to the end: starts over");
        assert_eq!(l.fraction(&urls[2]), None);
        l.mark(&urls[1..], false);
        assert_eq!((l.fraction(&urls[0]), l.fraction(&urls[1])), (Some(1.0), None));
    }

    fn card(n: &str) -> AnimeCard {
        AnimeCard { source: "x".into(), url: format!("https://x/{n}"), title: n.into(), poster: None, badge: None }
    }
    fn entry(n: &str, ep: u32, when: u64) -> HistoryEntry {
        HistoryEntry { card: card(n), ep_num: ep as f32, ep_label: String::new(), ep_url: format!("https://x/{n}/{ep}"), when, dub: false, pos: 0.0, dur: 0.0 }
    }
    fn json(l: &Library) -> String {
        serde_json::to_string(&l.without(|_| false)).unwrap()
    }

    #[test]
    fn groups_and_status() {
        let mut l = Library::default();
        l.create_group("b");
        l.note("group:a", serde_json::json!({ "urls": ["x"], "made": 1 })); // as the phone writes it
        l.put_in_group("b", "y", true);
        l.put_in_group("b", "y", true);
        assert_eq!(l.groups(), [("a".into(), vec!["x".to_string()]), ("b".into(), vec!["y".to_string()])]);
        l.rename_group("a", "z");
        l.put_in_group("z", "x", false);
        assert_eq!(l.groups(), [("z".into(), vec![]), ("b".into(), vec!["y".to_string()])]);
        l.note("group:b", serde_json::Value::Null);
        assert_eq!(l.groups().len(), 1);
        assert_eq!(l.status("https://x/naruto"), "plan");
        l.history = vec![entry("naruto", 3, 100)];
        assert_eq!(l.status(&l.history[0].card.url.clone()), "watching");
        l.note(&format!("status:{}", l.history[0].card.url), "done".into());
        assert_eq!(l.status(&l.history[0].card.url.clone()), "done");
    }

    #[test]
    fn settings_follow() {
        let (mut pc, mut phone) = (Library::default(), Library::default());
        let (mut a, mut b) = (Settings { auto_skip: false, language: "th".into(), volume: 40.0, ..Default::default() }, Settings::default());
        pc.note_settings(&a);
        phone.note_settings(&b);
        phone.merge(&pc.clone());
        assert!(phone.apply_settings(&mut b) && !phone.apply_settings(&mut b));
        assert_eq!((b.auto_skip, b.language.as_str(), b.volume), (false, "th", 100.0), "a choice beats a default; the volume stays");
        b.auto_skip = true;
        b.adult_sources = true;
        phone.note_settings(&b);
        pc.merge(&phone.clone());
        pc.apply_settings(&mut a);
        assert_eq!((a.auto_skip, a.adult_sources), (true, false));
        // nonsense from elsewhere changes nothing
        pc.note("set:auto_skip", "maybe".into());
        assert!(!pc.apply_settings(&mut a) && a.auto_skip);
    }

    #[test]
    fn two_devices() {
        let (mut pc, mut phone) = (Library::default(), Library::default());
        // both had something before there were accounts
        pc.my_list = vec![card("naruto"), card("bleach")];
        phone.my_list = vec![card("frieren"), card("bleach")];
        phone.my_list[1].poster = Some("p.jpg".into());
        pc.history = vec![entry("naruto", 3, 100)];
        phone.history = vec![entry("naruto", 5, 200), entry("frieren", 1, 50)];
        phone.progress.insert("https://x/naruto/5".into(), Progress { pos: 60.0, dur: 1400.0, when: 210 });
        phone.notes.insert("groups".into(), Note { value: serde_json::json!({"a": ["https://x/bleach"]}), when: 5 });
        let mut server = pc.clone();
        server.merge(&phone);
        phone.merge(&server);
        pc.merge(&server);
        assert_eq!(json(&pc), json(&phone));
        assert_eq!(pc.my_list.len(), 3);
        assert!(pc.my_list.iter().any(|c| c.title == "bleach" && c.poster.is_some()), "the picture one side had");
        assert_eq!((pc.history[0].ep_num, pc.history[0].pos), (5.0, 60.0), "the later episode, where it was left");
        assert_eq!(pc.notes["groups"].value["a"][0], "https://x/bleach");

        // removed on one device: it does not come back from the other
        pc.my_list.retain(|c| c.title != "bleach");
        pc.stamps.insert("l:https://x/bleach".into(), 300);
        pc.clear_history();
        pc.mark(&["https://x/naruto/5".into()], false);
        let mut server = phone.clone();
        server.merge(&pc);
        phone.merge(&server);
        assert_eq!(json(&server), json(&phone));
        assert!(!phone.in_list("https://x/bleach") && phone.history.is_empty() && phone.progress.is_empty());
        // put back later on the other one: it stays
        phone.my_list.insert(0, card("bleach"));
        phone.stamps.insert("l:https://x/bleach".into(), 400);
        phone.history = vec![entry("naruto", 6, now() + 5)];
        pc.merge(&phone);
        assert!(pc.in_list("https://x/bleach") && pc.history.len() == 1);
        let once = json(&pc);
        pc.merge(&phone);
        assert_eq!(once, json(&pc), "merging again changes nothing");
    }

    #[test]
    fn private_sites_stay_home() {
        let mut l = Library { my_list: vec![card("a"), card("adult")], history: vec![entry("adult", 1, 9)], ..Default::default() };
        l.set_progress("https://x/adult/1", 9.0, 99.0, false);
        l.stamp("l:", "https://x/adult");
        l.note("status:https://x/adult", "plan".into());
        l.note("groups", serde_json::json!({"g": ["https://x/adult", "https://x/a"]}));
        assert!(!json(&Library { ..l.without(|s| s.contains("x/adult")) }).contains("adult"));
        assert_eq!(l.without(|s| s.contains("x/adult")).my_list.len(), 1);
    }
}
