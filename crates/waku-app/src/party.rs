//! Watch party on the PC: the room's window, the player's side of it, and the connections. What the members say
//! and staying in step is waku-core's `party`, the same as on the phone.
//!
//! * Over the internet: `waku_core::relay`, a room code.
//! * On a LAN (or VPN): one person hosts a TCP port, 47800 by default, the others join by its address. Lines of
//!   JSON; the host passes every message on to the others.

use crate::app::{Msg, WakuApp};
use crate::i18n::{is_th, tr};
use crate::theme::*;
use crate::widgets;
use egui::{Align2, CornerRadius, Frame, Margin, RichText, vec2};
use egui_phosphor::regular as icon;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use waku_core::party::{Act, Item, Now, Room, Wire};
use waku_core::{AnimeDetail, Episode, relay};

pub const PORT: u16 = 47800;

enum Role {
    Host { clients: Arc<Mutex<Vec<(u32, String, TcpStream)>>>, stop: Arc<AtomicBool>, current: Arc<Mutex<Option<Wire>>> },
    Guest { stream: TcpStream },
    /// through ntfy.sh, end-to-end encrypted
    Relay(relay::Relay),
}

pub struct Party {
    role: Role,
    pub address: String,
    pub room: Room,
    pub draft: String,
    pub collapsed: bool,
}

#[derive(Default)]
pub struct PartyUi {
    pub open: bool,
    pub join_addr: String,
    pub join_code: String,
    pub error: Option<String>,
    /// the LAN (IP address) way instead of a room code
    pub lan: bool,
}

fn send_line(s: &mut TcpStream, w: &Wire) -> bool {
    match serde_json::to_string(w) {
        Ok(mut t) => {
            t.push('\n');
            s.write_all(t.as_bytes()).is_ok()
        }
        Err(_) => false,
    }
}

/// This PC's address on the network (no packet is sent).
pub fn local_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

fn names(clients: &[(u32, String, TcpStream)], host: &str) -> Vec<String> {
    std::iter::once(format!("{host} ★")).chain(clients.iter().filter(|c| !c.1.is_empty()).map(|c| c.1.clone())).collect()
}

impl Party {
    fn send(&mut self, w: &Wire) {
        match &mut self.role {
            Role::Host { clients, .. } => {
                let mut c = clients.lock().unwrap();
                c.retain_mut(|(_, _, s)| send_line(s, w));
            }
            Role::Guest { stream } => {
                send_line(stream, w);
            }
            Role::Relay(relay) => relay.send(w.clone()),
        }
    }

    /// Sends what the room has to say.
    fn flush(&mut self) {
        for w in self.room.take_out() {
            self.send(&w);
        }
    }

    /// An internet room (code) rather than a LAN one (address).
    pub fn is_relay(&self) -> bool {
        matches!(self.role, Role::Relay(_))
    }

