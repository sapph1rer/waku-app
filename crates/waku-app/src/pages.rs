//! Home, Browse, Search and Settings.

use crate::app::{Page, WakuApp};
use crate::i18n::{self, Lang, tr};
use crate::theme::*;
use crate::trf;
use crate::widgets::{self, backdrop, card_grid, card_row, chip, section_title};
use egui::{CornerRadius, Frame, Margin, RichText, Sense, Ui, pos2, vec2};
use egui_phosphor::regular as icon;
use waku_core::AnimeCard;
use waku_core::text::truncate;

const PAD: i8 = 36;

impl WakuApp {
    /// Source pills with health dots. Returns the clicked source id.
    fn source_chips(&mut self, ui: &mut Ui, selected: &str) -> Option<String> {
        let mut out = None;
        let list: Vec<(String, String)> = self
            .mgr
            .sources()
            .iter()
            .map(|s| (s.id().to_string(), s.name().to_string()))
            .collect();
        ui.horizontal_wrapped(|ui| {
            for (id, name) in list {
                let dot = self.health_of(&id);
                if chip(ui, &name, id == selected, Some(dot)).clicked() {
                    out = Some(id);
                }
            }
        });
        out
    }

    pub fn grid_of(&mut self, ui: &mut Ui, cards: &[AnimeCard], show_source: bool) {
        let mut open = None;
        card_grid(ui, cards, |ui, c| {
            let sub = if show_source {
                self.source_name(&c.source)
            } else {
                String::new()
            };
            self.draw_card(ui, c, &sub, &mut open);
        });
        if let Some(a) = open {
            self.apply_card_act(a);
        }
    }

    fn row_of(&mut self, ui: &mut Ui, id: &str, cards: &[AnimeCard], show_source: bool) {
        let mut open = None;
        card_row(ui, id, cards, |ui, c| {
            let sub = if show_source {
                self.source_name(&c.source)
            } else {
                c.badge.clone().unwrap_or_default()
            };
            self.draw_card(ui, c, &sub, &mut open);
        });
        if let Some(a) = open {
            self.apply_card_act(a);
        }
    }

    // ------------------------------------------------------------ home

