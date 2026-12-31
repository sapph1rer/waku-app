//! Newer versions of the apps, from the repository's GitHub releases: which one there is for this app, what it
//! changes for this app, and the download itself (checked against the `.sha256` published beside the file).
//!
//! The list comes from the releases' Atom feed: it has the notes and, unlike the API (60 questions an hour per
//! address, soon used up behind a shared one), no small limit. Notes have a part per app, under `## Android` and
//! `## Windows`; an app shows its own part only. A release without a file for this app is no update for it.

use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub type Version = (u32, u32, u32);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum App {
    Android,
    Windows,
}

impl App {
    fn heading(self) -> &'static str {
        match self {
            App::Android => "android",
            App::Windows => "windows",
        }
    }
    fn file(self) -> &'static str {
        match self {
            App::Android => "waku-android.apk",
            App::Windows => "waku-windows-x64.zip",
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Release {
    /// "0.9.0"
    pub version: String,
    /// what is new for this app since the version in use, one point per line
    pub notes: String,
    /// bytes, 0 = not known
    pub size: u64,
    pub url: String,
    pub file: String,
    pub sha256: String,
}

/// Another address can be built in to test against a server on this PC.
fn github() -> &'static str {
    option_env!("WAKU_GITHUB").unwrap_or("https://github.com")
}