    fn leave(&mut self) {
        match &mut self.role {
            Role::Host { clients, stop, .. } => {
                stop.store(true, Ordering::Relaxed);
                for (_, _, s) in clients.lock().unwrap().iter() {
                    let _ = s.shutdown(std::net::Shutdown::Both);
                }
                // wake the accept loop
                let _ = TcpStream::connect_timeout(&format!("127.0.0.1:{PORT}").parse().unwrap(), Duration::from_millis(300));
            }
            Role::Guest { stream } => {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            Role::Relay(relay) => {
                relay.send(Wire::Bye { name: self.room.name.clone() });
                relay.close();
            }
        }
    }
}

/// An internet room: `code` = None creates one.
fn relay_party(server: &str, code: Option<&str>, name: String, tx: std::sync::mpsc::Sender<Msg>, ctx: egui::Context) -> Result<Party, String> {
    let host = code.is_none();
    let code = match code {
        Some(c) => relay::normalize(c).ok_or_else(|| tr("Enter an 8-character room code", "รหัสห้องต้องมี 8 ตัวอักษร").to_string())?,
        None => relay::new_code(),
    };
    let hear = move |w| {
        let _ = tx.send(Msg::Party(w));
        ctx.request_repaint();
    };
    let relay = relay::start(server, &code, is_th(), Arc::new(hear));
    Ok(Party { address: relay.code.clone(), role: Role::Relay(relay), room: Room::new(&name, host, true, is_th()), draft: String::new(), collapsed: false })
}

/// Host: accept guests, pass their messages to the app and to the other guests.
fn host(port: u16, name: String, tx: std::sync::mpsc::Sender<Msg>, ctx: egui::Context) -> std::io::Result<Party> {
    let l = TcpListener::bind(("0.0.0.0", port))?;
    let clients: Arc<Mutex<Vec<(u32, String, TcpStream)>>> = Arc::default();
    let stop = Arc::new(AtomicBool::new(false));
    let current: Arc<Mutex<Option<Wire>>> = Arc::default();
    let next_id = Arc::new(AtomicU32::new(1));
    {
        let (clients, stop, current, tx, ctx, name) = (clients.clone(), stop.clone(), current.clone(), tx.clone(), ctx.clone(), name.clone());
        std::thread::spawn(move || {
            for s in l.incoming() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(s) = s else { continue };
                let _ = s.set_nodelay(true);
                let id = next_id.fetch_add(1, Ordering::Relaxed);
                let Ok(w) = s.try_clone() else { continue };
                clients.lock().unwrap().push((id, String::new(), w));
                let (clients, stop, current, tx, ctx, name) = (clients.clone(), stop.clone(), current.clone(), tx.clone(), ctx.clone(), name.clone());
                std::thread::spawn(move || {
                    let reader = BufReader::new(s);
                    for line in reader.lines() {
                        let Ok(line) = line else { break };
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let Ok(w) = serde_json::from_str::<Wire>(&line) else { continue };
                        if let Wire::Hello { name: who } = &w {
                            let mut c = clients.lock().unwrap();
                            if let Some(x) = c.iter_mut().find(|x| x.0 == id) {
                                x.1 = who.chars().take(32).collect();
                            }
                            let list = Wire::Members { names: names(&c, &name) };
                            let now = current.lock().unwrap().clone();
                            for x in c.iter_mut() {
                                send_line(&mut x.2, &list);
                            }
                            // the newcomer starts where everyone is
                            if let Some(now) = now
                                && let Some(x) = c.iter_mut().find(|x| x.0 == id)
                            {
                                send_line(&mut x.2, &now);
                            }
                            drop(c);
                            let _ = tx.send(Msg::Party(list));
                            let _ = tx.send(Msg::Party(Wire::Chat { name: String::new(), text: format!("{who} {}", tr("joined", "เข้าร่วมแล้ว")) }));
                            ctx.request_repaint();
                            continue;
                        }
                        // pass it on to the other guests, and to this app
                        {
                            let mut c = clients.lock().unwrap();
                            for x in c.iter_mut().filter(|x| x.0 != id) {
                                send_line(&mut x.2, &w);
                            }
                        }
                        let _ = tx.send(Msg::Party(w));
                        ctx.request_repaint();
                    }
                    // gone
                    let mut c = clients.lock().unwrap();
                    let who = c.iter().find(|x| x.0 == id).map(|x| x.1.clone()).unwrap_or_default();
                    c.retain(|x| x.0 != id);
                    let list = Wire::Members { names: names(&c, &name) };
                    for x in c.iter_mut() {
                        send_line(&mut x.2, &list);
                    }
                    drop(c);
                    if !stop.load(Ordering::Relaxed) {
                        let _ = tx.send(Msg::Party(list));
                        if !who.is_empty() {
                            let _ = tx.send(Msg::Party(Wire::Chat { name: String::new(), text: format!("{who} {}", tr("left", "ออกไปแล้ว")) }));
                        }
                        ctx.request_repaint();
                    }
                });
            }
        });
    }
    Ok(Party {
        role: Role::Host { clients, stop, current },
        address: format!("{}:{port}", local_ip()),
        room: Room::new(&name, true, false, is_th()),
        draft: String::new(),
        collapsed: false,
    })
}

