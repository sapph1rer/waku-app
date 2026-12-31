//! Watch order tab: the whole franchise (seasons, movies, OVAs, side stories) in air-date order, from AniList's
//! relations (`meta::parts`), and the season menu above the episodes. Picking an entry opens its page.

use crate::app::{Msg, WakuApp};
use crate::i18n::tr;
use crate::theme::*;
use crate::widgets;
use egui::{CornerRadius, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use waku_core::meta::AnimeMeta;
use waku_core::AnimeCard;
use waku_core::meta::parts::{self, Choice};

fn relation_name(r: &str) -> &'static str {
    match r {
        "SOURCE" => tr("this show", "เรื่องนี้"),
        "PREQUEL" => tr("prequel", "ภาคก่อน"),
        "SEQUEL" => tr("sequel", "ภาคต่อ"),
        "SIDE_STORY" => tr("side story", "เรื่องเสริม"),
        "PARENT" => tr("main story", "เรื่องหลัก"),
        "ALTERNATIVE" => tr("alternative version", "อีกเวอร์ชัน"),
        "SPIN_OFF" => tr("spin-off", "ภาคแยก"),
        _ => "",
    }
}

fn format_label(f: &str) -> &'static str {
    match f {
        "TV" => "TV",
        "TV_SHORT" => tr("TV short", "TV สั้น"),
        "MOVIE" => tr("Movie", "มูฟวี่"),
        "OVA" => "OVA",
        "ONA" => "ONA",
        "SPECIAL" => tr("Special", "พิเศษ"),
        _ => "",
    }
}

impl WakuApp {
    /// The furthest episode watched of this AniList show (on any source), if any.
    fn watched_of(&self, anilist_id: u64) -> Option<f32> {
        self.lib
            .history
            .iter()
            .filter(|h| self.meta.get(&h.card.url, &h.card.title).and_then(|m| m.anilist_id) == Some(anilist_id))
            .map(|h| h.ep_num)
            .fold(None, |a: Option<f32>, n| Some(a.map_or(n, |a| a.max(n))))
    }

    /// Start loading the franchise of an AniList show unless it is known.
    fn ensure_order(&mut self, id: u64) {
        if !self.orders.contains_key(&id) {
            self.orders.insert(id, None);
            self.spawn(move |mgr| Msg::Order(id, parts::franchise(mgr.http(), id).map_err(|e| format!("{e:#}"))));
        }
    }

    fn part_title(&self, c: &Choice) -> String {
        let (en, ro) = (c.title_english.clone(), c.title_romaji.clone());
        if self.settings.language != "th" { en.or(ro) } else { ro.or(en) }.unwrap_or_default()
    }

    /// The season menu: every season, then movies and specials. Answers the season of this page that was picked;
    /// another page is looked for and opened. Nothing is drawn when there is only one thing to pick.
    pub fn season_menu(&mut self, ui: &mut Ui, m: Option<&AnimeMeta>, adult: bool, seasons: &[u32], now: u32) -> Option<u32> {
        let id = m.filter(|m| m.matched && !adult).and_then(|m| m.anilist_id);
        if let Some(id) = id {
            self.ensure_order(id);
        }
        let items = id.and_then(|id| self.orders.get(&id)).and_then(|o| o.as_ref()?.as_ref().ok());
        let list = parts::choices(items.map_or(&[], |v| v.as_slice()), id, seasons);
        if list.len() < 2 {
            return None;
        }
        let name = |c: &Choice| {
            let (s, p, title) = (c.season, c.part, self.part_title(c));
            let kind = match (s, p) {
                (0, _) if c.on_page.is_some() => tr("Specials", "ตอนพิเศษ").to_string(),
                (0, _) => c.format.as_deref().map(format_label).unwrap_or_default().to_string(),
                (_, 0) => crate::trf!("Season {s}", "ซีซั่น {s}"),
                _ => crate::trf!("Season {s} Part {p}", "ซีซั่น {s} พาร์ท {p}"),
            };
            if title.is_empty() { kind } else { format!("{kind}: {title}") }
        };
        let is_now = |c: &Choice| c.here || c.on_page == Some(now);
        let shown = list.iter().find(|c| is_now(c)).map_or(tr("Select season", "เลือกซีซั่น").to_string(), name);
        let mut picked = None;
        ui.add_enabled_ui(self.part_wait.is_none(), |ui| {
            egui::ComboBox::from_id_salt("season").width(420.0).height(420.0).truncate().selected_text(RichText::new(shown).font(bold(16.0)).color(TEXT)).show_ui(ui, |ui| {
                ui.set_min_width(520.0);
                for c in &list {
                    let (y, n) = (c.year.unwrap_or(0), c.episodes.unwrap_or(0));
                    let facts = [
                        (!c.released).then(|| tr("Not yet released", "ยังไม่ฉาย").to_string()),
                        (y > 0).then(|| y.to_string()),
                        (n > 0).then(|| crate::trf!("{n} eps", "{n} ตอน")),
                    ];
                    let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let b = egui::Button::selectable(is_now(c), name(c)).shortcut_text(RichText::new(facts).size(12.5).color(if is_now(c) { TEXT } else { MUTED })).truncate().min_size(vec2(ui.available_width(), 34.0));
                    if ui.add_enabled(c.released || c.on_page.is_some(), b).clicked() {
                        picked = Some(c.clone());
                        ui.close();
                    }
                }
            });
        });
        if self.part_wait.is_some() {
            ui.spinner();
            ui.label(RichText::new(tr("Searching…", "กำลังค้นหา…")).color(MUTED));
        }
        let c = picked.filter(|c| !is_now(c))?;
        if c.on_page.is_none()
            && let (Some(from), Some(part)) = (id, c.id)
        {
            self.open_part(from, part, c.title_romaji.or(c.title_english).unwrap_or_default());
        }
        c.on_page
    }

