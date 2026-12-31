//! Updates from GitHub.
//!
//! * The app: the newest release for Windows (`waku_core::release`; repository in Settings, default
//!   `sapph1rer/waku-app`). Its zip (waku-app.exe, waku-browser.exe, libmpv-2.dll …) is downloaded, unpacked, and copied over the program's folder. Windows lets a running
//!   .exe / .dll be renamed but not overwritten, so each old file becomes `<name>.old-<n>` first (removed at the
//!   next start); then the new waku-app.exe is started and this one closes.
//! * The sources' rules: `crates/waku-core/sources.default.toml` on the main branch, taken when its `revision`
//!   is higher (`waku_core::profile::check_remote_sources`).
//!
//! `scripts/make-release.ps1` builds the zip + checksum and publishes the Release.

use crate::app::{Msg, WakuApp};
use crate::i18n::tr;
use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use waku_core::release::{self, Release};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// How often a Waku that stays open looks again.
const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Default)]
pub struct UpdateState {
    pub checking: bool,
    /// the last answer: there is nothing newer
    pub up_to_date: bool,
    pub asked: Option<Instant>,
    pub latest: Option<Release>,
    pub error: Option<String>,
    /// the update window is open
    pub show: bool,
    /// downloading: (bytes done, total)
    pub progress: Option<Arc<Mutex<(u64, u64)>>>,
    pub installed: Option<PathBuf>,
    /// newer sources rules waiting because sources.toml was edited by hand: (text, revision)
    pub sources_pending: Option<(String, u32)>,
    pub sources_note: Option<String>,
    /// the check made at start-up is still shown on the start-up screen
    pub startup: bool,
}

/// Is this a build run from the source tree (cargo's target folder)? Those are not replaced.
pub fn dev_build() -> bool {
    std::env::current_exe().map(|p| p.components().any(|c| c.as_os_str() == "target")).unwrap_or(false)
}

/// Unpack `zip` into `dir`; a single top folder inside the zip is skipped. Returns the files (relative paths).
pub fn unpack(zip: &Path, dir: &Path) -> Result<Vec<PathBuf>> {
    let mut a = zip::ZipArchive::new(std::fs::File::open(zip)?).context("the download is not a zip")?;
    let names: Vec<PathBuf> = (0..a.len()).filter_map(|i| a.by_index(i).ok().and_then(|f| f.enclosed_name())).collect();
    let top: Option<PathBuf> = {
        let firsts: std::collections::HashSet<_> = names.iter().filter_map(|p| p.components().next().map(|c| c.as_os_str().to_owned())).collect();
        (firsts.len() == 1 && names.iter().all(|p| p.components().count() > 1)).then(|| PathBuf::from(firsts.into_iter().next().unwrap()))
    };
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    for i in 0..a.len() {
        let mut f = a.by_index(i)?;
        let Some(p) = f.enclosed_name() else { continue };
        let rel = match &top {
            Some(t) => p.strip_prefix(t).map(Path::to_path_buf).unwrap_or(p),
            None => p,
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let dest = dir.join(&rel);
        if f.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(d) = dest.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut w = std::fs::File::create(&dest)?;
        std::io::copy(&mut f, &mut w)?;
        out.push(rel);
    }
    Ok(out)
}

/// Copy the unpacked files over `target`, moving files in use aside (`.old-N`) first. When one cannot be
/// replaced, those already done are put back: the program folder never holds half an update.
pub fn swap_in(src: &Path, files: &[PathBuf], target: &Path) -> Result<()> {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let mut one = |rel: &PathBuf| -> Result<()> {
        let to = target.join(rel);
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut aside = None;
        if to.exists() {
            let old = to.with_file_name(format!("{}.old-{stamp}", to.file_name().unwrap_or_default().to_string_lossy()));
            std::fs::rename(&to, &old).with_context(|| format!("move aside {}", to.display()))?;
            aside = Some(old);
        }
        done.push((to.clone(), aside));
        std::fs::copy(src.join(rel), &to).with_context(|| format!("copy {}", to.display()))?;
        Ok(())
    };
    let r = files.iter().try_for_each(&mut one);
    if r.is_err() {
        for (to, aside) in done.into_iter().rev() {
            let _ = std::fs::remove_file(&to);
            if let Some(old) = aside {
                let _ = std::fs::rename(old, &to);
            }
        }
    }
    r
}

/// Files left by an earlier update (`*.old-N`): removed at start (they are no longer in use).
pub fn clean_old() {
    let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) else { return };
    let mut stack = vec![dir];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "Downloads") {
                    stack.push(p);
                }
            } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains(".old-")) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Download, check and put the release in place. Returns the new program to start; the error is for people.