/// Guest: connect to a host.
fn join(addr: &str, name: String, tx: std::sync::mpsc::Sender<Msg>, ctx: egui::Context) -> Result<Party, String> {
    let addr = addr.trim();
    let addr = if addr.contains(':') { addr.to_string() } else { format!("{addr}:{PORT}") };
    use std::net::ToSocketAddrs;
    let sa = addr.to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or_else(|| tr("Unknown address", "ไม่รู้จักที่อยู่นี้").to_string())?;
    let s = TcpStream::connect_timeout(&sa, Duration::from_secs(6)).map_err(|e| format!("{}: {e}", tr("Could not reach the host", "ต่อไปหาผู้จัดไม่ได้")))?;
    let _ = s.set_nodelay(true);
    let w = s.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for line in BufReader::new(s).lines() {
            let Ok(line) = line else { break };
            if let Ok(w) = serde_json::from_str::<Wire>(&line) {
                let _ = tx.send(Msg::Party(w));
                ctx.request_repaint();
            }
        }
        let _ = tx.send(Msg::PartyClosed);
        ctx.request_repaint();
    });
    let mut p = Party { role: Role::Guest { stream: w }, address: addr, room: Room::new(&name, false, false, is_th()), draft: String::new(), collapsed: false };
    p.flush(); // hello
    Ok(p)
}

impl WakuApp {
    /// An invitation: leaves the room this app is in, if any.
    pub fn party_join(&mut self, code: &str) {
        if let Some(mut p) = self.party.take() {
            p.leave();
        }
        match relay_party(&self.settings.party_server, Some(code), self.party_name(), self.tx.clone(), self.ctx.clone()) {
            Ok(p) => self.party = Some(p),
            Err(e) => self.notify(e),
        }
    }

    fn party_name(&self) -> String {
        match self.settings.party_name.trim() {
            "" => self.acct.name().unwrap_or(tr("Viewer", "ผู้ชม")).into(),
            n => n.into(),
        }
    }

    /// What the local player shows now, as the room sees it.
    fn party_now(&self) -> Option<Now> {
        let v = self.view.as_ref()?;
        if v.detail.source == crate::dlpage::LOCAL {
            return None; // a file on this PC: the others cannot open it
        }
        let ep = v.eps.get(v.view.index())?.clone();
        let st = v.view.state();
        let item = Item { source: v.detail.source.clone(), series_url: v.detail.url.clone(), title: v.detail.title.clone(), poster: v.detail.poster.clone(), ep };
        Some(Now { item, pos: v.view.position(), paused: st.paused, loaded: st.loaded && st.error.is_none() })
    }

    /// Every frame.
    pub fn party_tick(&mut self) {
        let now = self.party_now();
        let Some(p) = self.party.as_mut() else { return };
        if let (Role::Host { current, .. }, Some(n)) = (&p.role, now.as_ref().filter(|n| n.loaded)) {
            *current.lock().unwrap() = Some(p.room.current(n));
        }
        let acts = p.room.tick(now.as_ref());
        p.flush();
        if now.is_some() {
            self.ctx.request_repaint_after(Duration::from_millis(if p.room.catching_up { 100 } else { 500 }));
        }
        self.party_do(acts);
    }

    /// A message from the room.
    pub fn on_party(&mut self, w: Wire) {
        let now = self.party_now();
        let Some(p) = self.party.as_mut() else { return };
        let acts = p.room.on_wire(w, now.as_ref());
        p.flush();
        self.party_do(acts);
    }

    fn party_do(&mut self, acts: Vec<Act>) {
        for a in acts {
            if let Act::Open { item, pos } = a {
                self.party_goto(item, pos);
                continue;
            }
            let Some(v) = self.view.as_mut() else { continue };
            match a {
                Act::Seek { to } => v.view.seek_to(to),
                Act::Paused { on } => v.view.set_paused(on),
                Act::Rate { x } => v.view.set_sync_rate(x),
                Act::Notice { text } => v.view.notice(text),
                Act::Open { .. } => {}
            }
        }
    }