    /// Finds the page of another part of the franchise: on the source of the open page, else on the others.
    fn open_part(&mut self, franchise: u64, part: u64, title: String) {
        let (Some(st), None) = (&self.detail, &self.part_wait) else { return };
        let (source, from) = (st.card.source.clone(), st.card.url.clone());
        self.part_wait = Some(from.clone());
        self.spawn(move |m| {
            let res = parts::franchise(m.http(), franchise).map(|items| m.find_part(&source, &items, part));
            Msg::Part { from, title, res: res.map_err(|e| format!("{e:#}")) }
        });
    }

    pub fn on_part(&mut self, from: String, title: String, res: Result<Option<(AnimeCard, Option<u32>)>, String>) {
        self.part_wait = None;
        if self.page != crate::app::Page::Detail || self.detail.as_ref().is_none_or(|d| d.card.url != from) {
            return; // the user went somewhere else meanwhile
        }
        match res {
            Ok(Some((card, season))) => {
                self.open(&card);
                if let Some(d) = &mut self.detail {
                    d.season = season;
                }
            }
            Ok(None) => {
                self.notify(tr("No exact match. Showing search results.", "ไม่พบรายการที่ตรงกัน กำลังแสดงผลการค้นหา"));
                self.find_title(&title);
            }
            Err(e) => self.notify(crate::app::friendly_error(&e)),
        }
    }

    /// Looks a title up on the sources (the romaji one matches Thai sites best).
    pub fn find_title(&mut self, title: &str) {
        self.search_box = title.to_string();
        self.remember_search(title);
        self.run_search(title);
        self.go(crate::app::Page::Search);
    }

