//! My List and History, and what the user sorts the list with: a status per show and groups of their own.
//! Both are kept in the library's notes, so they are the same on the phone.

use crate::app::WakuApp;
use crate::i18n::{self, tr};
use crate::theme::*;
use crate::trf;
use crate::widgets::{self, chip};
use chrono::{Datelike, Local, TimeZone};
use egui::{Align2, CornerRadius, CursorIcon, Frame, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use waku_core::store::HistoryEntry;

const STATUS: [(&str, &str, &str); 4] = [("watching", "Watching", "กำลังดู"), ("plan", "Plan to watch", "อยากดู"), ("done", "Completed", "ดูจบ"), ("hold", "On hold", "พักไว้")];

#[derive(Default)]
pub struct ListUi {
    status: Option<&'static str>,
    group: Option<String>,
    naming: Option<Naming>,
    deleting: bool,
}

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

impl WakuApp {
    pub fn my_list_page(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("My List", "รายการ")).font(bold(28.0)));
        ui.add_space(12.0);
        let all: Vec<_> = self.lib.my_list.iter().filter(|c| self.shown_source(&c.source)).cloned().collect();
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

    pub fn group_modals(&mut self, ctx: &egui::Context) {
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