    fn party_goto(&mut self, it: Item, pos: f64) {
        // same series open: just switch the episode
        if let Some(v) = self.view.as_mut()
            && v.detail.url == it.series_url
            && let Some(i) = v.eps.iter().position(|e| e.url == it.ep.url)
        {
            self.start_once = Some((it.ep.url, pos));
            v.view.go_to(i);
            return;
        }
        self.spawn(move |m| match m.detail(&it.source, &it.series_url) {
            Ok(d) => Msg::PartyOpen { detail: d, ep: it.ep, pos },
            Err(e) => Msg::Party(Wire::Chat { name: String::new(), text: format!("{} {}: {}", tr("Could not open", "เปิดไม่ได้"), it.title, crate::app::first_line(&format!("{e:#}"))) }),
        });
    }

    pub fn party_open(&mut self, detail: AnimeDetail, ep: Episode, pos: f64) {
        let ep = detail.episodes.iter().find(|e| e.url == ep.url).cloned().unwrap_or(ep);
        self.start_once = Some((ep.url.clone(), pos));
        if let Some(p) = self.party.as_mut() {
            p.room.opening();
        }
        self.play_builtin(&detail, &ep, None);
    }

    /// Sends friends the way into this room.
    fn party_invite(&mut self) {
        let Some(p) = self.party.as_ref() else { return };
        // 18+ shows are not named to friends
        let title = p.room.on.as_ref().filter(|i| !self.mgr.is_adult(&i.source)).map(|i| i.title.clone()).unwrap_or_default();
        let body = waku_core::friends::Body::Party { code: p.address.clone(), title };
        self.send_to_friends(tr("Invite friends", "ชวนเพื่อน"), body);
    }

    pub fn party_closed(&mut self) {
        if self.party.as_ref().is_some_and(|p| !p.room.host) {
            self.party = None;
            self.notify(tr("The watch party has ended", "ปาร์ตี้สิ้นสุดแล้ว"));
        }
    }