    pub fn home_page(&mut self, ui: &mut Ui) {
        if self.mgr.sources().is_empty() {
            Frame::new().inner_margin(Margin::same(PAD)).show(ui, |ui| {
                widgets::empty(
                    ui,
                    icon::BROADCAST,
                    tr(
                        "No sources enabled",
                        "ไม่มีแหล่งที่เปิดใช้งาน",
                    ),
                );
            });
            return;
        }
        let home = self.home_source.clone();
        self.ensure_latest(&home);
        // featured: the home source's newest titles; when that site is down, the next source that answers
        let mut featured: Vec<AnimeCard> = self
            .listings
            .get(&home)
            .map(|l| l.cards.iter().filter(|c| c.poster.is_some()).take(6).cloned().collect())
            .unwrap_or_default();
        if featured.is_empty() && self.listings.get(&home).is_some_and(|l| !l.loading) {
            let order: Vec<String> = self.settings.source_order.clone();
            for id in order.iter().filter(|id| **id != home) {
                // (an 18+ site never stands in for the featured strip)
                if self.mgr.get(id).is_none() || self.mgr.is_adult(id) {
                    continue;
                }
                self.ensure_latest(id);
                if let Some(l) = self.listings.get(id)
                    && !l.cards.is_empty()
                {
                    featured = l.cards.iter().filter(|c| c.poster.is_some()).take(6).cloned().collect();
                    break;
                }
            }
        }

        // ---------------------------------------------------------- hero
        let w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(w, 470.0), Sense::hover());
        if featured.is_empty() {
            widgets::shimmer(ui, rect, 0);
            let err = self.listings.get(&home).filter(|l| !l.loading).and_then(|l| l.error.clone());
            if let Some(e) = err {
                let mut c = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_center_size(rect.center(), vec2(520.0, 160.0))));
                widgets::problem_card(&mut c, &crate::app::friendly_error(&e), &e);
            }
        } else {
            // carousel state: advances every 9 s, waits while the pointer is over it, cross-fades between slides
            const SLIDE_SECS: f64 = 9.0;
            let (t, dt) = ui.input(|i| (i.time, i.stable_dt as f64));
            let n = featured.len();
            if self.hero_idx >= n {
                (self.hero_idx, self.hero_prev) = (0, 0);
            }
            if self.hero_t0 <= 0.0 || self.hero_t0 > t {
                self.hero_t0 = t;
                self.hero_shown = t;
            }
            let hovered = ui.rect_contains_pointer(rect);
            if hovered {
                self.hero_t0 += dt.min(0.25); // the countdown stands still while the user is reading / aiming
            } else if t - self.hero_t0 >= SLIDE_SECS && n > 1 {
                self.hero_prev = self.hero_idx;
                self.hero_idx = (self.hero_idx + 1) % n;
                self.hero_t0 = t;
                self.hero_shown = t;
            }
            if self.hero_shown > t {
                self.hero_shown = 0.0;
            }
            let idx = self.hero_idx;
            let slide_t = (t - self.hero_t0).max(0.0) as f32;
            // the cross-fade has its own clock: the countdown above stands still under the pointer, the fade
            // must not (an arrow click would otherwise leave the new slide half-drawn until the mouse moved away)
            let k = ((t - self.hero_shown).max(0.0) as f32 / 0.6).clamp(0.0, 1.0);
            let fade_in = 1.0 - (1.0 - k).powi(3);
            if fade_in < 1.0 {
                ui.ctx().request_repaint();
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(if hovered { 100 } else { 250 }));
            // pictures of the slides either side are fetched ahead, so a click on an arrow shows the next one at once
            for j in [(idx + 1) % n, (idx + n - 1) % n] {
                let nf = featured[j].clone();
                let nref = self.referer(&nf.source);
                let nview = self.card_view(&nf);
                if let Some(u) = self.meta_of(&nf.url, &nf.title).and_then(|m| m.banner_url.clone()).or(nview.poster.clone()) {
                    let _ = self.images.get_blur(&u, &nref);
                    let _ = self.images.get(&u, &nref);
                }
            }
            let f = featured[idx].clone();
            let referer = self.referer(&f.source);
            let view = self.card_view(&f);
            let fm = self.meta_of(&f.url, &f.title).cloned();
            let art = fm
                .as_ref()
                .and_then(|m| m.banner_url.clone())
                .or(view.poster.clone());
            if fade_in < 1.0 && self.hero_prev != idx && self.hero_prev < n {
                // the slide before stays underneath while the new one fades in over it
                let pf = featured[self.hero_prev].clone();
                let pref = self.referer(&pf.source);
                let pview = self.card_view(&pf);
                let part = self.meta_of(&pf.url, &pf.title).and_then(|m| m.banner_url.clone()).or(pview.poster.clone());
                backdrop(ui, &mut self.images, part.as_deref(), &pref, rect);
                let mut layer = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                layer.multiply_opacity(fade_in);
                backdrop(&layer, &mut self.images, art.as_deref(), &referer, rect);
            } else {
                backdrop(ui, &mut self.images, art.as_deref(), &referer, rect);
            }
            let inner = rect.shrink2(vec2(PAD as f32, 0.0));
            let mut act_open = false;
            let mut act_list = false;
            // the text slides in a little and fades with the picture
            let slide_x = 18.0 * (1.0 - fade_in);
            // the text block sits low in the banner (laid out from the bottom: its height is known from last frame)
            let top = (rect.max.y - 58.0 - self.hero_text_h).max(rect.min.y + 70.0);
            let mut hero = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
                pos2(inner.min.x + slide_x, top),
                pos2(inner.min.x + slide_x + (w * 0.5).max(420.0), inner.max.y),
            )));
            hero.multiply_opacity(fade_in);
            let sn = self.source_name(&f.source).to_uppercase();
            hero.label(
                RichText::new(trf!("FEATURED ON {sn}", "แนะนำจาก {sn}"))
                    .size(12.0)
                    .color(ACCENT_HI)
                    .strong(),
            );
            hero.add_space(4.0);
            widgets::clamp_label(&mut hero, &view.title, bold(36.0), TEXT, 2);
            hero.add_space(8.0);
            hero.horizontal(|ui| {
                if let Some(b) = &f.badge {
                    widgets::badge(ui, b, true);
                }
                if let Some(m) = &fm {
                    let line = i18n::meta_line(m);
                    if !line.is_empty() {
                        widgets::badge(ui, &line, f.badge.is_none());
                    }
                    if let Some(sc) = m.score {
                        widgets::badge(ui, &format!("{} {sc}%", icon::STAR), false);
                    }
                }
            });
            hero.add_space(8.0);
            if let Some(desc) = fm.as_ref().and_then(|m| m.description.clone()) {
                widgets::clamp_label(
                    &mut hero,
                    &desc.replace("\n\n", " "),
                    regular(15.0),
                    egui::Color32::from_gray(220),
                    2,
                );
                hero.add_space(6.0);
            }
            hero.add_space(10.0);
            hero.horizontal(|ui| {
                if widgets::play_button(ui, tr("Start Watching", "เริ่มดู")).clicked() {
                    act_open = true;
                }
                let in_list = self.lib.in_list(&f.url);
                let label = if in_list {
                    format!("{}  {}", icon::CHECK, tr("In My List", "อยู่ในรายการ"))
                } else {
                    format!("{}  {}", icon::PLUS, tr("My List", "รายการของฉัน"))
                };
                if widgets::secondary_button(ui, &label).clicked() {
                    act_list = true;
                }
            });
            let used = hero.min_rect().height();
            if (used - self.hero_text_h).abs() > 0.5 {
                self.hero_text_h = used;
                ui.ctx().request_repaint();
            }
            // carousel dots (click to jump) + previous / next
            let dots_y = rect.max.y - 16.0;
            let mut x = inner.min.x + 4.0;
            let mut jump: Option<usize> = None;
            for i in 0..n {
                let a = ui.ctx().animate_bool_with_time(egui::Id::new(("hero_dot", i)), i == idx, 0.3);
                let wdt = 8.0 + 26.0 * a;
                let r = egui::Rect::from_min_size(pos2(x, dots_y - 3.0), vec2(wdt, 6.0));
                let hit = ui.interact(r.expand2(vec2(4.0, 8.0)), egui::Id::new(("hero_dot_hit", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let hv = if hit.hovered() { TEXT } else { DIM };
                ui.painter().rect_filled(r, CornerRadius::same(3), widgets::lerp_color(hv, ACCENT.gamma_multiply(0.45), a));
                if a > 0.5 {
                    // how long the current slide has left
                    let pr = egui::Rect::from_min_size(r.min, vec2(wdt * (slide_t / SLIDE_SECS as f32).clamp(0.0, 1.0), 6.0));
                    ui.painter().rect_filled(pr, CornerRadius::same(3), ACCENT_HI);
                }
                if hit.clicked() {
                    jump = Some(i);
                }
                x += wdt + 8.0;
            }
            if n > 1 {
                let show = ui.ctx().animate_bool_with_time(egui::Id::new("hero_arrows"), hovered, 0.2);
                if show > 0.0 {
                    for (j, (glyph, step)) in [(icon::CARET_LEFT, n - 1), (icon::CARET_RIGHT, 1)].into_iter().enumerate() {
                        let c = pos2(rect.max.x - PAD as f32 - 62.0 + j as f32 * 46.0, rect.max.y - 34.0);
                        let r = egui::Rect::from_center_size(c, vec2(38.0, 38.0));
                        let hit = ui.interact(r, egui::Id::new(("hero_arrow", j)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let hv = ui.ctx().animate_bool_with_time(egui::Id::new(("hero_arrow_h", j)), hit.hovered(), 0.12);
                        ui.painter().circle_filled(c, 19.0, widgets::lerp_color(egui::Color32::from_black_alpha(150), ACCENT, hv).gamma_multiply(show));
                        ui.painter().circle_stroke(c, 19.0, egui::Stroke::new(1.0, egui::Color32::from_white_alpha((70.0 * show) as u8)));
                        ui.painter().text(c, egui::Align2::CENTER_CENTER, glyph, regular(18.0), egui::Color32::WHITE.gamma_multiply(show));
                        if hit.clicked() {
                            jump = Some((idx + step) % n);
                        }
                    }
                }
            }
            if let Some(i) = jump.filter(|i| *i != idx) {
                self.hero_prev = idx;
                self.hero_idx = i;
                self.hero_t0 = t;
                self.hero_shown = t;
                ui.ctx().request_repaint(); // start the cross-fade now, not at the next mouse move
            }
            if act_open {
                self.open(&f);
            }
            if act_list {
                self.lib.toggle_list(&f);
            }
        }

        // ---------------------------------------------------------- rows
        Frame::new()
            .inner_margin(Margin {
                left: PAD,
                right: PAD,
                top: 6,
                bottom: 0,
            })
            .show(ui, |ui| {
                let hist: Vec<_> = self.lib.history.iter().filter(|h| self.shown_source(&h.card.source)).take(20).cloned().collect();
                if !hist.is_empty() {
                    section_title(ui, tr("Continue Watching", "ดูต่อ"));
                    let mut open = None;
                    card_row(ui, "continue", &hist, |ui, h| {
                        let sub = format!(
                            "{} · {}",
                            i18n::ep_name_num(h.ep_num, if h.dub { "(Dub)" } else { &h.ep_label }),
                            self.source_name(&h.card.source)
                        );
                        self.draw_history_card(ui, &h.card, &h.ep_url, &sub, &mut open);
                    });
                    if let Some(a) = open {
                        self.apply_card_act(a);
                    }
                    ui.add_space(18.0);
                }

                self.find_fresh();
                let fresh = self.fresh_shown();
                if !fresh.is_empty() {
                    section_title(ui, tr("New Episodes in My List", "ตอนใหม่ในรายการ"));
                    let mut open = None;
                    card_row(ui, "fresh", &fresh, |ui, (c, n)| self.draw_card(ui, c, &trf!("Episode {n}", "ตอนที่ {n}"), &mut open));
                    if let Some(a) = open {
                        self.apply_card_act(a);
                    }
                    ui.add_space(18.0);
                }

                self.find_recommended();
                let recommended = self.recommended.clone();
                if !recommended.is_empty() {
                    section_title(ui, tr("Recommended for You", "แนะนำสำหรับคุณ"));
                    let english = self.settings.language != "th";
                    let mut pick = None;
                    card_row(ui, "recommended", &recommended, |ui, m| {
                        let sub = m.score.map(|s| format!("★ {:.1}", s as f32 / 10.0)).unwrap_or_default();
                        if widgets::anime_card(ui, &mut self.images, &crate::discover::meta_card(m, english), "", &sub).clicked() {
                            pick = m.title_romaji.clone().or(m.title_english.clone());
                        }
                    });
                    if let Some(t) = pick {
                        self.find_title(&t);
                    }
                    ui.add_space(18.0);
                }

                let ids: Vec<String> = self
                    .mgr
                    .sources()
                    .iter()
                    .map(|s| s.id().to_string())
                    .collect();
                let mut ordered: Vec<String> = vec![home.clone()];
                ordered.extend(ids.into_iter().filter(|i| *i != home));
                for id in ordered {
                    self.ensure_latest(&id);
                    let (cards, loading, err) = match self.listings.get(&id) {
                        Some(l) => (l.cards.clone(), l.loading, l.error.is_some()),
                        None => (Vec::new(), true, false),
                    };
                    if err {
                        continue; // broken sources stay out of the home page (see Browse / Settings)
                    }
                    let name = self.source_name(&id);
                    let mut see_all = false;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(trf!("New on {name}", "ใหม่ใน {name}")).font(bold(21.0)),
                        );
                        ui.label(RichText::new(icon::CIRCLE).size(11.0).color(self.health_of(&id)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::ghost_button(
                                ui,
                                &format!("{}  {}", tr("See all", "ดูทั้งหมด"), icon::CARET_RIGHT),
                            )
                            .clicked()
                            {
                                see_all = true;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    if loading && cards.is_empty() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 18.0;
                            let n = ((ui.available_width() + 18.0) / (widgets_card_w() + 18.0)).floor().max(1.0) as usize;
                            for _ in 0..n {
                                widgets::card_skeleton(ui);
                            }
                        });
                    } else {
                        self.row_of(
                            ui,
                            &format!("row-{id}"),
                            &cards.into_iter().take(20).collect::<Vec<_>>(),
                            false,
                        );
                    }
                    ui.add_space(18.0);
                    if see_all {
                        self.home_source = id.clone();
                        self.go(Page::Browse);
                    }
                }
            });
    }

    // ------------------------------------------------------------ browse

    pub fn browse_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr("Browse", "สำรวจ")).font(bold(28.0)));
            ui.add_space(18.0);
            if widgets::chip(ui, &format!("{}  {}", icon::BROADCAST, tr("Latest on the sources", "ล่าสุดจากแต่ละแหล่ง")), !self.browse_discover, None).clicked() {
                self.browse_discover = false;
            }
            if widgets::chip(ui, &format!("{}  {}", icon::FUNNEL, tr("Discover with filters", "ค้นหาแบบละเอียด")), self.browse_discover, None).clicked() {
                self.browse_discover = true;
            }
        });
        ui.add_space(12.0);
        if self.browse_discover {
            self.discover_page(ui);
            return;
        }
        let current = self.home_source.clone();
        if let Some(id) = self.source_chips(ui, &current) {
            self.home_source = id.clone();
            self.settings.home_source = id;
            self.settings.save();
        }
        ui.add_space(14.0);

        let src = self.home_source.clone();
        self.ensure_latest(&src);
        let (cards, loading, error, end) = match self.listings.get(&src) {
            Some(l) => (l.cards.clone(), l.loading, l.error.clone(), l.end),
            None => (Vec::new(), true, None, false),
        };
        if let Some(e) = &error {
            let name = self.source_name(&src);
            let err = crate::app::first_line(e);
            widgets::error_box(
                ui,
                &trf!(
                    "{name} could not be loaded: {err}",
                    "{name} โหลดไม่ได้: {err}"
                ),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if widgets::outline_button(
                    ui,
                    &format!("{}  {}", icon::ARROWS_CLOCKWISE, tr("Retry", "ลองใหม่")),
                )
                .clicked()
                {
                    self.retry_latest(&src);
                }
                ui.label(
                    RichText::new(tr("Try another source", "โปรดลองแหล่งอื่น"))
                        .color(MUTED),
                );
            });
            return;
        }
        self.grid_of(ui, &cards, false);
        ui.add_space(14.0);
        if loading && cards.is_empty() {
            widgets::card_grid(ui, &[(); 12], |ui, _| widgets::card_skeleton(ui));
        } else if loading {
            widgets::loading(ui, tr("Loading…", "กำลังโหลด…"));
        } else if !end && !cards.is_empty() {
            ui.vertical_centered(|ui| {
                if widgets::outline_button(ui, tr("Load more", "โหลดเพิ่ม")).clicked()
                {
                    self.more_latest(&src);
                }
            });
        }
    }

    // ------------------------------------------------------------ search

    pub fn search_page(&mut self, ui: &mut Ui) {
        let focus = std::mem::take(&mut self.search_focus);
        let bar = widgets::search_bar(ui, &mut self.search_box, tr("Search anime", "ค้นหาอนิเมะ"), focus);
        let now = ui.input(|i| i.time);
        // a link someone shared from Waku, pasted as it came
        if (bar.changed || bar.submitted)
            && let Some(link) = waku_core::share::find(&self.search_box)
        {
            match waku_core::share::card(&self.mgr, link) {
                Some(c) => self.open(&c),
                None => self.notify(tr("This link cannot be opened", "ไม่สามารถเปิดลิงก์นี้ได้")),
            }
            self.search_box.clear();
            return;
        }
        if bar.submitted {
            let q = self.search_box.clone();
            self.remember_search(&q);
            self.run_search(&q);
        } else if bar.changed {
            self.search_typed = Some(now);
        }
        // search as you type: half a second after the last key, from 3 letters on
        if let Some(t) = self.search_typed {
            if now - t >= 0.55 {
                self.search_typed = None;
                let q = self.search_box.trim().to_string();
                if q.chars().count() >= 3 {
                    self.run_search(&q);
                } else if q.is_empty() {
                    self.search_q.clear();
                    self.search.clear();
                }
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            }
        }
        if bar.image {
            self.scene.open = true;
            ui.memory_mut(|m| m.stop_text_input()); // Ctrl+V goes to the dialog, not the search text
            if !self.scene.busy {
                self.scene.error = None;
            }
        }
        if let Some(j) = &self.scene.jump {
            let ep = j.episode.map(|e| format!("EP {}", waku_core::text::fmt_num(e))).unwrap_or_default();
            let (name, at) = (j.title_romaji.clone(), crate::scene::mmss(j.at));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        icon::IMAGE_SQUARE,
                        crate::trf!("{name} {ep} at {at}", "{name} {ep} นาที {at}")
                    ))
                    .color(ACCENT_HI),
                );
                if widgets::ghost_button(ui, icon::X).clicked() {
                    self.scene.jump = None;
                }
            });
        }
        ui.add_space(18.0);

        if self.search_q.is_empty() {
            // shortcuts: what was searched before, and what is being watched
            let recent = self.settings.recent_searches.clone();
            let mut pick: Option<String> = None;
            let mut forget: Option<String> = None;
            if !recent.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr("Recent searches", "ค้นหาล่าสุด")).font(bold(15.0)).color(MUTED));
                    if widgets::ghost_button(ui, tr("Clear", "ล้าง")).clicked() {
                        forget = Some(String::new());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for q in &recent {
                        if widgets::shortcut_chip(ui, icon::CLOCK_COUNTER_CLOCKWISE, q).clicked() {
                            pick = Some(q.clone());
                        }
                    }
                });
                ui.add_space(22.0);
            }
            // (the Latin part of a site title searches best on every source)
            let latin = |t: &str| -> String {
                let cut: String = t.chars().take_while(|c| c.is_ascii() || !c.is_alphabetic()).collect();
                let cut = cut.trim().trim_end_matches(['(', '-', ':']).trim().to_string();
                if cut.chars().count() >= 3 { cut } else { t.to_string() }
            };
            let watching: Vec<String> = self.lib.history.iter().take(8).map(|h| latin(&h.card.title)).collect();
            if !watching.is_empty() {
                ui.label(RichText::new(tr("Find another source for…", "หาแหล่งอื่นของเรื่อง…")).font(bold(15.0)).color(MUTED));
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for t in &watching {
                        if widgets::shortcut_chip(ui, icon::PLAY, t).clicked() {
                            pick = Some(t.clone());
                        }
                    }
                });
                ui.add_space(22.0);
            }
            if let Some(q) = pick {
                self.search_box = q.clone();
                self.remember_search(&q);
                self.run_search(&q);
            }
            if forget.is_some() {
                self.settings.recent_searches.clear();
                self.settings.save();
            }
            if recent.is_empty() && watching.is_empty() {
                widgets::empty(
                    ui,
                    icon::MAGNIFYING_GLASS,
                    tr("Search in English, romaji or Thai", "ค้นหาด้วยชื่อไทย อังกฤษ หรือโรมาจิ"),
                );
            }
            return;
        }
        let q = self.search_q.clone();
        ui.label(RichText::new(trf!("Results for “{q}”", "ผลการค้นหา “{q}”")).font(bold(24.0)));
        let pending = self.search.iter().filter(|x| x.1.is_none()).count();
        if pending > 0 {
            widgets::loading(
                ui,
                &trf!("Searching {pending} source(s)…", "กำลังค้นหาจาก {pending} แหล่ง…"),
            );
        }

        let groups = self.search.clone();
        let mut misses: Vec<String> = Vec::new();
        for (id, res) in &groups {
            let name = self.source_name(id);
            match res {
                Some(Ok(cards)) if !cards.is_empty() => {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon::CIRCLE).size(11.0).color(self.health_of(id)));
                        ui.label(RichText::new(&name).font(bold(19.0)));
                        let n = cards.len();
                        ui.label(RichText::new(trf!("{n} titles", "{n} เรื่อง")).color(MUTED));
                    });
                    ui.add_space(4.0);
                    self.grid_of(ui, cards, false);
                }
                Some(Ok(_)) => misses.push(trf!("{name} (no match)", "{name} (ไม่พบ)")),
                Some(Err(e)) => {
                    let err = truncate(&crate::app::first_line(e), 70);
                    misses.push(trf!("{name} (error: {err})", "{name} (ผิดพลาด: {err})"))
                }
                None => {}
            }
        }
        if pending == 0
            && groups
                .iter()
                .all(|g| !matches!(&g.1, Some(Ok(c)) if !c.is_empty()))
        {
            widgets::empty(
                ui,
                icon::MAGNIFYING_GLASS,
                tr(
                    "No results. Try a different spelling.",
                    "ไม่พบผลลัพธ์ ลองสะกดแบบอื่น",
                ),
            );
        }
        if !misses.is_empty() {
            ui.add_space(16.0);
            for m in misses {
                ui.label(
                    RichText::new(format!("{}  {m}", icon::CIRCLE))
                        .size(12.5)
                        .color(DIM),
                );
            }
        }
    }

    // ------------------------------------------------------------ settings

    pub fn settings_page(&mut self, ui: &mut Ui) {
        use widgets::{group, setting, toggle};
        ui.set_max_width(820.0);
        ui.label(RichText::new(tr("Settings", "ตั้งค่า")).font(bold(28.0)));
        let mut changed = false;

        group(ui, tr("General", "ทั่วไป"), |ui| {
            setting(ui, icon::TRANSLATE, tr("Language", "ภาษา"), "", |ui| {
                let cur = i18n::lang();
                let mut pick = cur;
                egui::ComboBox::from_id_salt("language").selected_text(cur.native()).show_ui(ui, |ui| {
                    for l in Lang::ALL {
                        ui.selectable_value(&mut pick, l, l.native());
                    }
                });
                if pick != cur {
                    self.set_language(pick);
                }
            });
            setting(ui, icon::TEXT_AA, tr("Anime titles", "ชื่ออนิเมะ"), "", |ui| {
                let cur = self.settings.title_lang.clone();
                let name = |k: &str| match k {
                    "romaji" => tr("Romaji", "โรมาจิ"),
                    "site" => tr("As on the site", "ตามเว็บไซต์"),
                    _ => tr("English", "อังกฤษ"),
                };
                egui::ComboBox::from_id_salt("title_lang").selected_text(name(&cur)).show_ui(ui, |ui| {
                    for k in ["english", "romaji", "site"] {
                        changed |= ui.selectable_value(&mut self.settings.title_lang, k.to_string(), name(k)).changed();
                    }
                });
            });
            setting(ui, icon::MAGNIFYING_GLASS_PLUS, tr("Display size", "ขนาดการแสดงผล"), "", |ui| {
                let mut scale = self.settings.ui_scale;
                egui::ComboBox::from_id_salt("ui_scale").selected_text(format!("{:.0}%", scale * 100.0)).show_ui(ui, |ui| {
                    for k in [0.8, 0.9, 1.0, 1.1, 1.25, 1.4, 1.6] {
                        ui.selectable_value(&mut scale, k, format!("{:.0}%", k * 100.0));
                    }
                });
                if scale != self.settings.ui_scale {
                    self.settings.ui_scale = scale;
                    self.ctx.set_zoom_factor(scale);
                    changed = true;
                }
            });
        });

        group(ui, tr("Playback", "การเล่น"), |ui| {
            let s = &mut self.settings;
            changed |= toggle(ui, icon::FAST_FORWARD, tr("Skip openings and endings", "ข้ามเพลงเปิดและเพลงปิดอัตโนมัติ"), "", &mut s.auto_skip);
            changed |= toggle(ui, icon::SKIP_FORWARD, tr("Autoplay next episode", "เล่นตอนถัดไปอัตโนมัติ"), "", &mut s.autoplay_next);
            changed |= toggle(ui, icon::CLOCK_CLOCKWISE, tr("Resume playback", "เล่นต่อจากที่ค้างไว้"), "", &mut s.resume);
            changed |= toggle(ui, icon::SHUFFLE, tr("Switch sources automatically", "สลับแหล่งอัตโนมัติ"), tr("When the selected source is unavailable", "เมื่อแหล่งที่เลือกใช้งานไม่ได้"), &mut s.auto_failover);
            for (glyph, title, hint, value) in [
                (icon::SPEAKER_HIGH, tr("Audio languages", "ภาษาเสียง"), "Japanese, Thai", &mut s.audio_langs),
                (icon::SUBTITLES, tr("Subtitle languages", "ภาษาคำบรรยาย"), "Thai, English", &mut s.sub_langs),
            ] {
                setting(ui, glyph, title, "", |ui| changed |= ui.add(egui::TextEdit::singleline(value).desired_width(200.0).hint_text(hint)).lost_focus());
            }
            if s.player != "external"
                && let Some(why) = rmp_egui::engine_problem()
            {
                setting(ui, icon::WARNING, tr("Video component missing", "ขาดส่วนประกอบสำหรับเล่นวิดีโอ"), tr("Some videos will not play without libmpv", "วิดีโอบางรายการจะเล่นไม่ได้หากไม่มี libmpv"), |ui| {
                    if self.libmpv_loading {
                        ui.spinner();
                    } else if widgets::primary_button(ui, tr("Download (30 MB)", "ดาวน์โหลด (30 MB)")).on_hover_text(why).clicked() {
                        self.download_libmpv();
                    }
                });
            }
        });

        group(ui, tr("Privacy", "ความเป็นส่วนตัว"), |ui| {
            changed |= toggle(ui, icon::EYE_SLASH, tr("Pause history", "หยุดบันทึกประวัติ"), tr("Watch and search history is not saved", "ไม่เก็บประวัติการดูและการค้นหา"), &mut self.settings.incognito);
            changed |= toggle(ui, icon::DISCORD_LOGO, tr("Show activity on Discord", "แสดงกิจกรรมบน Discord"), "", &mut self.settings.discord_presence);
            if self.settings.discord_presence {
                setting(ui, icon::HASH, "Application ID", tr("Create one at discord.com/developers", "สร้างได้ที่ discord.com/developers"), |ui| {
                    changed |= ui.add(egui::TextEdit::singleline(&mut self.settings.discord_app_id).hint_text("123456789012345678").desired_width(200.0)).changed();
                });
            }
        });

        group(ui, tr("Sources", "แหล่งที่มา"), |ui| {
            self.adult_toggle(ui);
            changed |= toggle(ui, icon::CALENDAR_DOTS, tr("18+ titles in On Air", "แสดงเรื่อง 18+ ในตารางฉาย"), "", &mut self.settings.show_adult);
            if widgets::action(ui, icon::HEARTBEAT, tr("Source status", "สถานะแหล่งที่มา"), "", TEXT) {
                self.go(crate::app::Page::Sources);
            }
            Frame::new().inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                egui::CollapsingHeader::new(RichText::new(tr("Manage sources", "จัดการแหล่งที่มา")).size(15.0)).id_salt("sources").show(ui, |ui| self.source_list(ui));
            });
        });

        group(ui, tr("Updates", "อัปเดต"), |ui| self.updates_section(ui));

        group(ui, tr("Other", "อื่น ๆ"), |ui| {
            if widgets::action(ui, icon::BUG, tr("Report a problem", "รายงานปัญหา"), "", TEXT) {
                self.write_report(&[], "");
            }
            if widgets::action(ui, icon::FOLDER_OPEN, tr("Data folder", "โฟลเดอร์ข้อมูล"), "", TEXT) {
                open_path(&waku_core::profile::config_dir());
            }
            Frame::new().inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
                egui::CollapsingHeader::new(RichText::new(tr("Advanced", "ขั้นสูง")).size(15.0)).id_salt("advanced").show(ui, |ui| changed |= self.advanced(ui));
            });
        });
        if changed {
            self.settings.save();
        }
    }

    fn advanced(&mut self, ui: &mut Ui) -> bool {
        use widgets::{setting, toggle};
        let mut changed = false;
        let mut choose = |ui: &mut Ui, id: &str, value: &mut String, all: &[(&str, &str)]| {
            let name = all.iter().find(|a| a.0 == value).map_or(value.as_str(), |a| a.1).to_string();
            egui::ComboBox::from_id_salt(id).selected_text(name).show_ui(ui, |ui| {
                for (k, name) in all {
                    changed |= ui.selectable_value(value, k.to_string(), *name).changed();
                }
            });
        };
        let s = &mut self.settings;
        setting(ui, icon::PLAY_CIRCLE, tr("Player", "โปรแกรมเล่นวิดีโอ"), "", |ui| choose(ui, "player", &mut s.player, &[("builtin", tr("Built-in", "ในแอป")), ("external", tr("External", "โปรแกรมภายนอก"))]));
        if s.player != "external" {
            setting(ui, icon::CPU, tr("Playback engine", "ระบบเล่นวิดีโอ"), "", |ui| choose(ui, "engine", &mut s.engine, &[("auto", tr("Automatic", "อัตโนมัติ")), ("mpv", "libmpv"), ("native", "Media Foundation")]));
            let hw = ["auto-safe", "auto", "d3d11va", "d3d11va-copy", "nvdec", "dxva2-copy", "no"].map(|k| (k, k));
            setting(ui, icon::GRAPHICS_CARD, tr("Hardware decoding", "ถอดรหัสด้วยฮาร์ดแวร์"), "", |ui| choose(ui, "hwdec", &mut s.hwdec, &hw));
        }
        let q = [("best", tr("Best", "สูงสุด")), ("1080p", "1080p"), ("720p", "720p"), ("480p", "480p"), ("360p", "360p"), ("worst", tr("Lowest", "ต่ำสุด"))];
        setting(ui, icon::MONITOR, tr("Quality", "คุณภาพ"), "", |ui| choose(ui, "quality", &mut s.quality, &q));
        if s.player != "external" {
            let mut stereo = s.audio_channels == "stereo";
            if toggle(ui, icon::HEADPHONES, tr("Downmix surround to stereo", "แปลงเสียงรอบทิศทางเป็นสเตอริโอ"), "", &mut stereo) {
                s.audio_channels = if stereo { "stereo".into() } else { "auto".into() };
                changed = true;
            }
            let mut pt = !s.audio_passthrough.is_empty();
            if toggle(ui, icon::SPEAKER_HIFI, tr("Dolby / DTS passthrough", "ส่งสัญญาณ Dolby / DTS โดยตรง"), "", &mut pt) {
                s.audio_passthrough = if pt { "ac3,eac3,dts-hd,truehd".into() } else { String::new() };
                changed = true;
            }
        } else {
            let state = match self.player_ok {
                None => "",
                Some(true) => tr("Ready", "พร้อมใช้งาน"),
                Some(false) => tr("Player not found", "ไม่พบโปรแกรม"),
            };
            let mut check = false;
            setting(ui, icon::TERMINAL_WINDOW, tr("Player path", "ตำแหน่งโปรแกรม"), state, |ui| check = ui.add(egui::TextEdit::singleline(&mut self.settings.player_cmd).desired_width(260.0).hint_text("C:\\mpv\\mpv.exe")).lost_focus());
            if check {
                changed = true;
                self.check_player();
            }
        }
        changed |= toggle(ui, icon::DATABASE, tr("Anime details from AniList, Kitsu and Jikan", "ข้อมูลอนิเมะจาก AniList, Kitsu และ Jikan"), "", &mut self.settings.fetch_meta);
        setting(ui, icon::GITHUB_LOGO, tr("Update repository", "ที่เก็บสำหรับอัปเดต"), "", |ui| changed |= ui.add(egui::TextEdit::singleline(&mut self.settings.update_repo).hint_text("owner/repo").desired_width(200.0)).changed());
        changed
    }

    /// The sources in the order they are used, each with a test.
    fn source_list(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if widgets::ghost_button(ui, &format!("{}  {}", icon::BROADCAST, tr("Check status", "ตรวจสถานะ"))).clicked() {
                self.refresh_health();
            }
            if widgets::ghost_button(ui, &format!("{}  {}", icon::ARROWS_CLOCKWISE, tr("Reload", "โหลดใหม่"))).clicked() {
                self.reload_sources();
            }
        });
        ui.add_space(6.0);
        let mut order: Vec<String> = self.settings.source_order.clone();
        for s in self.mgr.sources() {
            if !order.iter().any(|x| x == s.id()) {
                order.push(s.id().to_string());
            }
        }
        order.retain(|id| self.mgr.get(id).is_some());
        let mut swap: Option<(usize, usize)> = None;
        let mut test: Option<String> = None;

        for (i, id) in order.iter().enumerate() {
            let Some(src) = self.mgr.get(id) else { continue };
            Frame::new().fill(PANEL).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}", i + 1)).color(DIM).monospace());
                    ui.label(RichText::new(icon::CIRCLE).size(11.0).color(self.health_of(id)));
                    ui.label(RichText::new(src.name()).font(bold(15.0)));
                    ui.label(RichText::new(src.base()).size(12.5).color(MUTED));
                    let st = match self.health.get(id.as_str()) {
                        None if self.health_loading => tr("checking…", "กำลังตรวจ…").to_string(),
                        None => "—".to_string(),
                        Some(h) if h.ok => format!("{} ms", h.latency_ms),
                        Some(h) => truncate(&crate::app::first_line(h.error.as_deref().unwrap_or("error")), 60),
                    };
                    ui.label(RichText::new(st).size(12.5).color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(format!("{}  {}", icon::FLASK, tr("Test", "ทดสอบ")))
                            .on_hover_text(tr("Test this source", "ทดสอบแหล่งนี้"))
                            .clicked()
                        {
                            test = Some(id.clone());
                        }
                        if i + 1 < order.len() && ui.small_button(icon::CARET_DOWN).clicked() {
                            swap = Some((i, i + 1));
                        }
                        if i > 0 && ui.small_button(icon::CARET_UP).clicked() {
                            swap = Some((i, i - 1));
                        }
                    });
                });
                if let Some(d) = self.diag.get(id.as_str()) {
                    ui.add_space(4.0);
                    match d {
                        None => widgets::loading(ui, tr("Testing…", "กำลังทดสอบ…")),
                        Some(steps) => {
                            for s in steps {
                                let (g, c) = if s.ok { (icon::CHECK_CIRCLE, GOOD) } else { (icon::X_CIRCLE, BAD) };
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new(g).color(c));
                                    ui.label(RichText::new(i18n::step(&s.name)).strong());
                                    ui.label(RichText::new(&s.detail).color(MUTED));
                                });
                                if !s.trace.is_empty() {
                                    egui::CollapsingHeader::new(RichText::new(tr("details", "รายละเอียด")).size(12.0).color(DIM)).id_salt((id, &s.name)).show(ui, |ui| {
                                        for t in &s.trace {
                                            ui.label(RichText::new(t).monospace().size(11.5).color(MUTED));
                                        }
                                    });
                                }
                            }
                        }
                    }
                }
            });
            ui.add_space(4.0);
        }
        if let Some((a, b)) = swap {
            order.swap(a, b);
            self.settings.source_order = order;
            self.settings.save();
        } else if self.settings.source_order != order {
            self.settings.source_order = order;
        }
        if let Some(id) = test {
            self.run_diag(&id);
        }
        for p in self.mgr.profiles().iter().filter(|p| !p.enabled) {
            let n = &p.name;
            ui.label(RichText::new(format!("{}  {}", icon::CIRCLE, trf!("{n} (disabled)", "{n} (ปิดใช้งาน)"))).size(12.5).color(DIM));
        }
    }
}

