//! The profile page (the picture at the top left): sign in, the profile, and the sync that keeps My List, history and resume points the same
//! on the phone and here. The work is in waku-core's `account`.

use crate::app::{Msg, WakuApp};
use crate::i18n::tr;
use crate::theme::*;
use crate::{trf, widgets};
use egui::{RichText, TextEdit, Ui, vec2};
use egui_phosphor::regular as icon;
use std::time::{Duration, Instant};
use waku_core::account::{self, Account, Synced};

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Name,
    Password,
    SignOut,
    Delete,
}

pub struct AccountUi {
    me: Option<Account>,
    new: bool,
    username: String,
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
    pub fn load() -> Self {
        Self {
            me: Account::load(),
            new: false,
            username: String::new(),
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
    fn account_job(&mut self, f: impl FnOnce() -> anyhow::Result<()> + Send + 'static) {
        self.acct.busy = true;
        self.acct.error = None;
        self.spawn(move |_| Msg::Account(f().map_err(|e| say(&e))));
    }

    pub fn on_account(&mut self, r: Result<(), String>) {
        let a = &mut self.acct;
        a.busy = false;
        let before = a.me.take().map(|m| m.username);
        a.me = Account::load();
        match r {
            Ok(()) => {
                (a.form, a.synced, a.sync_error) = (None, None, None);
                a.password.clear();
                a.second.clear();
            }
            Err(e) => a.error = Some(e),
        }
        if before != a.me.as_ref().map(|m| m.username.clone()) {
            a.picture = None;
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
        let lib = self.lib.clone();
        self.spawn(move |m| Msg::Synced(account::sync(&lib, |s| m.is_private(s)).map(Box::new).map_err(|e| say(&e))));
    }

    pub fn on_synced(&mut self, r: Result<Box<Synced>, String>) {
        self.acct.syncing = false;
        self.acct.me = Account::load();
        self.acct.sync_error = match r {
            // signed out while it ran: what came is not taken
            Ok(s) if self.acct.me.is_some() => {
                self.lib.synced(*s);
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
        let (lib, m) = (self.lib.clone(), self.mgr.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(account::sync(&lib, |s| m.is_private(s))));
        if let Ok(Ok(s)) = rx.recv_timeout(Duration::from_secs(3)) {
            self.lib.synced(s);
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
                    Some(me) => self.profile(ui, &me),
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
            ui.label(RichText::new(if a.new { tr("Create account", "สร้างบัญชี") } else { tr("Sign in", "เข้าสู่ระบบ") }).font(bold(24.0)));
            ui.label(RichText::new(tr("Sync your list and watch history across devices", "ซิงก์รายการและประวัติการดูทุกอุปกรณ์")).color(MUTED));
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
            rule(ui, a.new, tr("3-20 characters: a-z, 0-9 and _", "3-20 ตัวอักษร ใช้ a-z, 0-9 และ _"));
            let enter = field(ui, &mut a.password, tr("Password", "รหัสผ่าน"), 128, true).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            rule(ui, a.new, tr("At least 8 characters", "อย่างน้อย 8 ตัวอักษร"));
            if let Some(e) = &a.error {
                ui.label(RichText::new(e).color(BAD));
                ui.add_space(6.0);
            }
            let ready = !a.busy && a.username.trim().len() >= 3 && a.password.chars().count() >= if a.new { 8 } else { 1 };
            let label = if a.busy {
                tr("Please wait…", "รอสักครู่…")
            } else if a.new {
                tr("Create account", "สร้างบัญชี")
            } else {
                tr("Sign in", "เข้าสู่ระบบ")
            };
            let button = egui::Button::new(RichText::new(label).font(bold(15.0)).color(egui::Color32::WHITE)).fill(ACCENT).corner_radius(egui::CornerRadius::same(20)).min_size(size);
            let click = ui.add_enabled(ready, button).clicked();
            ui.add_space(10.0);
            if a.new {
                ui.label(RichText::new(tr("Remember your password. A forgotten password cannot be recovered.", "โปรดจำรหัสผ่านให้ดี หากลืมจะไม่สามารถกู้คืนบัญชีได้")).size(12.5).color(MUTED));
                ui.add_space(6.0);
            }
            let (ask, other) = if a.new {
                (tr("Already have an account?", "มีบัญชีอยู่แล้ว?"), tr("Sign in", "เข้าสู่ระบบ"))
            } else {
                (tr("New to Waku?", "ยังไม่มีบัญชี?"), tr("Create account", "สมัครสมาชิก"))
            };
            let mut line = egui::text::LayoutJob::default();
            line.append(ask, 0.0, egui::TextFormat::simple(regular(14.0), MUTED));
            line.append(other, 6.0, egui::TextFormat::simple(bold(14.0), ACCENT_HI));
            if ui.add_enabled(!a.busy, egui::Button::new(line).frame(false)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                (a.new, a.error) = (!a.new, None);
            }
            if ready && (click || enter) {
                job = Some((a.new, a.username.trim().to_string(), a.password.clone()));
            }
        });
        if let Some((new, u, p)) = job {
            self.account_job(move || if new { Account::sign_up(&u, &p) } else { Account::sign_in(&u, &p) }.map(|_| ()));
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
                    self.account_job(move || me.set_avatar(Vec::new()).map(|_| ()));
                }
                if widgets::action(ui, icon::KEY, tr("Change password", "เปลี่ยนรหัสผ่าน"), "", TEXT) {
                    open = Some(Form::Password);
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
                let Some(p) = rfd::FileDialog::new().add_filter(tr("Pictures", "รูปภาพ"), &["png", "jpg", "jpeg", "webp", "gif"]).pick_file() else { return Ok(()) };
                let jpeg = square(&p).map_err(|_| account::Problem("bad_picture".into()))?;
                me.set_avatar(jpeg).map(|_| ())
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

    /// The dialog of one profile action; it stays open, and says why, when its request fails.
    fn account_form(&mut self, ui: &Ui, me: &Account, form: Form) {
        let a = &mut self.acct;
        let (title, button, note) = match form {
            Form::Name => (tr("Display name", "ชื่อที่แสดง"), tr("Save", "บันทึก"), ""),
            Form::Password => (tr("Change password", "เปลี่ยนรหัสผ่าน"), tr("Change", "เปลี่ยน"), tr("All other devices will be signed out.", "อุปกรณ์อื่นทั้งหมดจะออกจากระบบ")),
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
            if matches!(form, Form::Password | Form::Delete) {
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
                    Form::Delete => !a.password.is_empty(),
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
            let (lib, m) = (self.lib.clone(), self.mgr.clone());
            self.account_job(move || match form {
                Form::Name => me.rename(&second).map(|_| ()),
                Form::Password => me.change_password(&old, &second),
                Form::SignOut => {
                    let _ = account::sync(&lib, |s| m.is_private(s)); // what changed since the last one goes along
                    me.sign_out();
                    Ok(())
                }
                Form::Delete => me.delete(&old),
            });
        }
    }
}