    /// Host / join dialog, and the floating room panel while in a party.
    pub fn party_ui(&mut self, ctx: &egui::Context) {
        self.party_tick();
        if self.mini.is_some() {
            return; // no room for it: the small window is only the video
        }
        if self.party.is_some() {
            self.party_panel(ctx);
            return;
        }
        if !self.party_ui.open {
            return;
        }
        let mut open = true;
        egui::Window::new(format!("{}  {}", icon::USERS_THREE, tr("Watch party", "ดูด้วยกัน")))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_width(420.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(tr(
                        "Watch in sync and chat with friends.",
                        "ดูพร้อมกันและแชทกับเพื่อน",
                    ))
                    .color(MUTED),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(tr("My name", "ชื่อของฉัน"));
                    if ui.add(egui::TextEdit::singleline(&mut self.settings.party_name).hint_text(self.acct.name().unwrap_or(tr("Viewer", "ผู้ชม"))).desired_width(180.0)).lost_focus() {
                        self.settings.save();
                    }
                });
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if widgets::chip(ui, &format!("{}  {}", icon::GLOBE, tr("Online", "ออนไลน์")), !self.party_ui.lan, None).clicked() {
                        self.party_ui.lan = false;
                        self.party_ui.error = None;
                    }
                    if widgets::chip(ui, &format!("{}  {}", icon::WIFI_HIGH, tr("Local network", "เครือข่ายเดียวกัน")), self.party_ui.lan, None).clicked() {
                        self.party_ui.lan = true;
                        self.party_ui.error = None;
                    }
                });
                ui.add_space(12.0);
                let server = self.settings.party_server.clone();
                if !self.party_ui.lan {
                    if widgets::play_button(ui, tr("Create a room", "สร้างห้อง")).clicked() {
                        self.settings.save();
                        match relay_party(&server, None, self.party_name(), self.tx.clone(), self.ctx.clone()) {
                            Ok(p) => {
                                self.party = Some(p);
                                self.party_ui.open = false;
                                self.party_ui.error = None;
                            }
                            Err(e) => self.party_ui.error = Some(e),
                        }
                    }
                    ui.add_space(14.0);
                    ui.label(RichText::new(tr("Join with a room code", "เข้าร่วมด้วยรหัสห้อง")).color(MUTED));
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut self.party_ui.join_code).hint_text("K7F3-9QMX").font(egui::TextStyle::Monospace).desired_width(160.0));
                        let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (widgets::outline_button(ui, tr("Join", "เข้าร่วม")).clicked() || go) && !self.party_ui.join_code.trim().is_empty() {
                            self.settings.save();
                            match relay_party(&server, Some(&self.party_ui.join_code.clone()), self.party_name(), self.tx.clone(), self.ctx.clone()) {
                                Ok(p) => {
                                    self.party = Some(p);
                                    self.party_ui.open = false;
                                    self.party_ui.error = None;
                                }
                                Err(e) => self.party_ui.error = Some(e),
                            }
                        }
                    });
                } else {
                    if widgets::play_button(ui, tr("Create a room", "สร้างห้อง")).clicked() {
                        self.settings.save();
                        match host(PORT, self.party_name(), self.tx.clone(), self.ctx.clone()) {
                            Ok(p) => {
                                self.party = Some(p);
                                self.party_ui.open = false;
                                self.party_ui.error = None;
                            }
                            Err(e) => self.party_ui.error = Some(format!("{} {PORT}: {e}", tr("Could not open port", "เปิดพอร์ตไม่ได้"))),
                        }
                    }
                    ui.add_space(14.0);
                    ui.label(RichText::new(tr("Join with an address", "เข้าร่วมด้วยที่อยู่ IP")).color(MUTED));
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut self.party_ui.join_addr).hint_text("192.168.1.20:47800").desired_width(220.0));
                        let go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (widgets::outline_button(ui, tr("Join", "เข้าร่วม")).clicked() || go) && !self.party_ui.join_addr.trim().is_empty() {
                            self.settings.save();
                            match join(&self.party_ui.join_addr.clone(), self.party_name(), self.tx.clone(), self.ctx.clone()) {
                                Ok(p) => {
                                    self.party = Some(p);
                                    self.party_ui.open = false;
                                    self.party_ui.error = None;
                                }
                                Err(e) => self.party_ui.error = Some(e),
                            }
                        }
                    });
                }
                if let Some(e) = &self.party_ui.error {
                    ui.add_space(6.0);
                    ui.label(RichText::new(e).color(BAD));
                }
                ui.add_space(10.0);
                let note = if self.party_ui.lan {
                    tr(
                        "Everyone must be on the same Wi-Fi, LAN or VPN.",
                        "ทุกคนต้องอยู่ใน Wi-Fi, LAN หรือ VPN เดียวกัน",
                    )
                } else {
                    tr(
                        "Messages are encrypted and relayed through ntfy.sh. Anyone with the room code can join.",
                        "ข้อความถูกเข้ารหัสและส่งผ่าน ntfy.sh ผู้ที่มีรหัสห้องสามารถเข้าร่วมได้",
                    )
                };
                ui.label(RichText::new(note).size(11.5).color(DIM));
            });
        if !open {
            self.party_ui.open = false;
        }
    }

    fn party_panel(&mut self, ctx: &egui::Context) {
        let mut leave = false;
        let mut send: Option<String> = None;
        let (mut invite, mut back) = (false, false);
        let now = self.party_now();
        let friends = !self.friends.all.friends.is_empty();
        let Some(p) = self.party.as_mut() else { return };
        let gap = p.room.gap(now.as_ref());
        // faded until the pointer comes over it (or a message is being typed), so it does not cover the video
        let id = egui::Id::new("party-panel");
        let prev: Option<egui::Rect> = ctx.data(|d| d.get_temp(id.with("rect")));
        let over = ctx.pointer_hover_pos().zip(prev).is_some_and(|(pt, r)| r.expand(8.0).contains(pt));
        let typing = ctx.memory(|m| m.has_focus(id.with("draft")));
        let alpha = ctx.animate_bool_with_time(id.with("show"), over || typing || ctx.is_being_dragged(id), 0.2);
        // draggable anywhere (the position is remembered by egui and kept on screen); starts bottom right
        let start = ctx.content_rect().right_bottom() - vec2(16.0 + 324.0, 96.0 + 120.0);
        let area = egui::Area::new(id).default_pos(start).movable(true).constrain(true).order(egui::Order::Foreground).show(ctx, |ui| {
            ui.multiply_opacity(0.35 + 0.65 * alpha);
            Frame::new().fill(BAR.gamma_multiply(0.94)).stroke(egui::Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}  {}", icon::USERS_THREE, tr("Watch party", "ดูด้วยกัน"))).font(bold(15.0)).color(ACCENT_HI)).on_hover_text(tr("Drag anywhere to move", "ลากเพื่อย้าย"));
                    ui.label(RichText::new(format!("· {}", p.room.members.len().max(1))).color(MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::ghost_button(ui, icon::SIGN_OUT).on_hover_text(tr("Leave", "ออกจากห้อง")).clicked() {
                            leave = true;
                        }
                        let g = if p.collapsed { icon::CARET_UP } else { icon::CARET_DOWN };
                        if widgets::ghost_button(ui, g).clicked() {
                            p.collapsed = !p.collapsed;
                        }
                    });
                });
                if p.collapsed {
                    return;
                }
                if p.room.host || p.is_relay() {
                    ui.horizontal(|ui| {
                        let label = if p.is_relay() { tr("Room code:", "รหัสห้อง:") } else { tr("Room address:", "ที่อยู่ห้อง:") };
                        ui.label(RichText::new(label).size(12.0).color(MUTED));
                        let size = if p.is_relay() { 17.0 } else { 13.0 };
                        let r = ui.add(egui::Label::new(RichText::new(&p.address).monospace().size(size).color(TEXT)).sense(egui::Sense::click())).on_hover_text(tr("Click to copy", "คลิกเพื่อคัดลอก"));
                        if r.clicked() {
                            ui.ctx().copy_text(p.address.clone());
                        }
                        if p.is_relay() && friends {
                            invite = widgets::ghost_button(ui, icon::USER_PLUS).on_hover_text(tr("Invite friends", "ชวนเพื่อน")).clicked();
                        }
                    });
                }
                ui.label(RichText::new(p.room.members.join(", ")).size(12.0).color(DIM));
                // the player was closed, the room goes on
                if let Some(on) = p.room.on.as_ref().filter(|_| now.is_none()) {
                    back = widgets::outline_button(ui, tr("Continue watching", "ดูต่อ")).on_hover_text(&on.title).clicked();
                }
                // in step with the room?
                if let Some(g) = gap {
                    let (txt, col) = if g.abs() <= 0.15 {
                        (tr("In sync", "ตรงกันแล้ว").to_string(), GOOD)
                    } else {
                        let s = format!("{:.1}", g.abs());
                        let t = if g > 0.0 { crate::trf!("{s} s behind", "ช้ากว่า {s} วินาที") } else { crate::trf!("{s} s ahead", "เร็วกว่า {s} วินาที") };
                        (t, WARN)
                    };
                    ui.label(RichText::new(format!("{}  {txt}", icon::CLOCK_CLOCKWISE)).size(12.0).color(col));
                }
                ui.separator();
                egui::ScrollArea::vertical().max_height(160.0).stick_to_bottom(true).show(ui, |ui| {
                    for (who, text) in &p.room.chat {
                        if who.is_empty() {
                            ui.label(RichText::new(text).size(12.0).italics().color(DIM));
                        } else {
                            ui.label(RichText::new(format!("{who}: {text}")).size(13.0));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let r = ui.add(egui::TextEdit::singleline(&mut p.draft).id(id.with("draft")).hint_text(tr("Say something…", "พิมพ์ข้อความ…")).desired_width(230.0));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (enter || widgets::ghost_button(ui, icon::PAPER_PLANE_RIGHT).clicked()) && !p.draft.trim().is_empty() {
                        send = Some(std::mem::take(&mut p.draft));
                        r.request_focus();
                    }
                });
            });
        });
        ctx.data_mut(|d| d.insert_temp(id.with("rect"), area.response.rect));
        if alpha > 0.0 && alpha < 1.0 {
            ctx.request_repaint();
        }
        if let Some(text) = send {
            if let Some(p) = self.party.as_mut() {
                p.room.say(&text);
                p.flush();
            }
        }
        if invite {
            self.party_invite();
        }
        if back && let Some(a) = self.party.as_mut().and_then(|p| p.room.rejoin()) {
            self.party_do(vec![a]);
        }
        if leave && let Some(mut p) = self.party.take() {
            p.leave();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// host + one guest on localhost: hello → members, chat relayed to the host app, host's message to the guest
    #[test]
    fn host_and_guest() {
        let ctx = egui::Context::default();
        let (htx, hrx) = std::sync::mpsc::channel();
        let (gtx, grx) = std::sync::mpsc::channel();
        let mut h = host(47899, "Host".into(), htx, ctx.clone()).unwrap();
        let mut g = join("127.0.0.1:47899", "Guest".into(), gtx, ctx).unwrap();
        let wait = |rx: &std::sync::mpsc::Receiver<Msg>, f: &dyn Fn(&Wire) -> bool| {
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until {
                if let Ok(Msg::Party(w)) = rx.recv_timeout(Duration::from_millis(200))
                    && f(&w)
                {
                    return true;
                }
            }
            false
        };
        assert!(wait(&grx, &|w| matches!(w, Wire::Members { names } if names.len() == 2)));
        g.send(&Wire::Chat { name: "Guest".into(), text: "hi".into() });
        assert!(wait(&hrx, &|w| matches!(w, Wire::Chat { text, .. } if text == "hi")));
        h.send(&Wire::State { ep_url: "e".into(), pos: 5.0, paused: false, at: 0 });
        assert!(wait(&grx, &|w| matches!(w, Wire::State { pos, .. } if *pos == 5.0)));
        h.leave();
        g.leave();
    }
}

