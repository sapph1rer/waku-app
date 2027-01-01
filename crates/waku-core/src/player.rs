//! Launching the external video player (mpv by default, like Waku-cli).

use crate::http::UA;
use crate::model::{Stream, Variant};
use crate::text::origin_of;
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayOutcome {
    /// Played (or the user closed the player).
    Played,
    /// The player could not open the stream — try the next one.
    LoadFailed,
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|p| p.to_path_buf())
}

/// Find a bundled tool next to our executable (., ./mpv, ./bin, ./tools)
/// before falling back to PATH. GUI app: `.exe` first so no console pops up.
pub fn find_tool(name: &str) -> PathBuf {
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".com"]
    } else {
        &[""]
    };
    if let Some(dir) = exe_dir() {
        for sub in ["", "mpv", "bin", "tools"] {
            for ext in exts {
                let p = dir.join(sub).join(format!("{name}{ext}"));
                if p.is_file() {
                    return p;
                }
            }
        }
    }
    PathBuf::from(name)
}

/// Resolve the configured player command to a path.
pub fn player_path(cmd: &str) -> PathBuf {
    if cmd.contains(['/', '\\']) || cmd.ends_with(".exe") {
        PathBuf::from(cmd)
    } else {
        find_tool(cmd)
    }
}

fn is_mpv(p: &std::path::Path) -> bool {
    p.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.to_lowercase().contains("mpv"))
}

/// Is the player usable? (runs `<player> --version`)
pub fn player_available(cmd: &str) -> bool {
    let mut c = Command::new(player_path(cmd));
    c.arg("--version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    hide_console(&mut c);
    c.status().is_ok()
}

#[cfg(windows)]
fn hide_console(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    c.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

/// One way to open a stream in the built-in player (rmp): the link plus the HTTP context it needs.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub url: String,
    pub referrer: String,
    pub user_agent: String,
    /// HLS playlist served with a misleading extension (`.txt`)
    pub force_hls: bool,
    /// extra request headers ("Origin: https://…")
    pub headers: Vec<String>,
    /// the link is a media file / playlist (false = a host page that needs yt-dlp)
    pub direct: bool,
    pub title: String,
    /// where it comes from, for the player's info: source id, server name, picture height
    pub source: String,
    pub server: String,
    pub height: Option<u32>,
    /// every quality of the stream (height, URL), for the player's quality menu
    pub variants: Vec<(Option<u32>, String)>,
}

impl Candidate {
    /// A video host behind Cloudflare wants its own session, not the one of the page that embeds it.
    pub fn with_session(mut self) -> Self {
        if !self.headers.iter().any(|h| h.to_lowercase().starts_with("cookie:"))
            && let Some((cookie, ua)) = crate::http::session_for(&self.url)
        {
            self.headers.push(format!("Cookie: {cookie}"));
            self.user_agent = ua;
        }
        self
    }
}

/// Referer values to try for a stream, best first (the embedding page's origin works for most hosts).
pub fn referers(stream: &Stream, v: &Variant) -> Vec<String> {
    let mut refs: Vec<String> = vec![origin_of(&stream.page)];
    if stream.direct() && stream.hls {
        // the extractor already fetched the playlist with the full page URL as Referer
        refs.insert(0, stream.page.clone());
    }
    if stream.direct() {
        for extra in [origin_of(&v.url), stream.page.clone()] {
            if !refs.contains(&extra) {
                refs.push(extra);
            }
        }
    }
    refs
}

/// Everything the built-in player should try for one variant, in order.
pub fn candidates(stream: &Stream, v: &Variant, title: &str) -> Vec<Candidate> {
    let path = v.url.to_lowercase();
    let path = path.split('?').next().unwrap_or("");
    let force_hls = path.ends_with(".txt") || (stream.hls && !path.ends_with(".m3u8") && !path.ends_with(".mp4"));
    // a "User-Agent:" header (links caught in the browser helper, tied to its cookies) replaces ours
    let ua = stream.headers.iter().find_map(|h| h.strip_prefix("User-Agent:").map(|v| v.trim().to_string())).unwrap_or_else(|| UA.to_string());
    let headers: Vec<String> = stream.headers.iter().filter(|h| !h.starts_with("User-Agent:")).cloned().collect();
    referers(stream, v)
        .into_iter()
        .map(|rf| Candidate {
            url: v.url.clone(),
            referrer: rf,
            user_agent: ua.clone(),
            force_hls,
            headers: headers.clone(),
            direct: stream.direct(),
            title: title.to_string(),
            source: stream.source.clone(),
            server: stream.server.clone(),
            height: v.height,
            variants: stream.variants.iter().map(|x| (x.height, x.url.clone())).collect(),
        })
        .collect()
}

/// Play one variant of a stream, trying the Referer candidates in turn.
/// Blocks until the player exits.
pub fn play(player_cmd: &str, stream: &Stream, v: &Variant, title: &str) -> Result<PlayOutcome> {
    let refs = referers(stream, v);
    for rf in &refs {
        if launch(player_cmd, &v.url, rf, title, stream.direct())? == PlayOutcome::Played {
            return Ok(PlayOutcome::Played);
        }
    }
    Ok(PlayOutcome::LoadFailed)
}

fn launch(
    player_cmd: &str,
    target: &str,
    referer: &str,
    title: &str,
    direct: bool,
) -> Result<PlayOutcome> {
    let player = player_path(player_cmd);
    let mut cmd = Command::new(&player);
    if is_mpv(&player) {
        let ytdlp = find_tool("yt-dlp");
        if ytdlp.is_file() {
            cmd.arg(format!(
                "--script-opts=ytdl_hook-ytdl_path={}",
                ytdlp.display()
            ));
        }
        if direct {
            cmd.arg("--ytdl=no")
                .arg("--demuxer-lavf-o=allowed_extensions=ALL");
            if target
                .to_lowercase()
                .split('?')
                .next()
                .unwrap_or("")
                .ends_with(".txt")
            {
                cmd.arg("--demuxer-lavf-format=hls");
            }
        }
        cmd.arg("--msg-level=ffmpeg/demuxer=error")
            .arg("--force-window=immediate")
            .arg("--keep-open=no")
            .arg(
                "--ytdl-raw-options=extractor-args=generic:impersonate,socket-timeout=60,retries=3",
            )
            .arg(format!("--referrer={referer}"))
            .arg(format!("--user-agent={UA}"))
            .arg(format!("--force-media-title={title}"))
            .arg(format!("--title={title}"));
    } else if player.to_string_lossy().to_lowercase().contains("vlc") {
        cmd.arg(format!("--http-referrer={referer}"))
            .arg(format!("--http-user-agent={UA}"))
            .arg(format!("--meta-title={title}"));
    }
    cmd.arg(target);
    let status = cmd.status().with_context(|| {
        format!(
            "cannot start '{}' — put mpv.exe next to the app (./mpv/mpv.exe) or set its path in Settings",
            player.display()
        )
    })?;
    // mpv: 2 = file could not be loaded; other non-zero (user quit …) is not retried
    Ok(if status.success() || status.code() != Some(2) {
        PlayOutcome::Played
    } else {
        PlayOutcome::LoadFailed
    })
}
