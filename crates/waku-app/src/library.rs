//! My List and History, and what the user sorts the list with: a status per show and groups of their own.
//! Both are kept in the library's notes, so they are the same on the phone.

use crate::app::{Msg, WakuApp};
use crate::i18n::{self, tr};
use crate::theme::*;
use crate::trf;
use crate::widgets::{self, chip};
use chrono::{Datelike, Local, TimeZone};
use egui::{Align2, CornerRadius, CursorIcon, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use waku_core::store::HistoryEntry;
use waku_core::{AnimeCard, AnimeDetail};

const STATUS: [(&str, &str, &str); 4] = [("watching", "Watching", "กำลังดู"), ("plan", "Plan to watch", "อยากดู"), ("done", "Completed", "ดูจบ"), ("hold", "On hold", "พักไว้")];

#[derive(Default)]
pub struct ListUi {
    status: Option<&'static str>,
    group: Option<String>,
    naming: Option<Naming>,
    deleting: bool,
    /// the show drawn from "Plan to watch"
    drawn: Option<AnimeCard>,
}

/// What to watch next, and the shows that were looked up for it.
pub type Recommended = (Vec<waku_core::meta::AnimeMeta>, Vec<(String, String, waku_core::meta::AnimeMeta)>);

/// The dialog that names a group.
struct Naming {
    /// "" = a new group
    old: String,
    text: String,
    /// the show that goes into the new group
    url: Option<String>,
}

pub fn modal(ctx: &egui::Context, id: &str, add: impl FnOnce(&mut Ui)) -> bool {
    egui::Modal::new(egui::Id::new(id))
        .frame(Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(16)).inner_margin(Margin::same(22)))
        .show(ctx, |ui| {
            ui.set_width(360.0);
            add(ui);
        })
        .should_close()
}

fn newest(d: &AnimeDetail) -> u32 {
    d.episodes.iter().map(|e| e.num as u32).max().unwrap_or(0)
}

