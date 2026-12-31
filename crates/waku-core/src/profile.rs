//! Site profiles: everything the generic engine needs to know about one site.
//! Loaded from `sources.toml` so selectors / domains can be fixed without a rebuild.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_SOURCES: &str = include_str!("../sources.default.toml");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SiteProfile {
    pub id: String,
    pub name: String,
    pub base: String,
    pub enabled: bool,
    pub note: String,
    /// Listing pages for "latest" (page N = `<path>page/N/`).
    pub latest_paths: Vec<String>,
    /// `{q}` is replaced by the url-encoded query.
    pub search_path: String,
    /// Path of a search that is a form POST, with the field that holds the query ("/query/ query"); wins over `search_path`.
    pub search_post: String,
    /// Page N of the listing when it is not `<path>page/N/` ("/?page={n}").
    pub page_path: String,
    /// Regex on the decoded URL path of a series page ("" = heuristic).
    pub series_path: String,
    /// Regex on the decoded URL path of an episode page ("" = heuristic).
    pub episode_path: String,
    /// Element wrapping one anime card in listings ("" = any link with a poster).
    pub card_selector: String,
    pub title_selector: String,
    pub poster_selector: String,
    pub synopsis_selector: String,
    pub genre_selector: String,
    /// Regex removing suffixes such as "ตอนที่ 1-12 ซับไทย" from titles.
    pub title_strip: String,
    /// Build a local title index from the sitemap (better search).
    pub sitemap_index: bool,
    /// Extra first path segments that are never anime pages.
    pub ignore_paths: Vec<String>,
    /// 18+ (hentai): loaded only when "Adult sources" is on in Settings.
    pub adult: bool,
    /// Text that only the site's 18+ pages contain: for a general site that also lists some. Those shows are left out.
    pub adult_marker: String,
}