impl WakuApp {
    /// Development remote control (`WAKU_DEV_DIR`): drive a party without clicking.
    pub fn dev_party(&mut self, arg: &str) -> String {
        let (cmd, rest) = arg.split_once(' ').unwrap_or((arg, ""));
        let server = self.settings.party_server.clone();
        match cmd {
            "host" | "join" => {
                if let Some(mut p) = self.party.take() {
                    p.leave();
                }
                let name = if rest.trim().is_empty() || cmd == "join" { self.party_name() } else { rest.trim().to_string() };
                let code = (cmd == "join").then(|| rest.split_whitespace().next().unwrap_or("").to_string());
                match relay_party(&server, code.as_deref(), name, self.tx.clone(), self.ctx.clone()) {
                    Ok(p) => self.party = Some(p),
                    Err(e) => return format!("party error: {e}\n"),
                }
            }
            "chat" => {
                if let Some(p) = self.party.as_mut() {
                    p.room.say(rest);
                    p.flush();
                }
            }
            "pause" | "play" => {
                if let Some(v) = self.view.as_mut() {
                    v.view.set_paused(cmd == "pause");
                }
            }
            "seek" => {
                if let (Some(v), Ok(t)) = (self.view.as_mut(), rest.trim().parse::<f64>()) {
                    v.view.seek_to(t);
                }
            }
            "leave" => {
                if let Some(mut p) = self.party.take() {
                    p.leave();
                }
            }
            // (not party, but handy here) search by a picture file: `party scene C:\path\shot.png`
            "scene" => match std::fs::read(rest.trim()) {
                Ok(b) => self.scene_search(b),
                Err(e) => return format!("scene: {e}\n"),
            },
            _ => {}
        }
        match &self.party {
            _ if cmd == "scene" || !self.scene.hits.is_empty() || self.scene.busy => format!(
                "scene: busy={} err={:?} hits={:?}\n",
                self.scene.busy,
                self.scene.error,
                self.scene.hits.iter().map(|h| format!("{} ep={:?} at={:.0} sim={:.2}", h.title_romaji, h.episode, h.at, h.similarity)).collect::<Vec<_>>()
            ),
            Some(p) => format!(
                "party: {} host={} members={:?} chat={:?}\n",
                p.address,
                p.room.host,
                p.room.members,
                p.room.chat.iter().rev().take(4).rev().map(|(n, t)| format!("{n}:{t}")).collect::<Vec<_>>()
            ),
            None => "party: none\n".into(),
        }
    }
}
