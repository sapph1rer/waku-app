//! Friends: found by username, sent anime and watch party invitations, and seen watching (when they show it).
//! The work is in waku-core's `friends`.

use crate::app::{Msg, WakuApp};
use crate::i18n::tr;
use crate::theme::*;
use crate::{trf, widgets};
use egui::{Align2, Color32, RichText, TextEdit, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use waku_core::account::Account;
use waku_core::friends::{Body, Friends, Person};

#[derive(Default)]
pub struct FriendsUi {
    pub all: Friends,
    /// whose they are
    user: String,
    polled: Option<Instant>,
    busy: bool,
    error: Option<String>,
    name: String,
    remove: Option<Person>,
    /// username and number of the picture: the picture, once it is here
    faces: HashMap<(String, u64), Option<egui::TextureHandle>>,
    /// the last letter the user was told of
    newest: Option<i64>,
    /// the open dialog that sends something: title, what, and what became of it for each friend
    sending: Option<(String, Body, HashMap<String, Result<(), String>>)>,
    /// what friends were told is on, and when
    told: Option<(String, Instant)>,
    /// since when it is on
    on_since: Option<(String, Instant)>,
}

impl FriendsUi {
    /// Ask for news now.
    pub fn look(&mut self) {
        self.polled = None;
    }
}

fn say(e: &anyhow::Error) -> String {
    let (en, th) = waku_core::account::explain(e);
    tr(en, th).to_string()
}

impl WakuApp {
    /// `user`: did the user ask for it (then a failure is shown)?
    fn friends_job(&mut self, user: bool, f: impl FnOnce(&Account) -> anyhow::Result<Friends> + Send + 'static) {
        let Some(me) = Account::load() else { return };
        self.friends.polled = Some(Instant::now());
        if user {
            (self.friends.busy, self.friends.error) = (true, None);
        }
        self.spawn(move |_| Msg::Friends(user, me.username.clone(), f(&me).map_err(|e| say(&e))));
    }

    pub fn on_friends(&mut self, user: bool, whose: String, r: Result<Friends, String>) {
        let f = &mut self.friends;
        f.busy &= !user;
        if whose != f.user {
            return; // signed out meanwhile
        }
        match r {
            Ok(all) => {
                let last = all.mail.iter().map(|m| m.id).max().unwrap_or(0);
                let invited = f.newest.and_then(|n| all.mail.iter().find(|m| m.id > n && matches!(m.body, Some(Body::Party { .. })))).map(|m| m.name.clone());
                f.newest = Some(f.newest.unwrap_or(0).max(last));
                f.all = all;
                if user {
                    f.name.clear();
                    f.remove = None;
                }
                if let Some(who) = invited {
                    self.notify(trf!("{who} invited you to watch together", "{who} ชวนคุณดูด้วยกัน"));
                }
            }
            Err(e) if user => f.error = Some(e),
            Err(_) => {}
        }
    }

    /// Every frame: looks for news once a minute, and tells friends what is on when the user wants that.
    pub fn friends_tick(&mut self) {
        let user = self.acct.username().unwrap_or_default().to_string();
        if user != self.friends.user {
            self.friends = FriendsUi { user: user.clone(), ..Default::default() };
        }
        if user.is_empty() {
            return;
        }
        if self.friends.polled.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
            self.friends_job(false, |me| me.friends());
        }
        self.ctx.request_repaint_after(Duration::from_secs(20)); // the window may be left alone

        let on = self.view.as_ref().filter(|_| self.settings.share_watching && !self.settings.incognito).and_then(|v| {
            let st = v.view.state();
            let e = v.eps.get(v.view.index()).filter(|_| st.loaded && !st.paused && v.detail.source != crate::dlpage::LOCAL)?;
            Some((v.detail.source.clone(), v.detail.url.clone(), v.detail.title.clone(), waku_core::text::fmt_num(e.num)))
        });
        let f = &mut self.friends;
        let key = on.as_ref().map(|o| format!("{} {}", o.1, o.3)).unwrap_or_default();
        if f.on_since.as_ref().is_none_or(|s| s.0 != key) {
            f.on_since = Some((key.clone(), Instant::now()));
        }
        // not what is only skipped over, nor every short pause
        let wait = if key.is_empty() && self.view.is_some() && self.settings.share_watching { 60 } else if key.is_empty() { 0 } else { 15 };
        if f.on_since.as_ref().is_some_and(|s| s.1.elapsed() < Duration::from_secs(wait)) {
            return;
        }
        let due = match &f.told {
            None => !key.is_empty(),
            Some((k, t)) => *k != key || !key.is_empty() && t.elapsed() > Duration::from_secs(600),
        };
        if due && let Some(me) = Account::load() {
            f.told = (!key.is_empty()).then(|| (key, Instant::now()));
            self.spawn(move |m| {
                let _ = me.tell_watching(m, on.as_ref().map(|(s, u, t, e)| (s.as_str(), u.as_str(), t.as_str(), e.as_str())));
                Msg::Nothing
            });
        }
    }

    /// The window is closing.
    pub fn friends_exit(&mut self) {
        if self.friends.told.take().is_some() && let Some(me) = Account::load() {
            let m = self.mgr.clone();
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || tx.send(me.tell_watching(&m, None)));
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }

    pub fn on_face(&mut self, key: (String, u64), bytes: Option<Vec<u8>>) {
        let t = bytes.and_then(|b| image::load_from_memory(&b).ok()).map(|i| {
            let i = i.to_rgba8();
            let ci = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], i.as_raw());
            self.ctx.load_texture(format!("face {}", key.0), ci, egui::TextureOptions::LINEAR)
        });
        self.friends.faces.insert(key, t);
    }

    /// A person with a line of text; what `end` draws is on the right. True: clicked.
    fn person(&mut self, ui: &mut Ui, p: &Person, line: &str, color: Color32, click: bool, end: impl FnOnce(&mut Ui)) -> bool {
        let sense = if click { egui::Sense::click() } else { egui::Sense::hover() };
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), sense);
        if click {
            let h = ui.ctx().animate_bool_with_time(resp.id.with("hov"), resp.hovered(), 0.12);
            ui.painter().rect_filled(r, egui::CornerRadius::same(12), PANEL.gamma_multiply(h * 0.7));
        }
        let key = (p.username.clone(), p.avatar);
        if p.avatar > 0 && !self.friends.faces.contains_key(&key) {
            self.friends.faces.insert(key.clone(), None);
            let k = key.clone();
            self.spawn(move |_| Msg::Face(k.clone(), Account::load().and_then(|me| me.picture_of(&k.0, k.1).ok()).and_then(|f| std::fs::read(f).ok())));
        }
        let c = pos2(r.min.x + 36.0, r.center().y);
        if let Some(Some(t)) = self.friends.faces.get(&key) {
            widgets::circle_image(ui.painter(), t.id(), c, 20.0, Color32::WHITE);
        } else {
            ui.painter().circle_filled(c, 20.0, SELECT);
            ui.painter().text(c, Align2::CENTER_CENTER, p.name.chars().take(1).flat_map(char::to_uppercase).collect::<String>(), bold(17.0), Color32::WHITE);
        }
        let w = r.width() - 70.0 - 150.0;
        let (name, line) = (widgets::wrapped(ui, &p.name, regular(15.0), TEXT, w, 1), widgets::wrapped(ui, line, regular(12.5), color, w, 1));
        ui.painter().galley(pos2(r.min.x + 70.0, r.min.y + 11.0), name, TEXT);
        ui.painter().galley(pos2(r.min.x + 70.0, r.min.y + 34.0), line, color);
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(16.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
        end(&mut right);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &p.name));
        click && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    }

    fn open_link(&mut self, link: &str) {
        match waku_core::share::card(&self.mgr, link) {
            Some(c) => self.open(&c),
            None => self.notify(tr("This show cannot be opened", "ไม่สามารถเปิดเรื่องนี้ได้")),
        }
    }

    /// The page behind the profile. True: go back.
    pub fn friends_page(&mut self, ui: &mut Ui) -> bool {
        let mut back = false;
        ui.horizontal(|ui| {
            back = widgets::ghost_button(ui, icon::ARROW_LEFT).clicked();
            ui.label(RichText::new(tr("Friends", "เพื่อน")).font(bold(22.0)));
        });
        ui.add_space(12.0);
        let busy = self.friends.busy;
        let all = self.friends.all.clone();
        ui.horizontal(|ui| {
            let hint = tr("Add a friend by username", "เพิ่มเพื่อนด้วยชื่อผู้ใช้");
            let field = TextEdit::singleline(&mut self.friends.name).vertical_align(egui::Align::Center).margin(egui::Margin::symmetric(12, 8)).char_limit(20).hint_text(hint);
            let r = ui.add_sized(vec2(ui.available_width() - 90.0, 40.0), field);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = !busy && self.friends.name.trim().len() >= 3;
            let click = ui.add_enabled_ui(ready, |ui| widgets::primary_button(ui, tr("Add", "เพิ่ม"))).inner.clicked();
            if ready && (click || enter) {
                let name = self.friends.name.clone();
                self.friends_job(true, move |me| me.add_friend(&name));
            }
        });
        let user = self.friends.user.clone();
        match self.friends.error.clone().filter(|_| self.friends.remove.is_none()) {
            Some(e) => ui.label(RichText::new(e).size(12.5).color(BAD)),
            None => ui.label(RichText::new(trf!("Your username is {user}", "ชื่อผู้ใช้ของคุณคือ {user}")).size(12.5).color(MUTED)),
        };

        if !all.asked.is_empty() {
            widgets::group(ui, tr("Friend requests", "คำขอเป็นเพื่อน"), |ui| {
                for p in &all.asked {
                    let (mut yes, mut no) = (false, false);
                    self.person(ui, p, &format!("@{}", p.username), MUTED, false, |ui| {
                        ui.add_enabled_ui(!busy, |ui| {
                            yes = widgets::outline_button(ui, tr("Accept", "ยอมรับ")).clicked();
                            no = widgets::ghost_button(ui, tr("Decline", "ปฏิเสธ")).clicked();
                        });
                    });
                    let who = p.username.clone();
                    if yes {
                        self.friends_job(true, move |me| me.add_friend(&who));
                    } else if no {
                        self.friends_job(true, move |me| me.remove_friend(&who));
                    }
                }
            });
        }
        if !all.mail.is_empty() {
            widgets::group(ui, tr("From friends", "ข้อความจากเพื่อน"), |ui| {
                for m in &all.mail {
                    let p = all.friends.iter().find(|p| p.username == m.username).cloned().unwrap_or(Person { username: m.username.clone(), name: m.name.clone(), ..Default::default() });
                    let line = match &m.body {
                        Some(Body::Anime { title, .. }) => trf!("Recommends {title}", "แนะนำ {title}"),
                        Some(Body::Party { title, .. }) => trf!("Invites you to watch together {title}", "ชวนดูด้วยกัน {title}"),
                        None => continue,
                    };
                    let mut del = false;
                    let hit = self.person(ui, &p, &line, MUTED, true, |ui| del = widgets::ghost_button(ui, icon::X).on_hover_text(tr("Remove", "ลบ")).clicked());
                    if del {
                        let id = m.id;
                        self.friends_job(true, move |me| me.remove_letter(id));
                    } else if hit {
                        match m.body.clone() {
                            Some(Body::Anime { link, .. }) => self.open_link(&link),
                            Some(Body::Party { code, .. }) => self.party_join(&code),
                            None => {}
                        }
                    }
                }
            });
        }
        if !all.friends.is_empty() {
            let n = all.friends.len();
            widgets::group(ui, &trf!("{n} friends", "เพื่อน {n} คน"), |ui| {
                for p in &all.friends {
                    let line = match &p.watching {
                        Some(w) if w.ep.is_empty() => trf!("Watching {}", "กำลังดู {}", w.title),
                        Some(w) => trf!("Watching {} · Episode {}", "กำลังดู {} ตอนที่ {}", w.title, w.ep),
                        None => format!("@{}", p.username),
                    };
                    let mut del = false;
                    let color = if p.watching.is_some() { ACCENT_HI } else { MUTED };
                    let hit = self.person(ui, p, &line, color, p.watching.is_some(), |ui| del = widgets::ghost_button(ui, icon::USER_MINUS).on_hover_text(tr("Remove friend", "ลบเพื่อน")).clicked());
                    if del {
                        self.friends.remove = Some(p.clone());
                    } else if hit && let Some(w) = &p.watching {
                        self.open_link(&w.link.clone());
                    }
                }
            });
        }
        if !all.waiting.is_empty() {
            widgets::group(ui, tr("Waiting for an answer", "รอการตอบรับ"), |ui| {
                for p in &all.waiting {
                    let mut no = false;
                    self.person(ui, p, &format!("@{}", p.username), MUTED, false, |ui| no = widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked());
                    if no {
                        let who = p.username.clone();
                        self.friends_job(true, move |me| me.remove_friend(&who));
                    }
                }
            });
        }
        widgets::group(ui, tr("Privacy", "ความเป็นส่วนตัว"), |ui| {
            if widgets::toggle(ui, icon::EYE, tr("Show friends what I am watching", "แสดงเรื่องที่กำลังดูให้เพื่อนเห็น"), tr("18+ content is never shown", "ไม่รวมเนื้อหา 18+"), &mut self.settings.share_watching) {
                self.settings.save();
            }
        });

        if let Some(p) = self.friends.remove.clone() {
            let (mut go, mut close) = (false, false);
            let away = crate::library::modal(ui.ctx(), "friend-remove", |ui| {
                ui.label(RichText::new(tr("Remove friend?", "ลบเพื่อน?")).font(bold(18.0)));
                ui.add_space(8.0);
                let name = &p.name;
                ui.label(RichText::new(trf!("{name} will no longer be on your friends list.", "{name} จะไม่อยู่ในรายชื่อเพื่อนของคุณอีก")).color(MUTED));
                if let Some(e) = &self.friends.error {
                    ui.label(RichText::new(e).color(BAD));
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    go = ui.add_enabled_ui(!busy, |ui| widgets::primary_button(ui, tr("Remove", "ลบ"))).inner.clicked();
                    close = widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
                });
            });
            if go {
                self.friends_job(true, move |me| me.remove_friend(&p.username));
            } else if close || away {
                (self.friends.remove, self.friends.error) = (None, None);
            }
        }
        back
    }

    /// Opens the dialog that sends something to friends, one click each.
    pub fn send_to_friends(&mut self, title: &str, body: Body) {
        self.friends.sending = Some((title.into(), body, HashMap::new()));
    }

    pub fn on_sent(&mut self, who: String, r: Result<(), String>) {
        if let Some((_, _, done)) = &mut self.friends.sending {
            done.insert(who, r);
        }
    }

    pub fn sending_modal(&mut self, ctx: &egui::Context) {
        let Some((title, body, mut done)) = self.friends.sending.take() else { return };
        let mut close = false;
        let away = crate::library::modal(ctx, "send-to-friends", |ui| {
            ui.label(RichText::new(&title).font(bold(18.0)));
            ui.add_space(8.0);
            if self.friends.all.friends.is_empty() {
                ui.label(RichText::new(tr("No friends yet. Add them from your profile page.", "ยังไม่มีเพื่อน เพิ่มเพื่อนได้ที่หน้าโปรไฟล์")).color(MUTED));
            }
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for p in self.friends.all.friends.clone() {
                    let (line, color) = match done.get(&p.username) {
                        None => (format!("@{}", p.username), MUTED),
                        Some(Ok(())) => (tr("Sent", "ส่งแล้ว").into(), GOOD),
                        Some(Err(e)) => (e.clone(), BAD),
                    };
                    let again = !matches!(done.get(&p.username), Some(Ok(())));
                    if self.person(ui, &p, &line, color, again, |_| {}) {
                        done.insert(p.username.clone(), Err(tr("Sending…", "กำลังส่ง…").into()));
                        let (who, body) = (p.username.clone(), body.clone());
                        self.spawn(move |_| {
                            let r = Account::load().ok_or_else(|| waku_core::account::Problem("signed_out".into()).into()).and_then(|me| me.send_to(&who, &body));
                            Msg::Sent(who, r.map_err(|e| say(&e)))
                        });
                    }
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if let Body::Anime { link, title } = &body
                    && widgets::outline_button(ui, tr("Copy link", "คัดลอกลิงก์")).clicked()
                {
                    self.copy_link(title, link);
                    close = true;
                }
                close |= widgets::ghost_button(ui, tr("Close", "ปิด")).clicked();
            });
        });
        if !close && !away {
            self.friends.sending = Some((title, body, done));
        }
    }
}