impl Default for SiteProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            base: String::new(),
            enabled: true,
            note: String::new(),
            latest_paths: vec!["/".into()],
            search_path: "/?s={q}".into(),
            search_post: String::new(),
            page_path: String::new(),
            series_path: String::new(),
            episode_path: String::new(),
            card_selector: String::new(),
            title_selector: String::new(),
            poster_selector: String::new(),
            synopsis_selector: String::new(),
            genre_selector: String::new(),
            title_strip: String::new(),
            sitemap_index: false,
            ignore_paths: Vec::new(),
            adult: false,
            adult_marker: String::new(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SourcesFile {
    /// bumped whenever the rules in the repository change (the app takes a higher one)
    #[serde(default)]
    pub revision: u32,
    #[serde(default)]
    pub source: Vec<SiteProfile>,
    /// sources that need rules older versions of the app do not know (`adult_marker`); those versions skip this list
    #[serde(default)]
    pub source_v2: Vec<SiteProfile>,
    /// names of the same show, one row each: what people type (Thai) and what the sites list it under
    #[serde(default)]
    pub aliases: Vec<Vec<String>>,
}

/// The rows of `text` (a sources file) plus the built-in ones (a file edited by hand may have none).
pub fn aliases(text: &str) -> Vec<Vec<String>> {
    let rows = |t: &str| toml::from_str::<SourcesFile>(t).map(|f| f.aliases).unwrap_or_default();
    let mut all = rows(text);
    if text != DEFAULT_SOURCES {
        all.extend(rows(DEFAULT_SOURCES));
    }
    all
}

/// Other names of the show `query` asks for, those in Latin letters first; empty when no row fits.
pub fn known_names(rows: &[Vec<String>], query: &str) -> Vec<String> {
    use crate::text::{norm, score};
    let q = norm(query);
    let len = q.chars().count();
    let fit = |name: &String| {
        let n = norm(name);
        let whole = q == n || q.starts_with(&format!("{n} "));
        // a misspelling, not just a word the two have in common
        let close = len >= 5 && len * 10 >= n.chars().count() * 7 && score(&q, &n).min(score(&n, &q)) >= 0.8;
        if whole { 2.0 } else if close { score(&q, &n) } else { 0.0 }
    };
    let best = rows
        .iter()
        .map(|r| (r.iter().map(fit).fold(0.0, f32::max), r))
        .filter(|x| x.0 > 0.0)
        // the first of equals
        .reduce(|a, b| if b.0 > a.0 { b } else { a });
    let mut names: Vec<String> = best.map(|x| x.1.iter().filter(|n| norm(n) != q).cloned().collect()).unwrap_or_default();
    names.sort_by_key(|n| !n.chars().next().is_some_and(|c| c.is_ascii()));
    names
}

/// The `revision` of a sources file (0 = none / unreadable).
pub fn sources_revision(text: &str) -> u32 {
    toml::from_str::<SourcesFile>(text).map(|f| f.revision).unwrap_or(0)
}

fn applied_path() -> PathBuf {
    config_dir().join("sources.applied")
}

fn text_hash(t: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(t.replace("\r\n", "\n").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Remember that the app itself wrote this text (so a later update may replace it without asking).
fn mark_applied(text: &str) {
    let _ = std::fs::write(applied_path(), text_hash(text));
}

/// The user's sources.toml: (revision, edited by hand since the app last wrote it).
pub fn local_sources_state() -> (u32, bool) {
    let Ok(t) = std::fs::read_to_string(sources_path()) else { return (0, false) };
    let applied = std::fs::read_to_string(applied_path()).unwrap_or_default();
    // copies written before update tracking: unedited when they are exactly a built-in default
    let pristine = applied.trim() == text_hash(&t) || t.replace("\r\n", "\n") == DEFAULT_SOURCES.replace("\r\n", "\n");
    (sources_revision(&t), !pristine)
}

/// The rules file as published in the repository (`owner/repo`, branch main).
pub fn sources_url(repo: &str) -> String {
    format!("https://raw.githubusercontent.com/{}/main/crates/waku-core/sources.default.toml", repo.trim().trim_matches('/'))
}

/// Newer rules in the repository than on this PC: Some((text, revision)).
pub fn check_remote_sources(http: &crate::http::Http, repo: &str) -> Result<Option<(String, u32)>> {
    let text = http.get_plain(&sources_url(repo), None)?;
    let list = parse_sources(&text)?;
    if list.is_empty() {
        anyhow::bail!("the repository's sources file has no sources");
    }
    let remote = sources_revision(&text);
    let (local, _) = local_sources_state();
    Ok((remote > local).then_some((text, remote)))
}

/// Write new rules as the user's sources.toml; `backup` keeps the old file as `sources.toml.bak-<time>`.
pub fn apply_sources(text: &str, backup: bool) -> Result<Option<PathBuf>> {
    parse_sources(text)?;
    let p = sources_path();
    let mut saved = None;
    if backup && p.exists() {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let b = p.with_extension(format!("toml.bak-{t}"));
        std::fs::copy(&p, &b)?;
        saved = Some(b);
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, text)?;
    mark_applied(text);
    Ok(saved)
}

pub fn parse_sources(text: &str) -> Result<Vec<SiteProfile>> {
    let f: SourcesFile = toml::from_str(text).context("sources.toml: invalid TOML")?;
    let mut out = Vec::new();
    for mut p in f.source.into_iter().chain(f.source_v2) {
        p.base = p.base.trim_end_matches('/').to_string();
        if p.id.is_empty() || p.base.is_empty() {
            continue;
        }
        if p.name.is_empty() {
            p.name = p.id.clone();
        }
        out.push(p);
    }
    out.sort_by_key(|p| p.adult); // 18+ last
    Ok(out)
}

/// Sources that no longer serve videos: (id, reason shown in Settings).
pub const RETIRED: &[(&str, &str)] =
    &[("hareshi", "turned off: hareshi.net is now a directory of licensed streaming services (no videos to play)")];

/// `%APPDATA%\waku` on Windows, `~/.config/waku` elsewhere.
pub fn config_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("WAKU_DATA_DIR") {
        return PathBuf::from(p).join("config"); // testing: away from the real library
    }
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("waku")
}

pub fn cache_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("WAKU_DATA_DIR") {
        return PathBuf::from(p).join("cache"); // testing: away from the real library
    }
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("waku")
}

pub fn sources_path() -> PathBuf {
    // development: test the repository's rules without touching the installed app's copy
    if let Some(p) = std::env::var_os("WAKU_SOURCES") {
        return p.into();
    }
    config_dir().join("sources.toml")
}

/// Read the user's `sources.toml`, creating it from the defaults on first run.
/// Sources added to the defaults later are appended (by id) so updates reach users.
pub fn load_sources(path: &Path) -> Result<Vec<SiteProfile>> {
    if !path.exists() {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(path, DEFAULT_SOURCES)?;
        if path == sources_path() {
            mark_applied(DEFAULT_SOURCES);
        }
    }
    let text = std::fs::read_to_string(path)?;
    let mut list = parse_sources(&text)?;
    // sites that stopped hosting videos are switched off even in older copies of sources.toml
    for p in list.iter_mut() {
        if let Some((_, why)) = RETIRED.iter().find(|(id, _)| *id == p.id) {
            p.enabled = false;
            p.note = why.to_string();
        }
    }
    for d in parse_sources(DEFAULT_SOURCES)? {
        if !list.iter().any(|p| p.id == d.id) {
            list.push(d);
        }
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_nicknames() {
        let rows = super::aliases(DEFAULT_SOURCES);
        assert!(rows.len() > 50);
        let first = |q: &str| super::known_names(&rows, q).first().cloned().unwrap_or_default();
        assert_eq!(first("ฟรีเรน"), "Frieren");
        assert_eq!(first("ฟรีเรน ภาค 2"), "Frieren");
        assert_eq!(first("วันพีช"), "One Piece");
        assert_eq!(first("วันพันช์แมน"), "One Punch Man");
        assert_eq!(first("ดาบพิฆาตอสุร"), "Kimetsu no Yaiba"); // one letter off
        assert_eq!(first("Attack on Titan"), "Shingeki no Kyojin");
        assert_eq!(first("ดาบ"), "");
        assert_eq!(first("Black Lagoon"), "");
    }

    #[test]
    fn revisions() {
        assert_eq!(sources_revision(DEFAULT_SOURCES), 10);
        assert_eq!(sources_revision("[[source]]\nid='x'\nbase='https://x'"), 0);
        assert_eq!(text_hash("a\r\nb"), text_hash("a\nb"), "line endings do not count as an edit");
        assert!(sources_url("sapph1rer/waku-app/").ends_with("/sapph1rer/waku-app/main/crates/waku-core/sources.default.toml"));
    }

    #[test]
    fn defaults_parse() {
        let v = parse_sources(DEFAULT_SOURCES).unwrap();
        assert_eq!(v.len(), 10);
        // versions without `adult_marker` must not see this one: it lists 18+ shows too
        let old = toml::from_str::<SourcesFile>(DEFAULT_SOURCES).unwrap();
        assert!(old.source.iter().all(|p| p.adult_marker.is_empty()));
        assert_eq!(old.source_v2.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["masterx"]);
        assert_eq!(v[0].id, "waku");
        // the 18+ ones are marked (they load only when turned on)
        assert_eq!(v.iter().filter(|p| p.adult).map(|p| p.id.as_str()).collect::<Vec<_>>(), ["akih", "alphahen", "animeh"]);
        assert!(v.iter().all(|p| !p.base.ends_with('/')));
        for p in &v {
            for re in [&p.series_path, &p.episode_path, &p.title_strip] {
                if !re.is_empty() {
                    regex::Regex::new(re).unwrap();
                }
            }
        }
    }
}
