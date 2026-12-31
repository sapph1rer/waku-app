//! The profile page (the picture at the top left): sign in, the profile, and the sync that keeps My List, history and resume points the same
//! on the phone and here. The work is in waku-core's `account`.

use crate::app::{Msg, WakuApp};
use crate::i18n::tr;
use crate::theme::*;
use crate::{trf, widgets};
use egui::{RichText, TextEdit, Ui, vec2};
use egui_phosphor::regular as icon;
use std::time::{Duration, Instant};
use waku_core::account::{self, Account, Device, Synced};
use waku_core::stats::{Summary, this_month};

/// What the page shows while nobody is signed in.
#[derive(Clone, Copy, PartialEq)]
enum Enter {
    SignIn,
    SignUp,
    Recover,
}

/// The pages behind the profile.
#[derive(Clone, Copy, PartialEq)]
enum Sub {
    Profile,
    Devices,
    Summary,
    Friends,
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Name,
    Password,
    Recovery,
    SignOut,
    Delete,
}

pub struct AccountUi {
    me: Option<Account>,
    enter: Enter,
    username: String,
    recovery: String,
    /// a recovery code the user has not confirmed yet: it cannot be shown again
    code: Option<String>,
    sub: Sub,
    devices: Option<Vec<Device>>,
    /// how many months or years ago, by year, and what was watched then
    period: (u32, bool),
    summary: Option<Summary>,
    /// the device to sign out (no id: all the others)
    out: Option<Device>,
    password: String,
    /// the second field of the form that is open: the new password, or the name
    second: String,
    form: Option<Form>,
    busy: bool,
    error: Option<String>,
    syncing: bool,
    /// when the last sync started (None = one is due)
    pub synced: Option<Instant>,
    sync_error: Option<String>,
    /// which profile picture is loaded, and it (None = the file cannot be read)
    picture: Option<(u64, Option<egui::TextureHandle>)>,
}

impl AccountUi {
    /// The name shown to others.
    pub fn name(&self) -> Option<&str> {
        self.me.as_ref().map(|m| m.name.as_str())
    }
    pub fn username(&self) -> Option<&str> {
        self.me.as_ref().map(|m| m.username.as_str())
    }

    pub fn load() -> Self {
        Self {
            me: Account::load(),
            enter: Enter::SignIn,
            username: String::new(),
            recovery: String::new(),
            code: None,
            devices: None,
            sub: Sub::Profile,
            period: (0, false),
            summary: None,
            out: None,
            password: String::new(),
            second: String::new(),
            form: None,
            busy: false,
            error: None,
            syncing: false,
            synced: None,
            sync_error: None,
            picture: None,
        }
    }
}

/// What an account request brought besides the profile.
pub enum Answer {
    Done,
    Code(Option<String>),
    Devices(Vec<Device>),
}

fn month_name(i: usize) -> &'static str {
    const EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const TH: [&str; 12] = ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"];
    tr(EN[i], TH[i])
}

/// 3 h 20 min
fn length(seconds: f64) -> String {
    let m = (seconds / 60.0).round() as u64;
    let (h, m) = (m / 60, m % 60);
    match (h, m) {
        (0, _) => trf!("{m} min", "{m} นาที"),
        (_, 0) => trf!("{h} h", "{h} ชม."),
        _ => trf!("{h} h {m} min", "{h} ชม. {m} นาที"),
    }
}

/// One bar for each day of `month`, or for each month of a year; the one under the pointer (else the longest) tells its time.
fn bars(ui: &mut Ui, values: &[f64], month: Option<u32>) {
    let most = values.iter().copied().fold(0.0, f64::max);
    let line = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), egui::Sense::hover()).0;
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), egui::Sense::hover());
    let plot = r.with_max_y(r.max.y - 20.0);
    let w = r.width() / values.len() as f32;
    let shown = resp.hover_pos().map(|p| (((p.x - r.min.x) / w) as usize).min(values.len() - 1)).or_else(|| values.iter().position(|v| *v == most).filter(|_| most > 0.0));
    let p = ui.painter();
    for (i, v) in values.iter().enumerate() {
        let x = r.min.x + w * (i as f32 + 0.5);
        if *v > 0.0 {
            let h = (plot.height() * (*v / most) as f32).max(2.0);
            let bar = egui::Rect::from_min_max(egui::pos2(x, plot.max.y - h), egui::pos2(x, plot.max.y)).expand2(vec2(((w - 2.0) / 2.0).min(12.0), 0.0));
            p.rect_filled(bar, egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 }, if shown == Some(i) { ACCENT } else { ACCENT.gamma_multiply(0.55) });
        }
        if month.is_none() || i == 0 || (i + 1) % 5 == 0 && i < 30 {
            p.text(egui::pos2(x, r.max.y), egui::Align2::CENTER_BOTTOM, i + 1, regular(11.5), MUTED);
        }
    }
    p.hline(plot.x_range(), plot.max.y, egui::Stroke::new(1.0, LINE));
    let text = match shown {
        Some(i) => {
            let name = month.map_or_else(|| month_name(i).to_string(), |m| format!("{} {}", i + 1, month_name(m as usize - 1)));
            format!("{name}  {}", length(values[i]))
        }
        None => tr("Nothing watched in this period", "ไม่มีการดูในช่วงนี้").into(),
    };
    p.text(line.left_top(), egui::Align2::LEFT_TOP, text, regular(13.0), MUTED);
}