impl WakuApp {
    pub fn my_list_page(&mut self, ui: &mut Ui) {
        let all: Vec<_> = self.lib.my_list.iter().filter(|c| self.shown_source(&c.source)).cloned().collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("My List", "รายการ")).font(bold(28.0)));
            if all.iter().any(|c| self.lib.status(&c.url) == "plan") {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::outline_button(ui, &format!("{}  {}", icon::SHUFFLE, tr("Pick for me", "สุ่มเรื่อง"))).clicked() {
                        self.draw_planned();
                    }
                });
            }
        });
        ui.add_space(12.0);
        if all.is_empty() {
            return widgets::empty(ui, icon::BOOKMARK_SIMPLE, tr("Your list is empty", "ยังไม่มีรายการ"));
        }
        let groups = self.lib.groups();
        if self.list_ui.group.as_ref().is_some_and(|g| !groups.iter().any(|x| x.0 == *g)) {
            self.list_ui.group = None; // deleted, here or on another device
        }
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal_wrapped(|ui| {
            let n = all.len();
            if chip(ui, &trf!("All {n}", "ทั้งหมด {n}"), self.list_ui.status.is_none(), None).clicked() {
                self.list_ui.status = None;
            }
            for (k, en, th) in STATUS {
                let n = all.iter().filter(|c| self.lib.status(&c.url) == k).count();
                if chip(ui, &format!("{} {n}", tr(en, th)), self.list_ui.status == Some(k), None).clicked() {
                    self.list_ui.status = Some(k);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (g, urls) in &groups {
                let on = self.list_ui.group.as_ref() == Some(g);
                let n = all.iter().filter(|c| urls.contains(&c.url)).count();
                if chip(ui, &format!("{}  {g} {n}", icon::FOLDER_SIMPLE), on, None).clicked() {
                    self.list_ui.group = (!on).then(|| g.clone());
                }
            }
            if chip(ui, &format!("{}  {}", icon::PLUS, tr("New group", "สร้างกลุ่ม")), false, None).clicked() {
                self.name_group("", None);
            }
            if let Some(g) = self.list_ui.group.clone() {
                ui.add_space(8.0);
                if widgets::ghost_button(ui, tr("Rename", "เปลี่ยนชื่อ")).clicked() {
                    self.name_group(&g, None);
                }
                if widgets::ghost_button(ui, tr("Delete group", "ลบกลุ่ม")).clicked() {
                    self.list_ui.deleting = true;
                }
            }
        });
        ui.add_space(12.0);
        let inside = self.list_ui.group.as_ref().and_then(|g| groups.iter().find(|x| x.0 == *g)).map(|x| &x.1);
        let shown: Vec<_> = all.into_iter().filter(|c| self.list_ui.status.is_none_or(|s| self.lib.status(&c.url) == s) && inside.is_none_or(|u| u.contains(&c.url))).collect();
        if shown.is_empty() {
            return widgets::empty(ui, icon::BOOKMARK_SIMPLE, tr("No matching shows", "ไม่มีรายการที่ตรงกัน"));
        }
        self.grid_of(ui, &shown, true);
    }

    /// On a title page, for a show in My List: its status and its groups.
    pub fn list_controls(&mut self, ui: &mut Ui, url: &str) {
        let now = self.lib.status(url).to_string();
        let name = STATUS.iter().find(|s| s.0 == now).map_or(now.as_str(), |s| tr(s.1, s.2)).to_string();
        egui::ComboBox::from_id_salt("list_status").selected_text(name).show_ui(ui, |ui| {
            for (k, en, th) in STATUS {
                if ui.selectable_label(now == k, tr(en, th)).clicked() {
                    self.lib.note(&format!("status:{url}"), k.into());
                    self.lib.save();
                }
            }
        });
        let groups = self.lib.groups();
        let mine: Vec<&str> = groups.iter().filter(|g| g.1.iter().any(|u| u == url)).map(|g| g.0.as_str()).collect();
        let label = if mine.is_empty() { tr("Groups", "กลุ่ม").to_string() } else { mine.join(", ") };
        ui.menu_button(format!("{}  {}", icon::FOLDER_SIMPLE, waku_core::text::truncate(&label, 30)), |ui| {
            ui.set_min_width(180.0);
            for (g, urls) in &groups {
                let on = urls.iter().any(|u| u == url);
                if ui.button(format!("{}  {g}", if on { icon::CHECK_SQUARE } else { icon::SQUARE })).clicked() {
                    self.lib.put_in_group(g, url, !on);
                    self.lib.save();
                }
            }
            if !groups.is_empty() {
                ui.separator();
            }
            if ui.button(format!("{}  {}", icon::PLUS, tr("New group", "สร้างกลุ่ม"))).clicked() {
                self.name_group("", Some(url));
                ui.close();
            }
        });
    }

    fn name_group(&mut self, old: &str, url: Option<&str>) {
        self.list_ui.naming = Some(Naming { old: old.into(), text: old.into(), url: url.map(String::from) });
    }

    /// A show of "Plan to watch" by chance, another one than now when there is one.
    fn draw_planned(&mut self) {
        let now = self.list_ui.drawn.take().map(|c| c.url);
        let mut plan: Vec<AnimeCard> = self.lib.my_list.iter().filter(|c| self.shown_source(&c.source) && self.lib.status(&c.url) == "plan").cloned().collect();
        if plan.len() > 1 {
            plan.retain(|c| Some(&c.url) != now.as_ref());
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize / 100);
        self.list_ui.drawn = (!plan.is_empty()).then(|| plan.swap_remove(nanos % plan.len()));
    }

    /// Home's recommendations: at start, once something was watched, and every six hours.
    pub fn find_recommended(&mut self) {
        if self.recommended_at.is_some_and(|at| at.elapsed().as_secs() < 6 * 3600) {
            return;
        }
        let shows = self.lib.known_shows(|s| self.mgr.is_adult(s));
        if shows.is_empty() {
            return;
        }
        self.recommended_at = Some(std::time::Instant::now());
        let shows = shows.into_iter().map(|(u, t)| { let m = self.meta.get(&u, &t).cloned(); (u, t, m) }).collect();
        self.spawn(move |m| Msg::Recommended(waku_core::meta::recommend::recommend(m.http(), shows).map_err(|e| format!("{e:#}"))));
    }

    /// (a failure keeps what is shown: the row is an extra)
    pub fn on_recommended(&mut self, r: Result<Recommended, String>) {
        let Ok((list, looked_up)) = r else { return };
        self.recommended = list;
        if !looked_up.is_empty() {
            looked_up.into_iter().for_each(|(u, t, m)| self.meta.set(&u, &t, m));
            self.meta.save();
        }
    }

    pub fn group_modals(&mut self, ctx: &egui::Context) {
        if let Some(c) = self.list_ui.drawn.clone() {
            let (mut open, mut again) = (false, false);
            let (view, referer) = (self.card_view(&c), self.referer(&c.source));
            let several = self.lib.my_list.iter().filter(|c| self.shown_source(&c.source) && self.lib.status(&c.url) == "plan").count() > 1;
            let away = modal(ctx, "drawn", |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tr("Pick for me", "สุ่มเรื่อง")).font(bold(18.0)));
                    ui.add_space(12.0);
                    let (r, _) = ui.allocate_exact_size(vec2(180.0, 257.0), egui::Sense::hover());
                    match view.poster.as_deref().and_then(|u| self.images.get(u, &referer)) {
                        Some(t) => egui::Image::new(t).corner_radius(CornerRadius::same(12)).paint_at(ui, r),
                        None => _ = ui.painter().rect_filled(r, CornerRadius::same(12), PANEL_HI),
                    }
                    ui.add_space(10.0);
                    ui.label(RichText::new(&view.title).font(bold(16.0)));
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    open = widgets::primary_button(ui, tr("Open", "เปิด")).clicked();
                    again = several && widgets::outline_button(ui, tr("Pick again", "สุ่มใหม่")).clicked();
                });
            });
            if again {
                self.draw_planned();
            } else if open || away {
                self.list_ui.drawn = None;
            }
            if open {
                self.open(&c);
            }
        }
        if let Some(mut n) = self.list_ui.naming.take() {
            let (mut done, mut cancel) = (false, false);
            let taken = n.text.trim() != n.old && self.lib.groups().iter().any(|g| g.0 == n.text.trim());
            let away = modal(ctx, "group-name", |ui| {
                ui.label(RichText::new(if n.old.is_empty() { tr("New group", "สร้างกลุ่ม") } else { tr("Rename group", "เปลี่ยนชื่อกลุ่ม") }).font(bold(18.0)));
                ui.add_space(10.0);
                let r = ui.add_sized(vec2(360.0, 32.0), egui::TextEdit::singleline(&mut n.text).vertical_align(egui::Align::Center).char_limit(30).hint_text(tr("Group name", "ชื่อกลุ่ม")));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if !enter {
                    r.request_focus();
                }
                if taken {
                    ui.label(RichText::new(tr("This name is already used", "มีกลุ่มชื่อนี้แล้ว")).size(12.5).color(BAD));
                }
                ui.add_space(12.0);
                let ready = !taken && !n.text.trim().is_empty();
                ui.horizontal(|ui| {
                    done = ready && (ui.add_enabled_ui(ready, |ui| widgets::primary_button(ui, tr("Save", "บันทึก"))).inner.clicked() || enter);
                    cancel = widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
                });
            });
            if done {
                let name = n.text.trim().to_string();
                if n.old.is_empty() {
                    self.lib.create_group(&name);
                } else {
                    self.lib.rename_group(&n.old, &name);
                }
                match &n.url {
                    Some(u) => self.lib.put_in_group(&name, u, true),
                    None => self.list_ui.group = Some(name),
                }
                self.lib.save();
            } else if !cancel && !away {
                self.list_ui.naming = Some(n);
            }
        }
        if let (true, Some(g)) = (self.list_ui.deleting, self.list_ui.group.clone()) {
            let mut close = false;
            let away = modal(ctx, "group-delete", |ui| {
                ui.label(RichText::new(trf!("Delete “{g}”?", "ลบกลุ่ม “{g}”?")).font(bold(18.0)));
                ui.add_space(6.0);
                ui.label(RichText::new(tr("Its shows stay in My List.", "อนิเมะในกลุ่มจะยังอยู่ในรายการของคุณ")).color(MUTED));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, tr("Delete group", "ลบกลุ่ม")).clicked() {
                        self.lib.note(&format!("group:{g}"), serde_json::Value::Null);
                        self.lib.save();
                        close = true;
                    }
                    close |= widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
                });
            });
            self.list_ui.deleting = !close && !away;
        }
    }

    /// Looks up how far the shows of My List are out: at start, when the list changes, and every six hours.
    pub fn find_fresh(&mut self) {
        let n = self.lib.my_list.len();
        if self.fresh_at.is_some_and(|(at, len)| len == n && at.elapsed().as_secs() < 6 * 3600) {
            return;
        }
        self.fresh_at = Some((std::time::Instant::now(), n));
        let cards: Vec<_> = self.lib.my_list.iter().filter(|c| !self.mgr.is_adult(&c.source)).take(30).cloned().collect();
        self.spawn(move |m| Msg::Fresh(cards.into_iter().filter_map(|c| m.detail(&c.source, &c.url).ok().map(|d| (c, newest(&d)))).collect()));
    }

    pub fn fresh_found(&mut self, found: Vec<(AnimeCard, u32)>) {
        for (c, n) in found.iter().filter(|f| f.1 > 0) {
            if self.known_ep(&c.url).is_none() {
                self.lib.note(&format!("ep:{}", c.url), (*n).into()); // first look: nothing is "new" yet
            }
        }
        self.lib.save();
        self.fresh = found;
    }

    pub fn fresh_shown(&self) -> Vec<(AnimeCard, u32)> {
        self.fresh.iter().filter(|(c, n)| self.lib.in_list(&c.url) && self.known_ep(&c.url).is_some_and(|k| *n > k)).cloned().collect()
    }

    /// The newest episode of a show the user knows of.
    fn known_ep(&self, url: &str) -> Option<u32> {
        self.lib.notes.get(&format!("ep:{url}"))?.value.as_u64().map(|n| n as u32)
    }

    /// The user is looking at the episode list.
    pub fn episodes_seen(&mut self, url: &str, d: &AnimeDetail) {
        let n = newest(d);
        if self.lib.in_list(url) && n > self.known_ep(url).unwrap_or(0) {
            self.lib.note(&format!("ep:{url}"), n.into());
            self.lib.save();
        }
    }

    pub fn share(&mut self, source: &str, url: &str, title: &str) {
        let Some(link) = waku_core::share::link(&self.mgr, source, url, title) else { return };
        if self.friends.all.friends.is_empty() {
            self.copy_link(title, &link);
        } else {
            self.send_to_friends(tr("Share", "แชร์"), waku_core::friends::Body::Anime { link, title: title.into() });
        }
    }

    pub fn copy_link(&mut self, title: &str, link: &str) {
        let how = tr("If the link does not open, paste this message into Waku's search box", "หากลิงก์เปิดไม่ได้ ให้วางข้อความนี้ในช่องค้นหาของ Waku");
        self.ctx.copy_text(format!("{title}\n{link}\n\n{how}"));
        self.notify(tr("Link copied", "คัดลอกลิงก์แล้ว"));
    }

    /// Opens a report the user reads, adds to and sends where they like; the app itself sends nothing.
    pub fn write_report(&mut self, facts: &[(&str, String)], cause: &str) {
        let mut t = format!("{}\n{}: \n\n", tr("Waku problem report", "รายงานปัญหา Waku"), tr("What happened", "รายละเอียดปัญหา"));
        for (k, v) in facts {
            t += &format!("{k}: {v}\n");
        }
        if !cause.is_empty() {
            t += &format!("{}: {}\n", tr("Cause", "สาเหตุ"), waku_core::share::safe_cause(cause));
        }
        t += &format!("{} {} · {} {}", tr("App", "แอป"), env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
        self.report = Some(t);
    }

    pub fn report_modal(&mut self, ctx: &egui::Context) {
        let Some(mut t) = self.report.take() else { return };
        let mut close = false;
        let away = modal(ctx, "report", |ui| {
            ui.label(RichText::new(tr("Report a problem", "รายงานปัญหา")).font(bold(18.0)));
            ui.add_space(8.0);
            ui.add(egui::TextEdit::multiline(&mut t).desired_width(f32::INFINITY).desired_rows(9));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if widgets::primary_button(ui, tr("Copy text", "คัดลอกข้อความ")).clicked() {
                    ui.ctx().copy_text(t.clone());
                    self.notify(tr("Report copied", "คัดลอกรายงานแล้ว"));
                    close = true;
                }
                close |= widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
            });
        });
        if !close && !away {
            self.report = Some(t);
        }
    }

    pub fn history_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("History", "ประวัติ")).font(bold(28.0)));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.lib.history.is_empty() && widgets::ghost_button(ui, &format!("{}  {}", icon::TRASH, tr("Clear history", "ล้างประวัติ"))).clicked() {
                    self.list_ui.group = None;
                    self.clearing = true;
                }
            });
        });
        if self.clearing {
            let mut close = false;
            let away = modal(&ui.ctx().clone(), "history-clear", |ui| {
                ui.label(RichText::new(tr("Clear watch history?", "ล้างประวัติการดู?")).font(bold(18.0)));
                ui.add_space(6.0);
                ui.label(RichText::new(tr("This also clears it on your other devices.", "ประวัติในอุปกรณ์อื่นที่ซิงก์ไว้จะถูกล้างด้วย")).color(MUTED));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if widgets::primary_button(ui, tr("Clear", "ล้าง")).clicked() {
                        self.lib.clear_history();
                        close = true;
                    }
                    close |= widgets::ghost_button(ui, tr("Cancel", "ยกเลิก")).clicked();
                });
            });
            self.clearing = !close && !away;
        }
        let hist: Vec<HistoryEntry> = self.lib.history.iter().filter(|h| self.shown_source(&h.card.source)).cloned().collect();
        if hist.is_empty() {
            let text = if self.settings.incognito { tr("Watch history is paused", "หยุดบันทึกประวัติอยู่") } else { tr("No watch history yet", "ยังไม่มีประวัติการดู") };
            return widgets::empty(ui, icon::CLOCK_COUNTER_CLOCKWISE, text);
        }
        let day_of = |h: &HistoryEntry| Local.timestamp_opt(h.when as i64, 0).single().map(|t| t.date_naive()).unwrap_or_default();
        let today = Local::now().date_naive();
        for day in hist.chunk_by(|a, b| day_of(a) == day_of(b)) {
            let d = day_of(&day[0]);
            let name = match (today - d).num_days() {
                0 => tr("Today", "วันนี้").to_string(),
                1 => tr("Yesterday", "เมื่อวาน").to_string(),
                _ => format!("{} {}", i18n::weekday_long(d.weekday().num_days_from_monday()), d.format("%d/%m/%Y")),
            };
            ui.add_space(16.0);
            ui.label(RichText::new(name).font(bold(15.0)).color(MUTED));
            ui.add_space(4.0);
            let cols = if ui.available_width() > 900.0 { 2 } else { 1 };
            let w = (ui.available_width() - 12.0 * (cols - 1) as f32) / cols as f32;
            for row in day.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    for h in row {
                        self.history_row(ui, h, w);
                    }
                });
            }
        }
    }

    fn history_row(&mut self, ui: &mut Ui, h: &HistoryEntry, w: f32) {
        let (r, resp) = ui.allocate_exact_size(vec2(w, 96.0), Sense::click());
        if !ui.is_rect_visible(r) {
            return;
        }
        let view = self.card_view(&h.card);
        if view.poster.is_none() {
            self.find_poster(&h.card);
        }
        let referer = self.referer(&h.card.source);
        let hv = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
        ui.painter().rect_filled(r, CornerRadius::same(12), widgets::lerp_color(BAR, CARD_HI, hv));
        let pic = Rect::from_min_size(r.min + vec2(10.0, 10.0), vec2(53.0, 76.0));
        widgets::poster(ui, &mut self.images, view.poster.as_deref(), &referer, pic, 8);
        let x = pic.max.x + 14.0;
        let tw = r.max.x - x - 56.0;
        let title = widgets::wrapped(ui, &view.title, bold(15.0), TEXT, tw, 1);
        ui.painter().galley(pos2(x, r.min.y + 18.0), title, TEXT);
        let at = Local.timestamp_opt(h.when as i64, 0).single().map(|t| t.format("%H:%M").to_string()).unwrap_or_default();
        let line = format!("{} · {} · {at}", i18n::ep_name_num(h.ep_num, ""), i18n::tag(if h.dub { "Dub" } else { "Sub" }));
        ui.painter().text(pos2(x, r.min.y + 50.0), Align2::LEFT_CENTER, line, regular(12.5), MUTED);
        if let Some(f) = self.lib.fraction(&h.ep_url) {
            let bar = Rect::from_min_size(pos2(x, r.max.y - 24.0), vec2(tw, 4.0));
            ui.painter().rect_filled(bar, CornerRadius::same(2), PANEL_HI);
            ui.painter().rect_filled(Rect::from_min_size(bar.min, vec2(tw * f, 4.0)), CornerRadius::same(2), ACCENT);
        }
        let xr = Rect::from_center_size(pos2(r.max.x - 28.0, r.center().y), vec2(34.0, 34.0));
        let del = ui.interact(xr, resp.id.with("x"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("Remove from history", "ลบออกจากประวัติ"));
        ui.painter().text(xr.center(), Align2::CENTER_CENTER, icon::X, regular(17.0), if del.hovered() { TEXT } else { MUTED });
        if del.clicked() {
            self.lib.unwatch(&h.ep_url);
        } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.open(&h.card);
        }
    }
}