pub fn open_path(p: &std::path::Path) {
    let _ = std::fs::create_dir_all(p);
    #[cfg(windows)]
    let _ = std::process::Command::new("explorer").arg(p).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(p).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(p).spawn();
}


fn widgets_card_w() -> f32 {
    crate::widgets::CARD_W
}

impl WakuApp {
    /// Settings › Sources: the 18+ (hentai) sources switch. Turning it on asks for the age first; either way the
    /// sources are loaded again (off = only the main ones connect at start).
    fn adult_toggle(&mut self, ui: &mut Ui) {
        let mut on = self.settings.adult_sources;
        if widgets::toggle(ui, icon::PROHIBIT, tr("Adult content (18+)", "เนื้อหา 18+"), "", &mut on) {
            if on {
                self.adult_confirm = true; // asked below
            } else {
                self.settings.adult_sources = false;
                self.settings.save();
                self.reload_sources();
            }
        }
        if self.adult_confirm {
            let mut close = false;
            let m = egui::Modal::new(egui::Id::new("adult-confirm"))
                .frame(Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(16)).inner_margin(Margin::same(22)))
                .show(ui.ctx(), |ui| {
                    ui.set_width(420.0);
                    ui.label(RichText::new(format!("{}  {}", icon::WARNING, tr("Confirm your age", "ยืนยันอายุ"))).font(bold(18.0)).color(WARN));
                    ui.add_space(8.0);
                    ui.label(tr(
                        "These sources contain sexually explicit content for adults aged 18 or older. Only turn them on where this is legal.\n\n18+ titles are not synced to your account.",
                        "เนื้อหาในหมวดนี้มีภาพทางเพศ เหมาะสำหรับผู้ที่มีอายุ 18 ปีขึ้นไปเท่านั้น และเปิดใช้ได้เฉพาะในพื้นที่ที่กฎหมายอนุญาต\n\nรายการและประวัติของเนื้อหา 18+ จะไม่ถูกซิงก์ไปยังบัญชี",
                    ));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if widgets::play_button(ui, tr("I am 18 or older", "อายุ 18 ปีขึ้นไป")).clicked() {
                            self.settings.adult_sources = true;
                            self.settings.save();
                            close = true;
                            self.reload_sources();
                        }
                        if widgets::secondary_button(ui, tr("Cancel", "ยกเลิก")).clicked() {
                            close = true;
                        }
                    });
                });
            if close || m.should_close() {
                self.adult_confirm = false;
            }
        }
    }
}