pub fn install(r: &Release, progress: &Mutex<(u64, u64)>) -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let target = exe.parent().ok_or("program folder")?.to_path_buf();
    let work = waku_core::profile::cache_dir().join("update");
    let zip = release::download(r, &work, progress)
        .map_err(|e| format!("{} ({e:#})", tr("Download failed. Check your connection and try again.", "ดาวน์โหลดไม่สำเร็จ โปรดตรวจสอบการเชื่อมต่อแล้วลองอีกครั้ง")))?;
    let put = || -> Result<PathBuf> {
        let dir = work.join(&r.version);
        let files = unpack(&zip, &dir)?;
        let exe_name = exe.file_name().ok_or_else(|| anyhow!("program name"))?;
        if !files.iter().any(|p| p.file_name() == Some(exe_name)) {
            bail!("the zip has no {}", exe_name.to_string_lossy());
        }
        swap_in(&dir, &files, &target)?;
        let _ = std::fs::remove_dir_all(&work);
        Ok(target.join(exe_name))
    };
    put().map_err(|e| format!("{} ({e:#})", tr("The update could not be installed. The current version is unchanged.", "ติดตั้งอัปเดตไม่สำเร็จ เวอร์ชันเดิมยังใช้งานได้ตามปกติ")))
}

/// Ask GitHub on a background thread's time.
pub fn look(repo: &str) -> Result<Option<Release>, String> {
    release::newest(repo, release::App::Windows, VERSION).map_err(|e| format!("{e:#}"))
}

impl WakuApp {
    pub fn check_app_update(&mut self, manual: bool) {
        if self.upd.checking {
            return;
        }
        self.upd.checking = true;
        self.upd.asked = Some(Instant::now());
        self.upd.error = None;
        let repo = self.settings.update_repo.clone();
        self.spawn(move |_| Msg::Update { manual, res: look(&repo) });
    }

    /// A Waku that is left open for days hears of new versions too.
    pub fn check_now_and_then(&mut self) {
        if self.settings.check_updates && self.upd.asked.is_some_and(|t| t.elapsed() > EVERY) {
            self.check_app_update(false);
        }
    }

    pub fn on_update(&mut self, manual: bool, res: Result<Option<Release>, String>) {
        self.upd.checking = false;
        match res {
            Ok(r) => {
                self.upd.up_to_date = r.is_none();
                let news = r.is_some() && r != self.upd.latest;
                if self.upd.installed.is_none() && self.upd.progress.is_none() {
                    self.upd.latest = r;
                }
                let on_splash = self.upd.startup && self.splash_out.is_none();
                if let Some(v) = self.upd.latest.as_ref().map(|r| r.version.clone()) {
                    if manual || (on_splash && !dev_build()) {
                        self.upd.show = true;
                    } else if news {
                        self.notify(crate::trf!("Waku {v} is available in Settings", "Waku {v} พร้อมให้อัปเดตในหน้าตั้งค่า"));
                    }
                }
            }
            Err(e) if manual => {
                waku_core::http::note(&format!("update check: {e}"));
                self.upd.error = Some(tr("Could not check for updates. Please try again.", "ตรวจสอบอัปเดตไม่ได้ โปรดลองอีกครั้ง").into());
            }
            Err(_) => {}
        }
    }