fn say(e: &anyhow::Error) -> String {
    let (en, th) = account::explain(e);
    tr(en, th).to_string()
}

/// The middle of a picture as a small upright square JPEG, without the place and time a photo carries.
#[cfg(windows)]
fn square(path: &std::path::Path) -> image::ImageResult<Vec<u8>> {
    use image::{DynamicImage, ImageDecoder, ImageReader};
    let mut d = ImageReader::open(path)?.with_guessed_format()?.into_decoder()?;
    let turn = d.orientation()?;
    let mut i = DynamicImage::from_decoder(d)?;
    i.apply_orientation(turn);
    let i = i.resize_to_fill(384, 384, image::imageops::FilterType::Triangle).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&i)?;
    Ok(out)
}

impl WakuApp {
    /// An account request in the background; what it answers comes back as `Msg::Account`.
    fn account_job(&mut self, f: impl FnOnce() -> anyhow::Result<Answer> + Send + 'static) {
        self.acct.busy = true;
        self.acct.error = None;
        self.spawn(move |_| Msg::Account(f().map_err(|e| say(&e))));
    }

    pub fn on_account(&mut self, r: Result<Answer, String>) {
        let a = &mut self.acct;
        a.busy = false;
        let before = a.me.take().map(|m| m.username);
        a.me = Account::load();
        match r {
            Ok(Answer::Devices(d)) => (a.devices, a.out) = (Some(d), None),
            Ok(done) => {
                if let Answer::Code(c) = done {
                    a.code = c;
                }
                (a.form, a.synced, a.sync_error, a.enter) = (None, None, None, Enter::SignIn);
                a.password.clear();
                a.second.clear();
                a.recovery.clear();
            }
            Err(e) => a.error = Some(e),
        }
        if before != a.me.as_ref().map(|m| m.username.clone()) {
            a.picture = None;
            a.sub = Sub::Profile;
        }
    }