pub fn parse_version(s: &str) -> Option<Version> {
    let core = s.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let mut it = core.split('.').map(|x| x.parse::<u32>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

/// The releases of the feed: (tag, notes).
fn parse_feed(xml: &str) -> Vec<(String, String)> {
    static MARK: OnceLock<Regex> = OnceLock::new();
    let mark = MARK.get_or_init(|| Regex::new(r"<(?:h([1-6])|(li)|p)\b[^>]*>").unwrap());
    let one = |e: &str| {
        let tag = e.split("/releases/tag/").nth(1)?.split('"').next()?.to_string();
        let html = crate::text::unescape_html(e.split_once("<content")?.1.split_once('>')?.1.split_once("</content>")?.0);
        let marked = mark.replace_all(&html, |c: &regex::Captures| match (c.get(1), c.get(2)) {
            (Some(_), _) => "\n## ",
            (_, Some(_)) => "\n• ",
            _ => "\n",
        });
        let text = crate::meta::strip_html(&marked);
        Some((tag, text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")))
    };
    xml.split("<entry>").skip(1).filter_map(one).collect()
}

/// The part of the notes about `app`; all of them when they have no parts (up to v0.8.0).
fn part_for(notes: &str, app: App) -> String {
    let app_of = |line: &str| {
        let h = line.strip_prefix("## ")?.trim().to_lowercase();
        [App::Android, App::Windows].into_iter().find(|a| a.heading() == h)
    };
    let parted = notes.lines().any(|l| app_of(l).is_some());
    let mut mine = !parted;
    let mut out = Vec::new();
    for l in notes.lines() {
        if let Some(a) = app_of(l) {
            mine = a == app;
        } else if mine && !l.starts_with("ติดตั้ง:") {
            out.push(l.trim_start_matches("## "));
        }
    }
    out.join("\n")
}

fn client() -> reqwest::blocking::Client {
    // (the timeout is for each wait, not for the whole download)
    reqwest::blocking::Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(60)).user_agent("waku").build().expect("http client")
}

/// The newest release for `app` that is newer than `current`; None: up to date.
pub fn newest(repo: &str, app: App, current: &str) -> Result<Option<Release>> {
    let c = client();
    let base = format!("{}/{}", github(), repo.trim().trim_matches('/'));
    let feed = c.get(format!("{base}/releases.atom")).send()?.error_for_status()?.text()?;
    let current = parse_version(current).ok_or_else(|| anyhow!("version {current}"))?;
    let mut newer: Vec<(Version, String, String)> =
        parse_feed(&feed).into_iter().filter_map(|(tag, notes)| Some((parse_version(&tag)?, tag, notes))).filter(|r| r.0 > current).collect();
    newer.sort_by(|a, b| b.0.cmp(&a.0));
    let mut found: Option<Release> = None;
    let mut parts: Vec<(Version, String)> = Vec::new();
    for (v, tag, notes) in newer.into_iter().take(8) {
        if found.is_none() {
            let url = format!("{base}/releases/download/{tag}/{}", app.file());
            let sum = c.get(format!("{url}.sha256")).send()?;
            if sum.status().as_u16() == 404 {
                continue; // nothing for this app
            }
            let sha256 = sum.error_for_status()?.text()?.split_whitespace().next().unwrap_or("").to_lowercase();
            if sha256.len() != 64 {
                bail!("bad checksum file in {tag}");
            }
            let size = c.head(&url).send().ok().and_then(|r| r.headers().get("content-length")?.to_str().ok()?.parse().ok()).unwrap_or(0);
            found = Some(Release { version: format!("{}.{}.{}", v.0, v.1, v.2), notes: String::new(), size, url, file: app.file().into(), sha256 });
        }
        parts.push((v, part_for(&notes, app)));
    }
    parts.retain(|p| !p.1.is_empty());
    if let Some(r) = &mut found {
        r.notes = match parts.as_slice() {
            [one] => one.1.clone(),
            // several versions behind: each with its number
            many => many.iter().map(|((a, b, c), n)| format!("{a}.{b}.{c}\n{n}")).collect::<Vec<_>>().join("\n\n"),
        };
    }
    Ok(found)
}

fn sha256_of(path: &Path) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads the release into `dir` and checks it; `progress`: (bytes so far, all). A file that is already there is used.
pub fn download(r: &Release, dir: &Path, progress: &Mutex<(u64, u64)>) -> Result<PathBuf> {
    let set = |done, all| *progress.lock().unwrap_or_else(|e| e.into_inner()) = (done, all);
    let file = dir.join(&r.file);
    if sha256_of(&file).is_ok_and(|s| s == r.sha256) {
        return Ok(file);
    }
    std::fs::create_dir_all(dir)?;
    let part = dir.join(format!("{}.part", r.file));
    let mut resp = client().get(&r.url).send()?.error_for_status()?;
    let all = resp.content_length().unwrap_or(r.size);
    set(0, all);
    let mut f = std::fs::File::create(&part)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut done = 0u64;
    loop {
        let n = resp.read(&mut buf).context("the download was interrupted")?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        done += n as u64;
        set(done, all);
    }
    drop(f);
    if sha256_of(&part)? != r.sha256 {
        let _ = std::fs::remove_file(&part);
        bail!("the download does not match its checksum");
    }
    std::fs::rename(&part, &file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.4"), Some((0, 4, 0)));
        assert_eq!(parse_version("v2.0.0-beta.1"), Some((2, 0, 0)));
        assert_eq!(parse_version("latest"), None);
        assert!(parse_version("0.10.0") > parse_version("0.9.1"));
    }

    #[test]
    fn notes_of_one_app() {
        let xml = r#"<feed><title>x</title><entry><link href="https://github.com/o/r/releases/tag/v0.9.0"/><title>Waku v0.9.0</title>
<content type="html">&lt;h2&gt;Android&lt;/h2&gt;
&lt;ul&gt;
&lt;li&gt;อัปเดตในแอป &lt;code&gt;A&lt;/code&gt; &amp;amp; B&lt;/li&gt;
&lt;/ul&gt;
&lt;h2&gt;Windows&lt;/h2&gt;
&lt;h3&gt;Player&lt;/h3&gt;
&lt;ul&gt;
&lt;li&gt;Mini window&lt;/li&gt;
&lt;/ul&gt;
&lt;p&gt;ติดตั้ง: ...&lt;/p&gt;</content></entry>
<entry><link href="https://github.com/o/r/releases/tag/v0.8.0"/><content type="html">&lt;p&gt;Everything&lt;/p&gt;</content></entry></feed>"#;
        let r = parse_feed(xml);
        assert_eq!(r.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["v0.9.0", "v0.8.0"]);
        assert_eq!(part_for(&r[0].1, App::Android), "• อัปเดตในแอป A & B");
        assert_eq!(part_for(&r[0].1, App::Windows), "Player\n• Mini window");
        assert_eq!(part_for(&r[1].1, App::Android), "Everything");
        // changes for the other app only
        assert_eq!(part_for("## Windows\n• x", App::Android), "");
    }

    /// Asks github.com: `cargo test -p waku-core live_release -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_release() {
        for app in [App::Android, App::Windows] {
            let r = newest("sapph1rer/waku-app", app, "0.6.0").unwrap().unwrap();
            println!("{r:#?}");
            assert!(r.size > 1_000_000 && r.notes.contains("0.7.0"));
        }
        assert_eq!(newest("sapph1rer/waku-app", App::Android, "99.0.0").unwrap(), None);
    }
}