    pub fn start_install(&mut self) {
        let Some(r) = self.upd.latest.clone() else { return };
        let prog = Arc::new(Mutex::new((0u64, r.size)));
        self.upd.progress = Some(prog.clone());
        self.upd.error = None;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Installed(install(&r, &prog)));
            ctx.request_repaint();
        });
    }

    pub fn on_installed(&mut self, res: Result<PathBuf, String>) {
        self.upd.progress = None;
        match res {
            Ok(p) => {
                // straight into the new version, unless that would interrupt something
                if self.upd.show && self.view.is_none() && !self.dl.busy() {
                    self.restart_into(&p);
                }
                self.upd.installed = Some(p);
            }
            Err(e) => {
                self.upd.error = Some(e);
                self.upd.show = true;
            }
        }
    }

    /// Start the new version and close this one.
    pub fn restart_into(&mut self, exe: &Path) {
        self.settings.save();
        match std::process::Command::new(exe).spawn() {
            Ok(_) => self.ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(e) => self.upd.error = Some(format!("{}: {e}", tr("Could not start the new version", "เปิดเวอร์ชันใหม่ไม่ได้"))),
        }
    }

    pub fn check_sources_update(&mut self, manual: bool) {
        let repo = self.settings.update_repo.clone();
        self.spawn(move |m| Msg::SourcesUpdate { manual, res: waku_core::profile::check_remote_sources(m.http(), &repo).map_err(|e| format!("{e:#}")) });
    }

    pub fn on_sources_update(&mut self, manual: bool, res: Result<Option<(String, u32)>, String>) {
        match res {
            Ok(Some((text, rev))) => {
                let (_, edited) = waku_core::profile::local_sources_state();
                if edited || !self.settings.auto_update_sources {
                    self.upd.sources_pending = Some((text, rev));
                    self.upd.sources_note = Some(crate::trf!(
                        "Source update {rev} is available in Settings",
                        "มีอัปเดตแหล่งรุ่น {rev} ในหน้าตั้งค่า"
                    ));
                    if let Some(n) = self.upd.sources_note.clone() {
                        self.notify(n);
                    }
                } else {
                    self.apply_sources(&text, false);
                }
            }
            Ok(None) => {
                if manual {
                    self.upd.sources_note = Some(crate::i18n::tr("Sources are up to date", "แหล่งเป็นรุ่นล่าสุดแล้ว").to_string());
                }
            }
            Err(e) => {
                if manual {
                    self.upd.sources_note = Some(crate::app::first_line(&e).to_string());
                }
            }
        }
    }

    pub fn apply_sources(&mut self, text: &str, backup: bool) {
        match waku_core::profile::apply_sources(text, backup) {
            Ok(saved) => {
                self.upd.sources_pending = None;
                self.reload_sources();
                let note = match saved {
                    Some(b) => {
                        let b = b.display().to_string();
                        crate::trf!("Sources updated. Your previous file was saved as {b}", "อัปเดตแหล่งแล้ว ไฟล์เดิมสำรองไว้ที่ {b}")
                    }
                    None => crate::i18n::tr("Sources updated", "อัปเดตแหล่งแล้ว").to_string(),
                };
                self.upd.sources_note = Some(note.clone());
                self.notify(note);
            }
            Err(e) => self.upd.sources_note = Some(format!("{e:#}")),
        }
    }

    /// The update window: what is new, then the download with its progress.
    pub fn update_modal(&mut self, ctx: &egui::Context) {
        use crate::theme::*;
        use crate::widgets;
        use egui::RichText;
        let Some(r) = self.upd.latest.clone().filter(|_| self.upd.show && self.view.is_none()) else { return };
        let (mut install, mut restart, mut close) = (false, false, false);
        let mb = |b: u64| b as f64 / 1_048_576.0;
        let away = crate::library::modal(ctx, "update", |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new(tr("Update Waku", "อัปเดต Waku")).font(bold(20.0)));
            let size = if r.size > 0 { format!(" · {:.0} MB", mb(r.size)) } else { String::new() };
            ui.label(RichText::new(format!("Windows {VERSION} → {}{size}", r.version)).color(MUTED));
            ui.add_space(12.0);
            ui.label(RichText::new(tr("What's new", "มีอะไรใหม่")).font(bold(15.0)));
            ui.add_space(2.0);
            egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                let notes = if r.notes.is_empty() { tr("Improvements and bug fixes", "ปรับปรุงประสิทธิภาพและแก้ไขข้อผิดพลาด") } else { &r.notes };
                ui.label(RichText::new(notes).size(13.5).color(TEXT));
            });
            ui.add_space(14.0);
            if let Some(e) = &self.upd.error {
                ui.label(RichText::new(e).size(13.0).color(BAD));
                ui.add_space(8.0);
            }
            if let Some(p) = &self.upd.progress {
                let (done, all) = p.lock().map(|g| *g).unwrap_or((0, 0));
                let k = if all > 0 { done as f32 / all as f32 } else { 0.0 };
                ui.add(egui::ProgressBar::new(k).desired_height(8.0).fill(ACCENT));
                ui.add_space(4.0);
                let line = if all > 0 && done >= all { tr("Installing…", "กำลังติดตั้ง…").to_string() } else { format!("{} {:.1} / {:.1} MB", tr("Downloading", "กำลังดาวน์โหลด"), mb(done), mb(all)) };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(line).size(13.0).color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| close = widgets::ghost_button(ui, tr("Hide", "ซ่อน")).clicked());
                });
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                return;
            }
            ui.horizontal(|ui| {
                if self.upd.installed.is_some() {
                    restart = widgets::primary_button(ui, tr("Restart now", "เปิดใหม่ตอนนี้")).clicked();
                } else if dev_build() {
                    ui.label(RichText::new(tr("Development build", "รุ่นสำหรับนักพัฒนา")).color(MUTED));
                } else {
                    install = widgets::primary_button(ui, if self.upd.error.is_some() { tr("Try again", "ลองอีกครั้ง") } else { tr("Update", "อัปเดต") }).clicked();
                }
                close = widgets::ghost_button(ui, tr("Later", "ภายหลัง")).clicked();
            });
        });
        if install {
            self.start_install();
        }
        if let (true, Some(exe)) = (restart, self.upd.installed.clone()) {
            self.restart_into(&exe);
        }
        // a click beside the window must not hide a download
        if close || (away && self.upd.progress.is_none()) {
            self.upd.show = false;
        }
    }

    /// Settings › Updates.
    pub fn updates_section(&mut self, ui: &mut egui::Ui) {
        use crate::theme::*;
        use crate::widgets;
        use egui_phosphor::regular as icon;
        let line = if self.upd.checking {
            tr("Checking…", "กำลังตรวจสอบ…").to_string()
        } else if let Some(e) = self.upd.error.clone() {
            e
        } else if self.upd.installed.is_some() {
            tr("Restart Waku to finish updating", "เปิด Waku ใหม่เพื่ออัปเดตให้เสร็จสมบูรณ์").to_string()
        } else if let Some(p) = &self.upd.progress {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
            let (d, t) = p.lock().map(|g| *g).unwrap_or((0, 0));
            let k = if t > 0 { d * 100 / t } else { 0 };
            crate::trf!("Downloading {k}%", "กำลังดาวน์โหลด {k}%")
        } else if let Some(r) = &self.upd.latest {
            let v = &r.version;
            crate::trf!("Version {v} is available", "มีเวอร์ชัน {v} ให้อัปเดต")
        } else if self.upd.up_to_date {
            crate::trf!("Up to date ({VERSION})", "เป็นเวอร์ชันล่าสุดแล้ว ({VERSION})")
        } else {
            crate::trf!("Version {VERSION}", "เวอร์ชัน {VERSION}")
        };
        let known = self.upd.latest.is_some();
        let title = if known { tr("Update Waku", "อัปเดต Waku") } else { tr("Check for updates", "ตรวจสอบอัปเดต") };
        if widgets::action(ui, icon::ARROWS_CLOCKWISE, title, &line, if known { ACCENT_HI } else { TEXT }) && !self.upd.checking {
            if known {
                self.upd.show = true;
            } else {
                self.check_app_update(true);
            }
            self.check_sources_update(true);
        }
        let mut changed = widgets::toggle(ui, icon::POWER, tr("Check on startup", "ตรวจสอบเมื่อเปิดแอป"), "", &mut self.settings.check_updates);
        changed |= widgets::toggle(ui, icon::BROADCAST, tr("Update sources automatically", "อัปเดตแหล่งที่มาอัตโนมัติ"), "", &mut self.settings.auto_update_sources);
        if changed {
            self.settings.save();
        }
        egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 0)).show(ui, |ui| self.update_details(ui));
    }

    /// What there is to say or do about newer source rules.
    fn update_details(&mut self, ui: &mut egui::Ui) {
        use crate::i18n::tr;
        use crate::theme::*;
        use crate::widgets;
        use egui::RichText;
        if let Some((text, r)) = self.upd.sources_pending.clone() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(crate::trf!("Revision {r} is available", "มีรุ่น {r} แล้ว")).color(ACCENT_HI));
                if widgets::outline_button(ui, tr("Use it (keep a copy of mine)", "ใช้รุ่นใหม่ (สำรองไฟล์เดิมไว้)")).clicked() {
                    self.apply_sources(&text, true);
                }
            });
        }
        if let Some(n) = &self.upd.sources_note {
            ui.label(RichText::new(n).size(12.0).color(DIM));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// zip with a top folder → unpacked flat → swapped over a folder whose files are "in use" (moved aside)
    #[test]
    fn unpack_and_swap() {
        let base = std::env::temp_dir().join(format!("waku-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("app")).unwrap();
        std::fs::write(base.join("app/waku-app.exe"), b"old").unwrap();
        let zp = base.join("u.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            let o = zip::write::SimpleFileOptions::default();
            z.start_file("waku-windows-x64/waku-app.exe", o).unwrap();
            z.write_all(b"new").unwrap();
            z.start_file("waku-windows-x64/libmpv-2.dll", o).unwrap();
            z.write_all(b"dll").unwrap();
            z.finish().unwrap();
        }
        let files = unpack(&zp, &base.join("x")).unwrap();
        assert!(files.contains(&PathBuf::from("waku-app.exe")));
        swap_in(&base.join("x"), &files, &base.join("app")).unwrap();
        assert_eq!(std::fs::read(base.join("app/waku-app.exe")).unwrap(), b"new");
        assert_eq!(std::fs::read(base.join("app/libmpv-2.dll")).unwrap(), b"dll");
        let old: Vec<_> = std::fs::read_dir(base.join("app")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".old-")).collect();
        assert_eq!(old.len(), 1);
        assert_eq!(std::fs::read(old[0].path()).unwrap(), b"old");
        // a file that cannot be copied: everything is as it was before
        let bad = [PathBuf::from("waku-app.exe"), PathBuf::from("missing.dll")];
        std::fs::write(base.join("x/waku-app.exe"), b"newer").unwrap();
        std::fs::write(base.join("app/missing.dll"), b"mine").unwrap();
        assert!(swap_in(&base.join("x"), &bad, &base.join("app")).is_err());
        assert_eq!(std::fs::read(base.join("app/waku-app.exe")).unwrap(), b"new");
        assert_eq!(std::fs::read(base.join("app/missing.dll")).unwrap(), b"mine");
        let _ = std::fs::remove_dir_all(&base);
    }
}