    /// Every frame: sync at the start, after the player closed, and every five minutes of use.
    pub fn account_tick(&mut self) {
        let a = &self.acct;
        if a.me.is_none() || a.syncing || a.busy || a.synced.is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
            return;
        }
        self.acct.syncing = true;
        self.acct.synced = Some(Instant::now());
        let lib = self.lib.for_sync(&self.settings);
        self.spawn(move |m| Msg::Synced(account::sync(&lib, |s| m.is_private(s)).map(Box::new).map_err(|e| say(&e))));
    }

    pub fn on_synced(&mut self, r: Result<Box<Synced>, String>) {
        self.acct.syncing = false;
        self.acct.me = Account::load();
        self.acct.sync_error = match r {
            // signed out while it ran: what came is not taken
            Ok(s) if self.acct.me.is_some() => {
                if self.lib.synced(*s, &mut self.settings) {
                    crate::i18n::set(crate::i18n::Lang::from_code(&self.settings.language));
                }
                None
            }
            Ok(_) => None,
            Err(e) => Some(e),
        };
        if self.acct.me.is_none() {
            self.acct.error = self.acct.sync_error.take(); // signed out from another device: say so
        }
    }

    /// The window is closing: send what changed since the last sync, but never keep the user waiting for it.
    pub fn account_exit(&mut self) {
        if self.acct.me.is_none() || self.acct.syncing {
            return;
        }
        let (lib, m) = (self.lib.for_sync(&self.settings), self.mgr.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(account::sync(&lib, |s| m.is_private(s))));
        if let Ok(Ok(s)) = rx.recv_timeout(Duration::from_secs(3)) {
            self.lib.synced(s, &mut self.settings);
        }
    }

    /// The user's picture, else the first letter of the name, else a person.
    pub fn paint_avatar(&mut self, p: &egui::Painter, c: egui::Pos2, r: f32) {
        let Some(me) = &self.acct.me else {
            p.circle_filled(c, r, PANEL_HI);
            p.text(c, egui::Align2::CENTER_CENTER, icon::USER, regular(r * 1.1), MUTED);
            return;
        };
        if me.avatar == 0 {
            self.acct.picture = None;
        } else if self.acct.picture.as_ref().is_none_or(|p| p.0 != me.avatar) {
            // tried once per picture: a file that cannot be read is not opened every frame
            let i = std::fs::read(account::avatar_path()).ok().and_then(|b| image::load_from_memory(&b).ok()).map(|i| i.to_rgba8()).unwrap_or_default();
            let ci = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
            self.acct.picture = Some((me.avatar, (i.width() > 0).then(|| self.ctx.load_texture("avatar", ci, egui::TextureOptions::LINEAR))));
        }
        if let Some((_, Some(t))) = &self.acct.picture {
            widgets::circle_image(p, t.id(), c, r, egui::Color32::WHITE);
        } else {
            p.circle_filled(c, r, SELECT);
            let letter: String = me.name.chars().take(1).flat_map(char::to_uppercase).collect();
            p.text(c, egui::Align2::CENTER_CENTER, letter, bold(r * 0.85), egui::Color32::WHITE);
        }
    }

    pub fn profile_page(&mut self, ui: &mut Ui) {
        // one column in the middle, like the phone
        let w = ui.available_width().min(520.0);
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - w) / 2.0);
            ui.vertical(|ui| {
                ui.set_width(w);
                match self.acct.me.clone() {
                    None => self.sign_in(ui),
                    Some(me) if self.acct.sub == Sub::Devices => self.devices(ui, &me),
                    Some(_) if self.acct.sub == Sub::Summary => self.summary(ui),
                    Some(_) if self.acct.sub == Sub::Friends => {
                        if self.friends_page(ui) {
                            self.acct.sub = Sub::Profile;
                        }
                    }
                    Some(me) => self.profile(ui, &me),
                }
            });
        });
        let Some(code) = self.acct.code.clone() else { return };
        crate::library::modal(ui.ctx(), "recovery-code", |ui| {
            ui.label(RichText::new(tr("Recovery code", "รหัสกู้คืนบัญชี")).font(bold(18.0)));
            ui.add_space(8.0);
            let note = tr(
                "Use it to set a new password if you forget yours. Keep it somewhere safe. It is shown only once.",
                "ใช้ตั้งรหัสผ่านใหม่เมื่อลืมรหัสผ่าน โปรดเก็บไว้ในที่ปลอดภัย รหัสนี้จะแสดงเพียงครั้งเดียว",
            );
            ui.label(RichText::new(note).color(MUTED));
            ui.add_space(14.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(&code).monospace().size(20.0).color(TEXT)));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, tr("I saved it", "บันทึกแล้ว")).clicked() {
                    self.acct.code = None;
                }
                if widgets::ghost_button(ui, tr("Copy", "คัดลอก")).clicked() {
                    ui.ctx().copy_text(code.clone());
                }
            });
        });
    }

    fn sign_in(&mut self, ui: &mut Ui) {
        let a = &mut self.acct;
        let mut job = None;
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Waku").font(bold(40.0)).color(ACCENT_HI));
            ui.add_space(18.0);
            let name = match a.enter {
                Enter::SignIn => tr("Sign in", "เข้าสู่ระบบ"),
                Enter::SignUp => tr("Create account", "สร้างบัญชี"),
                Enter::Recover => tr("Set a new password", "ตั้งรหัสผ่านใหม่"),
            };
            let (new, recover) = (a.enter != Enter::SignIn, a.enter == Enter::Recover);
            ui.label(RichText::new(name).font(bold(24.0)));
            let line = if recover {
                tr("Use the recovery code you received when you created the account", "ใช้รหัสกู้คืนที่ได้รับเมื่อสร้างบัญชี")
            } else {
                tr("Sync your list and watch history across devices", "ซิงก์รายการและประวัติการดูทุกอุปกรณ์")
            };
            ui.label(RichText::new(line).color(MUTED));
            ui.add_space(20.0);
            let size = vec2(340.0, 40.0);
            let field = |ui: &mut Ui, text: &mut String, hint: &str, max: usize, secret: bool| {
                ui.add_sized(size, TextEdit::singleline(text).vertical_align(egui::Align::Center).margin(egui::Margin::symmetric(12, 8)).password(secret).char_limit(max).hint_text(hint))
            };
            let rule = |ui: &mut Ui, on: bool, text: &str| {
                if on {
                    ui.label(RichText::new(text).size(12.0).color(MUTED));
                }
                ui.add_space(8.0);
            };
            field(ui, &mut a.username, tr("Username", "ชื่อผู้ใช้"), 20, false);
            rule(ui, a.enter == Enter::SignUp, tr("3-20 characters: a-z, 0-9 and _", "3-20 ตัวอักษร ใช้ a-z, 0-9 และ _"));
            if recover {
                field(ui, &mut a.recovery, tr("Recovery code", "รหัสกู้คืน"), 40, false);
                rule(ui, false, "");
            }
            let hint = if recover { tr("New password", "รหัสผ่านใหม่") } else { tr("Password", "รหัสผ่าน") };
            let enter = field(ui, &mut a.password, hint, 128, true).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            rule(ui, new, tr("At least 8 characters", "อย่างน้อย 8 ตัวอักษร"));
            if let Some(e) = &a.error {
                ui.label(RichText::new(e).color(BAD));
                ui.add_space(6.0);
            }
            let ready = !a.busy && a.username.trim().len() >= 3 && a.password.chars().count() >= if new { 8 } else { 1 } && (!recover || a.recovery.len() >= 20);
            let label = if a.busy { tr("Please wait…", "รอสักครู่…") } else { name };
            let button = egui::Button::new(RichText::new(label).font(bold(15.0)).color(egui::Color32::WHITE)).fill(ACCENT).corner_radius(egui::CornerRadius::same(20)).min_size(size);
            let click = ui.add_enabled(ready, button).clicked();
            ui.add_space(10.0);
            let link = |ui: &mut Ui, ask: &str, other: &str| {
                let mut line = egui::text::LayoutJob::default();
                line.append(ask, 0.0, egui::TextFormat::simple(regular(14.0), MUTED));
                line.append(other, if ask.is_empty() { 0.0 } else { 6.0 }, egui::TextFormat::simple(bold(14.0), ACCENT_HI));
                ui.add_enabled(!a.busy, egui::Button::new(line).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
            };
            let mut to = None;
            if recover {
                ui.label(RichText::new(tr("All other devices will be signed out.", "อุปกรณ์อื่นทั้งหมดจะออกจากระบบ")).size(12.5).color(MUTED));
                ui.add_space(6.0);
            } else if !new {
                if link(ui, "", tr("Forgot password?", "ลืมรหัสผ่าน?")) {
                    to = Some(Enter::Recover);
                }
                ui.add_space(6.0);
            }
            let (ask, other) = if recover {
                ("", tr("Sign in", "เข้าสู่ระบบ"))
            } else if new {
                (tr("Already have an account?", "มีบัญชีอยู่แล้ว?"), tr("Sign in", "เข้าสู่ระบบ"))
            } else {
                (tr("New to Waku?", "ยังไม่มีบัญชี?"), tr("Create account", "สมัครสมาชิก"))
            };
            if link(ui, ask, other) {
                to = Some(if new { Enter::SignIn } else { Enter::SignUp });
            }
            if ready && (click || enter) {
                job = Some((a.enter, a.username.trim().to_string(), a.password.clone(), a.recovery.clone()));
            }
            if let Some(to) = to {
                (a.enter, a.error) = (to, None);
            }
        });
        if let Some((how, u, p, code)) = job {
            self.account_job(move || match how {
                Enter::SignIn => Account::sign_in(&u, &p).map(|_| Answer::Done),
                Enter::SignUp => Account::sign_up(&u, &p).map(Answer::Code),
                Enter::Recover => Account::recover(&u, &code, &p).map(Answer::Code),
            });
        }
    }

    fn profile(&mut self, ui: &mut Ui, me: &Account) {
        let busy = self.acct.busy;
        let mut pick = false;
        ui.vertical_centered(|ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(112.0, 112.0), egui::Sense::click());
            self.paint_avatar(ui.painter(), r.center(), 56.0);
            if cfg!(windows) {
                let c = r.max - vec2(16.0, 16.0);
                ui.painter().circle_filled(c, 17.0, ACCENT);
                ui.painter().text(c, egui::Align2::CENTER_CENTER, icon::CAMERA, regular(18.0), egui::Color32::WHITE);
                pick = !busy && resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tr("Change picture", "เปลี่ยนรูปโปรไฟล์")).clicked();
            }
            ui.add_space(8.0);
            ui.label(RichText::new(&me.name).font(bold(24.0)));
            ui.label(RichText::new(format!("@{}", me.username)).color(MUTED));
        });
        ui.add_space(16.0);
        let seen = self.lib.progress.values().filter(|p| p.dur > 0.0 && p.pos / p.dur >= 0.9).count();
        let hours = self.lib.progress.values().map(|p| p.pos).sum::<f64>() / 3600.0;
        ui.columns(3, |c| {
            for (ui, (n, what)) in c.iter_mut().zip([
                (self.lib.my_list.len().to_string(), tr("In My List", "รายการ")),
                (seen.to_string(), tr("Episodes watched", "ตอนที่ดูจบ")),
                (format!("{hours:.0}"), tr("Hours", "ชั่วโมง")),
            ]) {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(n).font(bold(20.0)));
                    ui.label(RichText::new(what).size(13.0).color(MUTED));
                });
            }
        });

        let when = self.lib.sync.when;
        let line = if self.acct.syncing {
            tr("Syncing…", "กำลังซิงก์…").to_string()
        } else if let Some(e) = &self.acct.sync_error {
            e.clone()
        } else if when == 0 {
            tr("Not synced yet", "ยังไม่ได้ซิงก์").to_string()
        } else {
            let ago = crate::i18n::ago(when);
            trf!("Last synced {ago}", "ล่าสุด {ago}")
        };
        let mut open = None;
        ui.add_enabled_ui(!busy, |ui| {
            widgets::group(ui, "", |ui| {
                let n = self.friends.all.news();
                if widgets::action(ui, icon::USERS, tr("Friends", "เพื่อน"), &if n > 0 { trf!("{n} new", "รายการใหม่ {n} รายการ") } else { String::new() }, TEXT) {
                    self.acct.sub = Sub::Friends;
                    self.friends.look();
                }
                if widgets::action(ui, icon::CHART_BAR, tr("Watch summary", "สรุปการดู"), "", TEXT) {
                    (self.acct.sub, self.acct.period, self.acct.summary) = (Sub::Summary, (0, false), None);
                }
                if widgets::action(ui, icon::ARROWS_CLOCKWISE, tr("Sync", "ซิงก์ข้อมูล"), &line, TEXT) {
                    self.acct.synced = None;
                }
            });
            widgets::group(ui, "", |ui| {
                if widgets::action(ui, icon::IDENTIFICATION_CARD, tr("Display name", "ชื่อที่แสดง"), &me.name, TEXT) {
                    open = Some(Form::Name);
                }
                if me.avatar > 0 && widgets::action(ui, icon::IMAGE_BROKEN, tr("Remove picture", "ลบรูปโปรไฟล์"), "", TEXT) {
                    let me = me.clone();
                    self.account_job(move || me.set_avatar(Vec::new()).map(|_| Answer::Done));
                }
                if widgets::action(ui, icon::KEY, tr("Change password", "เปลี่ยนรหัสผ่าน"), "", TEXT) {
                    open = Some(Form::Password);
                }
                let has = if me.recovery { tr("Created", "สร้างแล้ว") } else { tr("Not created. Without it a forgotten password cannot be reset.", "ยังไม่ได้สร้าง หากลืมรหัสผ่านจะกู้คืนบัญชีไม่ได้") };
                if widgets::action(ui, icon::LIFEBUOY, tr("Recovery code", "รหัสกู้คืนบัญชี"), has, TEXT) {
                    open = Some(Form::Recovery);
                }
                if widgets::action(ui, icon::DEVICES, tr("Signed-in devices", "อุปกรณ์ที่เข้าสู่ระบบ"), "", TEXT) {
                    (self.acct.sub, self.acct.devices) = (Sub::Devices, None);
                    let me = me.clone();
                    self.account_job(move || me.devices().map(Answer::Devices));
                }
            });
            widgets::group(ui, "", |ui| {
                if widgets::action(ui, icon::SIGN_OUT, tr("Sign out", "ออกจากระบบ"), "", TEXT) {
                    open = Some(Form::SignOut);
                }
                if widgets::action(ui, icon::TRASH, tr("Delete account", "ลบบัญชี"), "", BAD) {
                    open = Some(Form::Delete);
                }
            });
        });
        if let Some(f) = open {
            let a = &mut self.acct;
            a.form = Some(f);
            a.password.clear();
            a.second = if f == Form::Name { me.name.clone() } else { String::new() };
            a.error = None;
        }
        #[cfg(windows)]
        if pick {
            let me = me.clone();
            self.account_job(move || {
                let Some(p) = rfd::FileDialog::new().add_filter(tr("Pictures", "รูปภาพ"), &["png", "jpg", "jpeg", "webp", "gif"]).pick_file() else { return Ok(Answer::Done) };
                let jpeg = square(&p).map_err(|_| account::Problem("bad_picture".into()))?;
                me.set_avatar(jpeg).map(|_| Answer::Done)
            });
        }
        #[cfg(not(windows))]
        let _ = pick;
        match self.acct.form {
            Some(form) => self.account_form(ui, me, form),
            None => {
                if let Some(e) = &self.acct.error {
                    ui.add_space(10.0);
                    ui.label(RichText::new(e).color(BAD));
                }
            }
        }
    }

    /// How much was watched, a month or a year at a time.
    fn summary(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, icon::ARROW_LEFT).clicked() {
                self.acct.sub = Sub::Profile;
            }
            ui.label(RichText::new(tr("Watch summary", "สรุปการดู")).font(bold(22.0)));
        });
        ui.add_space(10.0);
        let (mut back, mut yearly) = self.acct.period;
        let (y, m) = this_month();
        ui.horizontal(|ui| {
            yearly = widgets::segmented(ui, &[tr("Month", "รายเดือน").into(), tr("Year", "รายปี").into()], yearly as usize) == 1;
            if yearly != self.acct.period.1 {
                back = 0;
            }
            ui.add_space(16.0);
            back += widgets::ghost_button(ui, icon::CARET_LEFT).on_hover_text(tr("Earlier", "ก่อนหน้า")).clicked() as u32;
            let n = y * 12 + m as i64 - 1 - back as i64;
            let title = if yearly { (y - back as i64).to_string() } else { format!("{} {}", month_name(n.rem_euclid(12) as usize), n.div_euclid(12)) };
            ui.add_sized(vec2(150.0, 28.0), egui::Label::new(RichText::new(title).font(bold(16.0))));
            if ui.add_enabled_ui(back > 0, |ui| widgets::ghost_button(ui, icon::CARET_RIGHT).on_hover_text(tr("Later", "ถัดไป")).clicked()).inner {
                back -= 1;
            }
        });
        if (back, yearly) != self.acct.period {
            (self.acct.period, self.acct.summary) = ((back, yearly), None);
        }
        let n = y * 12 + m as i64 - 1 - back as i64;
        let (year, month) = if yearly { (y - back as i64, None) } else { (n.div_euclid(12), Some(n.rem_euclid(12) as u32 + 1)) };
        let hidden = |s: &str| !self.settings.adult_sources && self.mgr.is_private(s);
        let s = self.acct.summary.get_or_insert_with(|| self.lib.summary(year, month, hidden)).clone();

        ui.add_space(8.0);
        egui::Frame::new().fill(BAR).corner_radius(egui::CornerRadius::same(12)).inner_margin(egui::Margin::same(18)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(length(s.seconds)).font(bold(30.0)));
            let n = s.episodes;
            ui.label(RichText::new(if n > 0 { trf!("{n} episodes finished", "ดูจบ {n} ตอน") } else { tr("Total time", "เวลาดูทั้งหมด").into() }).color(MUTED));
            ui.add_space(14.0);
            bars(ui, &s.bars, month);
        });
        if !s.shows.is_empty() {
            ui.add_space(16.0);
            ui.label(RichText::new(tr("Most watched", "ดูมากที่สุด")).font(bold(14.0)).color(MUTED));
        }
        for (i, x) in s.shows.iter().take(20).enumerate() {
            ui.add_space(6.0);
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 84.0), egui::Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let view = self.card_view(&x.card);
            let referer = self.referer(&x.card.source);
            let hv = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            ui.painter().rect_filled(r, egui::CornerRadius::same(12), widgets::lerp_color(BAR, CARD_HI, hv));
            ui.painter().text(egui::pos2(r.min.x + 22.0, r.center().y), egui::Align2::CENTER_CENTER, i + 1, bold(15.0), MUTED);
            let pic = egui::Rect::from_min_size(r.min + vec2(44.0, 9.0), vec2(46.0, 66.0));
            widgets::poster(ui, &mut self.images, view.poster.as_deref(), &referer, pic, 8);
            let title = widgets::wrapped(ui, &view.title, bold(15.0), TEXT, r.max.x - pic.max.x - 28.0, 1);
            ui.painter().galley(egui::pos2(pic.max.x + 14.0, r.min.y + 18.0), title, TEXT);
            let n = x.episodes;
            let line = length(x.seconds) + &if n > 0 { trf!(" · {n} episodes", " · {n} ตอน") } else { String::new() };
            ui.painter().text(egui::pos2(pic.max.x + 14.0, r.min.y + 54.0), egui::Align2::LEFT_CENTER, line, regular(13.0), MUTED);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &view.title));
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.open(&x.card);
            }
        }
    }

    /// Where the account is signed in; each can be signed out from here.
    fn devices(&mut self, ui: &mut Ui, me: &Account) {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, icon::ARROW_LEFT).clicked() {
                (self.acct.sub, self.acct.error) = (Sub::Profile, None);
            }
            ui.label(RichText::new(tr("Signed-in devices", "อุปกรณ์ที่เข้าสู่ระบบ")).font(bold(22.0)));
        });
        if let Some(e) = self.acct.error.as_ref().filter(|_| self.acct.out.is_none()) {
            ui.label(RichText::new(e).color(BAD));
        }
        let Some(list) = self.acct.devices.clone() else {
            if self.acct.busy {
                widgets::loading(ui, tr("Loading…", "กำลังโหลด…"));
            }
            return;
        };
        let glyph = |d: &Device| if d.name.ends_with(" PC") { icon::DESKTOP } else if d.name.is_empty() { icon::DEVICES } else { icon::DEVICE_MOBILE };
        let name = |d: &Device| if d.name.is_empty() { tr("Unknown device", "ไม่ทราบชื่ออุปกรณ์").to_string() } else { d.name.clone() };
        let (here, others): (Vec<_>, Vec<_>) = list.into_iter().partition(|d| d.here);
        widgets::group(ui, tr("This device", "อุปกรณ์นี้"), |ui| {
            for d in &here {
                widgets::setting(ui, glyph(d), &name(d), "", |_| {});
            }
        });
        if !others.is_empty() {
            widgets::group(ui, tr("Other devices", "อุปกรณ์อื่น"), |ui| {
                for d in &others {
                    let ago = crate::i18n::ago(d.used);
                    if widgets::action(ui, glyph(d), &name(d), &trf!("Last used {ago}", "ใช้ล่าสุด {ago}"), TEXT) {
                        self.acct.out = Some(d.clone());
                    }
                }
                if others.len() > 1 && widgets::action(ui, icon::SIGN_OUT, tr("Sign out all other devices", "ออกจากระบบอุปกรณ์อื่นทั้งหมด"), "", BAD) {
                    self.acct.out = Some(Device::default());
                }
            });
        }
        let Some(d) = self.acct.out.clone() else { return };
        let who = if d.id.is_empty() { tr("All other devices", "อุปกรณ์อื่นทั้งหมด").to_string() } else { name(&d) };
        let (mut go, mut close) = (false, false);
        let away = crate::library::modal(ui.ctx(), "device-out", |ui| {
            ui.label(RichText::new(tr("Sign out?", "ออกจากระบบ?")).font(bold(18.0)));
            ui.add_space(8.0);
            ui.label(RichText::new(trf!("{who} will need to sign in again to sync.", "{who} จะต้องเข้าสู่ระบบใหม่เพื่อซิงก์ข้อมูล")).color(MUTED));
            if let Some(e) = &self.acct.error {
                ui.label(RichText::new(e).color(BAD));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let text = if self.acct.busy { tr("Please wait…", "รอสักครู่…") } else { tr("Sign out", "ออกจากระบบ") };
                go = ui.add_enabled_ui(!self.acct.busy, |ui| widgets::primary_button(ui, text)).inner.clicked();
                close = widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
            });
        });
        if go {
            let me = me.clone();
            self.account_job(move || me.sign_out_device((!d.id.is_empty()).then_some(d.id.as_str())).map(Answer::Devices));
        } else if (close || away) && !self.acct.busy {
            (self.acct.out, self.acct.error) = (None, None);
        }
    }

    /// The dialog of one profile action; it stays open, and says why, when its request fails.
    fn account_form(&mut self, ui: &Ui, me: &Account, form: Form) {
        let a = &mut self.acct;
        let (title, button, note) = match form {
            Form::Name => (tr("Display name", "ชื่อที่แสดง"), tr("Save", "บันทึก"), ""),
            Form::Password => (tr("Change password", "เปลี่ยนรหัสผ่าน"), tr("Change", "เปลี่ยน"), tr("All other devices will be signed out.", "อุปกรณ์อื่นทั้งหมดจะออกจากระบบ")),
            Form::Recovery => (
                tr("Create recovery code", "สร้างรหัสกู้คืน"),
                tr("Create", "สร้าง"),
                if me.recovery { tr("The previous code will stop working.", "รหัสกู้คืนเดิมจะใช้ไม่ได้อีก") } else { "" },
            ),
            Form::SignOut => (tr("Sign out?", "ออกจากระบบ?"), tr("Sign out", "ออกจากระบบ"), tr("Your list and history stay on this PC.", "รายการและประวัติในอุปกรณ์นี้จะยังคงอยู่")),
            Form::Delete => (
                tr("Delete account?", "ลบบัญชี?"),
                tr("Delete account", "ลบบัญชี"),
                tr("Your account and synced data will be permanently deleted.", "บัญชีและข้อมูลที่ซิงก์ไว้จะถูกลบถาวร และไม่สามารถกู้คืนได้"),
            ),
        };
        let (mut go, mut close) = (false, false);
        let away = crate::library::modal(ui.ctx(), "account-form", |ui| {
            ui.label(RichText::new(title).font(bold(18.0)));
            ui.add_space(8.0);
            if !note.is_empty() {
                ui.label(RichText::new(note).color(MUTED));
                ui.add_space(8.0);
            }
            let field = |ui: &mut Ui, text: &mut String, hint: &str, max: usize, secret: bool| {
                ui.add_sized(vec2(360.0, 36.0), TextEdit::singleline(text).vertical_align(egui::Align::Center).margin(egui::Margin::symmetric(10, 6)).password(secret).char_limit(max).hint_text(hint));
                ui.add_space(6.0);
            };
            if matches!(form, Form::Password | Form::Recovery | Form::Delete) {
                field(ui, &mut a.password, tr("Current password", "รหัสผ่านปัจจุบัน"), 128, true);
            }
            match form {
                Form::Name => field(ui, &mut a.second, tr("Name", "ชื่อ"), 30, false),
                Form::Password => field(ui, &mut a.second, tr("New password (8+ characters)", "รหัสผ่านใหม่ (อย่างน้อย 8 ตัวอักษร)"), 128, true),
                _ => {}
            }
            if let Some(e) = &a.error {
                ui.label(RichText::new(e).color(BAD));
            }
            ui.add_space(8.0);
            let ready = !a.busy
                && match form {
                    Form::Name => !a.second.trim().is_empty(),
                    Form::Password => !a.password.is_empty() && a.second.chars().count() >= 8,
                    Form::SignOut => true,
                    Form::Recovery | Form::Delete => !a.password.is_empty(),
                };
            ui.horizontal(|ui| {
                go = ui.add_enabled_ui(ready, |ui| widgets::primary_button(ui, if a.busy { tr("Please wait…", "รอสักครู่…") } else { button })).inner.clicked();
                close = widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
            });
        });
        if (close || away) && !a.busy {
            (a.form, a.error) = (None, None);
            a.password.clear();
            a.second.clear();
        } else if go {
            let (me, old, second) = (me.clone(), a.password.clone(), a.second.clone());
            let (lib, m) = (self.lib.for_sync(&self.settings), self.mgr.clone());
            self.account_job(move || match form {
                Form::Name => me.rename(&second).map(|_| Answer::Done),
                Form::Password => me.change_password(&old, &second).map(|_| Answer::Done),
                Form::Recovery => me.new_recovery(&old).map(|c| Answer::Code(Some(c))),
                Form::SignOut => {
                    let _ = account::sync(&lib, |s| m.is_private(s)); // what changed since the last one goes along
                    me.sign_out();
                    Ok(Answer::Done)
                }
                Form::Delete => me.delete(&old).map(|_| Answer::Done),
            });
        }
    }
}