    pub fn order_tab(&mut self, ui: &mut Ui, m: Option<&AnimeMeta>) {
        let Some(id) = m.and_then(|m| m.anilist_id) else {
            widgets::empty(
                ui,
                icon::TREE_STRUCTURE,
                tr(
                    "Match this show with AniList to see its watch order.",
                    "จับคู่เรื่องนี้กับ AniList เพื่อดูลำดับการรับชม",
                ),
            );
            return;
        };
        self.ensure_order(id);
        let items = match self.orders.get(&id) {
            Some(Some(Ok(v))) => v.clone(),
            Some(Some(Err(e))) => {
                widgets::error_box(ui, &crate::app::first_line(e).to_string());
                if widgets::outline_button(ui, tr("Retry", "ลองใหม่")).clicked() {
                    self.orders.remove(&id);
                }
                return;
            }
            _ => {
                widgets::loading(ui, tr("Loading watch order…", "กำลังโหลดลำดับการรับชม…"));
                return;
            }
        };
        let n_main = items.iter().filter(|x| x.main).count();
        ui.horizontal(|ui| {
            let total = items.len();
            ui.label(RichText::new(crate::trf!("{total} titles · {n_main} main story", "{total} ภาค · เนื้อเรื่องหลัก {n_main}")).color(MUTED));
            if self.part_wait.is_some() {
                ui.spinner();
                ui.label(RichText::new(tr("Searching…", "กำลังค้นหา…")).color(MUTED));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::chip(ui, tr("Main story only", "เฉพาะเนื้อเรื่องหลัก"), self.order_main_only, None).clicked() {
                    self.order_main_only = !self.order_main_only;
                }
            });
        });
        ui.add_space(10.0);
        let english = self.settings.language != "th";
        let mut pick: Option<AnimeMeta> = None;
        let mut step = 0;
        for it in items.iter().filter(|x| x.main || !self.order_main_only) {
            step += 1;
            let mm = &it.meta;
            let here = mm.anilist_id == Some(id);
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::click());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let fill = if here { SELECT } else if resp.hovered() { CARD_HI } else { CARD };
            ui.painter().rect_filled(rect, CornerRadius::same(10), fill);
            if here {
                ui.painter().rect_stroke(rect, CornerRadius::same(10), egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
            }
            // step number + a line joining the main story
            let num_c = pos2(rect.min.x + 28.0, rect.center().y);
            ui.painter().circle_filled(num_c, 15.0, if it.main { ACCENT } else { PANEL_HI });
            ui.painter().text(num_c, egui::Align2::CENTER_CENTER, step.to_string(), bold(14.0), TEXT);
            let img = egui::Rect::from_min_size(pos2(rect.min.x + 56.0, rect.min.y + 8.0), vec2(54.0, 76.0));
            match mm.cover_url.as_deref().and_then(|u| self.images.get(u, "")) {
                Some(t) => {
                    egui::Image::new(t).corner_radius(CornerRadius::same(6)).paint_at(ui, img);
                }
                None => {
                    ui.painter().rect_filled(img, CornerRadius::same(6), PANEL);
                }
            }
            let x = img.max.x + 14.0;
            let title = if english { mm.title_english.clone().or(mm.title_romaji.clone()) } else { mm.title_romaji.clone().or(mm.title_english.clone()) }.unwrap_or_default();
            let p = ui.painter();
            let galley = p.layout(title, bold(16.0), TEXT, rect.max.x - x - 200.0);
            p.galley(pos2(x, rect.min.y + 14.0), galley, TEXT);
            let line = [
                mm.format.as_deref().map(|f| format_label(f).to_string()),
                mm.year.map(|y| y.to_string()),
                mm.episodes.map(|e| crate::trf!("{e} eps", "{e} ตอน")),
                mm.score.map(|s| format!("★ {:.1}", s as f32 / 10.0)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            p.text(pos2(x, rect.min.y + 58.0), egui::Align2::LEFT_TOP, line, egui::FontId::proportional(13.0), MUTED);
            // right side: relation, watched, here
            let rx = rect.max.x - 16.0;
            let tag = if here { tr("you are here", "คุณอยู่ตรงนี้").to_string() } else { relation_name(&it.relation).to_string() };
            p.text(pos2(rx, rect.min.y + 18.0), egui::Align2::RIGHT_TOP, tag, egui::FontId::proportional(12.5), if here { ACCENT_HI } else if it.main { MUTED } else { DIM });
            if let Some(id2) = mm.anilist_id
                && let Some(n) = self.watched_of(id2)
            {
                let total = mm.episodes.unwrap_or(0) as f32;
                let ep = waku_core::text::fmt_num(n);
                let txt = if total > 0.0 && n >= total { tr("watched", "ดูจบแล้ว").to_string() } else { crate::trf!("watched up to EP {ep}", "ดูถึงตอน {ep}") };
                ui.painter().text(pos2(rx, rect.min.y + 40.0), egui::Align2::RIGHT_TOP, format!("{}  {txt}", icon::CHECK_CIRCLE), egui::FontId::proportional(12.5), GOOD);
            }
            if !here && mm.status.as_deref() == Some("NOT_YET_RELEASED") {
                ui.painter().text(pos2(rx, rect.max.y - 16.0), egui::Align2::RIGHT_BOTTOM, tr("not out yet", "ยังไม่ฉาย"), egui::FontId::proportional(12.0), WARN);
            } else if !here {
                ui.painter().text(
                    pos2(rx, rect.max.y - 16.0),
                    egui::Align2::RIGHT_BOTTOM,
                    format!("{}  {}", tr("Open", "เปิด"), icon::ARROW_RIGHT),
                    egui::FontId::proportional(12.5),
                    if resp.hovered() { ACCENT_HI } else { DIM },
                );
            }
            if !here && mm.status.as_deref() != Some("NOT_YET_RELEASED") && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                pick = Some(mm.clone());
            }
            ui.add_space(8.0);
        }
        if let Some(m) = pick
            && let Some(part) = m.anilist_id
        {
            self.open_part(id, part, m.title_romaji.or(m.title_english).unwrap_or_default());
        }
    }
}
