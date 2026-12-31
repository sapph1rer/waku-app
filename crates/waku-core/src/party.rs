//! Watch party: what the members of a room tell each other, and staying on the same moment. Both apps run this;
//! they bring the messages (`relay.rs`, or the PC app's LAN connection) and do what `Act` says with their player.
//!
//! Only small control messages travel (what is playing, play / pause, the position, chat): every player finds
//! and streams the video itself. Anyone may pause, seek or change the episode.

use crate::Episode;
use crate::relay::now_ms;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// What is playing, enough for another Waku to open the same episode.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub source: String,
    pub series_url: String,
    pub title: String,
    pub poster: Option<String>,
    pub ep: Episode,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Wire {
    Hello { name: String },
    Members { names: Vec<String> },
    /// `at`: when `pos` was read, in the room's clock (the host's; ms since 1970); 0 from older versions
    Load {
        item: Item,
        pos: f64,
        paused: bool,
        #[serde(default)]
        at: u64,
    },
    State {
        ep_url: String,
        pos: f64,
        paused: bool,
        #[serde(default)]
        at: u64,
    },
    /// clock probe from a guest (`id` = theirs); the host answers with `Pong` (NTP style: received / sent)
    Ping { id: u64, t0: u64 },
    Pong { id: u64, t0: u64, hr: u64, hs: u64 },
    Chat { name: String, text: String },
    /// someone left (internet rooms: there is no connection to see dropping)
    Bye { name: String },
}

/// What the player here shows. `loaded` false: finding or opening the link, neither paused nor at a position yet.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Now {
    #[serde(flatten)]
    pub item: Item,
    pub pos: f64,
    pub paused: bool,
    pub loaded: bool,
}

/// What the player here has to do.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "a", rename_all = "snake_case")]
pub enum Act {
    Seek { to: f64 },
    Paused { on: bool },
    /// a little faster or slower than normal, to close a small gap without a jump
    Rate { x: f64 },
    /// another episode, from `pos`
    Open { item: Item, pos: f64 },
    /// a new line in the chat
    Notice { text: String },
}

/// What everyone should be seeing: the last position someone in the room told (or this app told), and when.
#[derive(Clone, Debug)]
struct Reference {
    ep_url: String,
    pos: f64,
    /// room clock (ms)
    at: u64,
    paused: bool,
    /// it came from here: this app is what the others follow
    mine: bool,
}

/// Clock and position keeping. The room's clock is the host's: a guest measures how far its own clock is from
/// it with a few pings, so "position P at time T" from anyone means the same moment everywhere, and a guest
/// knows where the room is *now* (P + time since T) instead of where it was when the message left.
struct Sync {
    /// add to the local clock to get the room's (ms)
    offset: i64,
    /// round trip of the probe `offset` came from (the shortest one wins)
    best_rtt: u64,
    id: u64,
    pings: u32,
    next_ping: Instant,
    reference: Option<Reference>,
    /// last correction (seek / speed change): a seek needs a moment to land
    last_fix: Option<Instant>,
    last_seek: Option<Instant>,
}

impl Sync {
    fn room_now(&self) -> u64 {
        (now_ms() as i64 + self.offset).max(0) as u64
    }

    /// Where the room is now, by the reference.
    fn expected(&self) -> Option<f64> {
        let r = self.reference.as_ref()?;
        if r.paused {
            return Some(r.pos);
        }
        Some(r.pos + self.room_now().saturating_sub(r.at).min(6 * 3600 * 1000) as f64 / 1000.0)
    }

    /// A clock probe came back: NTP's offset = ((hr - t0) + (hs - t1)) / 2, kept when the round trip is the
    /// shortest yet (the least room for an uneven trip).
    fn on_pong(&mut self, t0: u64, hr: u64, hs: u64, t1: u64) {
        let rtt = (t1.saturating_sub(t0)).saturating_sub(hs.saturating_sub(hr));
        if rtt <= self.best_rtt {
            self.best_rtt = rtt;
            self.offset = ((hr as i64 - t0 as i64) + (hs as i64 - t1 as i64)) / 2;
        }
    }

    /// Follow what somebody told. (An older version sends no time: count ~0.3 s of travel.)
    fn follow(&mut self, ep_url: &str, pos: f64, paused: bool, at: u64) {
        let now = self.room_now();
        let at = if at > 0 { at.min(now) } else { now.saturating_sub(300) };
        self.reference = Some(Reference { ep_url: ep_url.into(), pos: pos.max(0.0), at, paused, mine: false });
    }
}

pub struct Room {
    pub name: String,
    pub host: bool,
    /// through ntfy.sh, which has a daily limit; else a LAN
    relay: bool,
    /// texts in Thai
    th: bool,
    pub members: Vec<String>,
    /// (who, text); nobody: about the room itself
    pub chat: Vec<(String, String)>,
    /// lines ever added to the chat
    pub said: u64,
    /// the last episode the room was on
    pub on: Option<Item>,
    /// last thing seen of the local player: (ep url, position, paused, when)
    last: Option<(String, f64, bool, Instant)>,
    /// after following a remote command, local changes are not echoed back for a moment
    quiet_until: Instant,
    last_beat: Instant,
    /// the local player was opening a file on the last tick
    loading: bool,
    joined: Instant,
    /// closing a gap: tick again soon
    pub catching_up: bool,
    sync: Sync,
    out: Vec<Wire>,
}

fn clip(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(n).collect()
}

impl Room {
    pub fn new(name: &str, host: bool, relay: bool, th: bool) -> Room {
        let (name, now) = (clip(name, 32), Instant::now());
        Room {
            members: if host { vec![format!("{name} ★")] } else { Vec::new() },
            out: if host { Vec::new() } else { vec![Wire::Hello { name: name.clone() }] },
            name,
            host,
            relay,
            th,
            chat: Vec::new(),
            said: 0,
            on: None,
            last: None,
            quiet_until: now,
            last_beat: now,
            loading: false,
            joined: now,
            catching_up: false,
            sync: Sync {
                offset: 0,
                best_rtt: u64::MAX,
                id: u64::from_le_bytes(crate::relay::random()),
                pings: 0,
                next_ping: now + Duration::from_millis(600),
                reference: None,
                last_fix: None,
                last_seek: None,
            },
        }
    }

    /// Messages to send.
    pub fn take_out(&mut self) -> Vec<Wire> {
        std::mem::take(&mut self.out)
    }

    fn line(&mut self, name: String, text: String) -> Act {
        let notice = if name.is_empty() { text.clone() } else { format!("{name}: {text}") };
        self.chat.push((name, text));
        self.said += 1;
        if self.chat.len() > 200 {
            self.chat.remove(0);
        }
        Act::Notice { text: notice }
    }

    pub fn say(&mut self, text: &str) {
        let text = clip(text.trim(), 300);
        if !text.is_empty() {
            self.out.push(Wire::Chat { name: self.name.clone(), text: text.clone() });
            self.line(self.name.clone(), text);
        }
    }

    fn quiet(&mut self, ms: u64) {
        self.quiet_until = Instant::now() + Duration::from_millis(ms);
    }

    /// The player starts on what the room asked for: its first moments are nothing the viewer did.
    pub fn opening(&mut self) {
        self.quiet(6000);
    }

    /// What the room is on, where it is by now.
    pub fn rejoin(&mut self) -> Option<Act> {
        let item = self.on.clone()?;
        self.opening();
        let here = self.sync.reference.as_ref().is_some_and(|r| r.ep_url == item.ep.url);
        let pos = self.sync.expected().filter(|_| here).unwrap_or(0.0);
        Some(Act::Open { item, pos })
    }

    /// The message that brings a newcomer to where everyone is.
    pub fn current(&self, n: &Now) -> Wire {
        Wire::Load { item: n.item.clone(), pos: n.pos, paused: n.paused && n.loaded, at: self.sync.room_now() }
    }

    /// Several times a second: tells the room about what the viewer did here, the host's heartbeat, a guest's
    /// clock probes, and keeping up with the room.
    pub fn tick(&mut self, now: Option<&Now>) -> Vec<Act> {
        self.catching_up = false;
        // a guest measures the room's clock: 3 probes when joining, then now and then
        if !self.host && Instant::now() >= self.sync.next_ping {
            self.sync.pings += 1;
            let gap = match self.sync.pings {
                1 => 2,
                2 => 5,
                _ if self.relay => 1200,
                _ => 60,
            };
            self.sync.next_ping = Instant::now() + Duration::from_secs(gap);
            self.out.push(Wire::Ping { id: self.sync.id, t0: now_ms() });
        }
        let Some(n) = now else { return Vec::new() };
        if !n.loaded {
            self.loading = true; // say nothing yet
            return Vec::new();
        }
        let (ep_url, pos, paused) = (&n.item.ep.url, n.pos, n.paused);
        let at = self.sync.room_now();
        let quiet = Instant::now() < self.quiet_until;
        let state = || Wire::State { ep_url: ep_url.clone(), pos, paused, at };
        let mut out = None;
        if std::mem::take(&mut self.loading) || self.last.is_none() {
            // just started playing: announced only when the room is not on it. A guest first hears where the room is.
            let other = self.sync.reference.as_ref().is_none_or(|r| r.ep_url != *ep_url);
            let settled = self.last.is_some() || self.host || self.joined.elapsed() > Duration::from_secs(10);
            if other && !quiet && settled {
                out = Some(self.current(n));
            }
        } else if let Some((last_ep, last_pos, last_paused, when)) = &self.last
            && !quiet
        {
            let gone = if paused { 0.0 } else { when.elapsed().as_secs_f64() };
            if last_ep != ep_url {
                out = Some(self.current(n));
            } else if *last_paused != paused || pos > last_pos + gone * 1.1 + 3.0 || pos < last_pos + gone * 0.9 - 3.0 {
                out = Some(state()); // play, pause or a seek here
            }
        }
        // the host's position check: every 3 s on a LAN, every 2 minutes through ntfy.sh (its daily limit)
        let beat = Duration::from_secs(if self.relay { 120 } else { 3 });
        if out.is_none() && self.host && self.last_beat.elapsed() > beat {
            out = Some(state());
        }
        if let Some(w) = out {
            if matches!(w, Wire::State { .. }) {
                self.last_beat = Instant::now();
            } else {
                self.on = Some(n.item.clone());
            }
            // what this app says is what the room follows now
            self.sync.reference = Some(Reference { ep_url: ep_url.clone(), pos, at, paused, mine: true });
            self.out.push(w);
        }
        self.last = Some((ep_url.clone(), pos, paused, Instant::now()));
        self.catch_up(n)
    }

    /// Keeps this player on the room's moment: a little faster / slower for small gaps (no stutter), a seek
    /// for big ones.
    fn catch_up(&mut self, n: &Now) -> Vec<Act> {
        let Some(want_paused) = self.sync.reference.as_ref().filter(|r| !r.mine && r.ep_url == n.item.ep.url).map(|r| r.paused) else {
            return vec![Act::Rate { x: 1.0 }];
        };
        self.catching_up = true;
        let within = |t: Option<Instant>, ms| t.is_some_and(|t| t.elapsed() < Duration::from_millis(ms));
        if within(self.sync.last_fix, 200) || within(self.sync.last_seek, 2500) {
            return Vec::new();
        }
        self.sync.last_fix = Some(Instant::now());
        let mut acts = Vec::new();
        if want_paused != n.paused {
            acts.push(Act::Paused { on: want_paused });
            self.last = Some((n.item.ep.url.clone(), n.pos, want_paused, Instant::now()));
        }
        let want = self.sync.expected().unwrap_or(n.pos);
        let diff = want - n.pos;
        if want_paused {
            acts.push(Act::Rate { x: 1.0 });
            self.catching_up = false;
            if diff.abs() > 0.3 {
                acts.push(self.jump(&n.item.ep.url, want, true));
            }
        } else if diff.abs() > 2.0 {
            // far off (just opened the episode, a stall): jump, a little ahead for the time a seek takes
            acts.push(Act::Rate { x: 1.0 });
            acts.push(self.jump(&n.item.ep.url, want + 0.5, false));
        } else if diff.abs() > 0.08 {
            // up to ±10 %: half a second is made up in about 5 s, without a sound glitch
            acts.push(Act::Rate { x: 1.0 + (diff * 0.5).clamp(-0.1, 0.1) });
        } else {
            acts.push(Act::Rate { x: 1.0 });
            self.catching_up = false;
        }
        acts
    }

    fn jump(&mut self, ep_url: &str, to: f64, paused: bool) -> Act {
        self.sync.last_seek = Some(Instant::now());
        self.quiet(1500);
        self.last = Some((ep_url.into(), to, paused, Instant::now()));
        Act::Seek { to }
    }

    /// How far this player is from the room (seconds; + = behind).
    pub fn gap(&self, now: Option<&Now>) -> Option<f64> {
        let (r, n) = (self.sync.reference.as_ref().filter(|r| !r.mine && !r.paused)?, now?);
        (n.loaded && n.item.ep.url == r.ep_url).then(|| self.sync.expected().map(|e| e - n.pos))?
    }

    /// A message from the room.
    pub fn on_wire(&mut self, w: Wire, now: Option<&Now>) -> Vec<Act> {
        let here = now.filter(|n| n.loaded);
        match w {
            Wire::Members { names } => self.members = names.iter().take(50).map(|n| clip(n, 34)).collect(),
            Wire::Chat { name, text } => return vec![self.line(clip(&name, 32), clip(&text, 300))],
            Wire::Ping { id, t0 } => {
                if self.host {
                    let now = now_ms();
                    self.out.push(Wire::Pong { id, t0, hr: now, hs: now });
                }
            }
            Wire::Pong { id, t0, hr, hs } => {
                if id == self.sync.id {
                    self.sync.on_pong(t0, hr, hs, now_ms());
                }
            }
            Wire::State { ep_url, pos, paused, at } => {
                self.quiet(1500);
                self.sync.follow(&ep_url, pos, paused, at);
                let target = self.sync.expected().unwrap_or(pos);
                if let Some(n) = here.filter(|n| n.item.ep.url == ep_url) {
                    let mut acts = vec![Act::Paused { on: paused }];
                    self.last = Some((ep_url.clone(), target, paused, Instant::now()));
                    // a big jump at once; small gaps are closed gently by `catch_up`
                    if (n.pos - target).abs() > 2.0 {
                        acts.push(self.jump(&ep_url, if paused { target } else { target + 0.5 }, paused));
                    }
                    return acts;
                }
            }
            Wire::Load { item, pos, paused, at } => {
                self.sync.follow(&item.ep.url, pos, paused, at);
                self.on = Some(item.clone());
                // open it where the room is by now (and catch up once it plays)
                let pos = self.sync.expected().unwrap_or(pos);
                self.last = Some((item.ep.url.clone(), pos, paused, Instant::now()));
                self.quiet(4000);
                return match now {
                    Some(n) if n.item.ep.url == item.ep.url => match here {
                        Some(n) if (n.pos - pos).abs() > 2.0 => vec![self.jump(&item.ep.url, pos, paused)],
                        _ => Vec::new(),
                    },
                    _ => vec![Act::Open { item, pos }],
                };
            }
            Wire::Hello { name } => {
                // internet room: the host keeps the list and tells the newcomer what is on
                if self.relay && self.host {
                    let name = clip(&name, 32);
                    if !self.members.contains(&name) && self.members.len() < 50 {
                        self.members.push(name.clone());
                    }
                    self.out.push(Wire::Members { names: self.members.clone() });
                    if let Some(n) = now {
                        self.out.push(self.current(n));
                        self.on = Some(n.item.clone());
                    }
                    return vec![self.about(&name, "joined", "เข้าร่วมแล้ว")];
                }
            }
            Wire::Bye { name } => {
                let name = clip(&name, 32);
                if self.relay && self.host {
                    self.members.retain(|m| *m != name);
                    self.out.push(Wire::Members { names: self.members.clone() });
                }
                return vec![self.about(&name, "left", "ออกไปแล้ว")];
            }
        }
        Vec::new()
    }

    /// A line about the room itself.
    pub fn about(&mut self, name: &str, en: &str, th: &str) -> Act {
        self.line(String::new(), format!("{name} {}", if self.th { th } else { en }).trim().to_string())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn item(ep: &str) -> Item {
        Item { source: "s".into(), series_url: "u".into(), title: "t".into(), poster: None, ep: Episode { season: 1, num: 1.0, label: "1".into(), url: ep.into(), dub: false } }
    }
    fn at(ep: &str, pos: f64, paused: bool) -> Now {
        Now { item: item(ep), pos, paused, loaded: true }
    }
    /// Everything `from` has to say, heard by `to`.
    fn pass(from: &mut Room, to: &mut Room, now: Option<&Now>) -> Vec<Act> {
        from.take_out().into_iter().flat_map(|w| to.on_wire(w, now)).collect()
    }

    #[test]
    fn clock_offset_and_room_position() {
        let mut s = Room::new("a", false, true, false).sync;
        // guest clock 5000 ms behind the host; 200 ms each way; host held it 300 ms before answering
        let (t0, hr, hs, t1) = (1_000_000u64, 1_005_200, 1_005_500, 1_000_700);
        s.on_pong(t0, hr, hs, t1);
        assert_eq!((s.offset, s.best_rtt), (5000, 400));
        // a slower probe does not replace it
        s.on_pong(t0, hr + 900, hs + 900, t1 + 2000);
        assert_eq!(s.offset, 5000);
        // the host said "100 s" 1.5 s ago (room clock): the room is at 101.5 s now
        s.follow("e", 100.0, false, s.room_now() - 1500);
        let want = s.expected().unwrap();
        assert!((want - 101.5).abs() < 0.05, "{want}");
        s.reference.as_mut().unwrap().paused = true;
        assert_eq!(s.expected(), Some(100.0));
    }

    #[test]
    fn a_room_of_two() {
        let (mut h, mut g) = (Room::new("Host", true, true, false), Room::new("Guest", false, true, false));
        h.tick(Some(&at("e1", 100.0, false)));
        h.take_out();
        // the newcomer is told who is there and what is on
        assert_eq!(pass(&mut g, &mut h, Some(&at("e1", 100.0, false))), [Act::Notice { text: "Guest joined".into() }]);
        let acts = pass(&mut h, &mut g, None);
        assert_eq!(g.members, ["Host ★", "Guest"]);
        assert!(matches!(&acts[..], [Act::Open { item, pos }] if item.ep.url == "e1" && *pos >= 100.0), "{acts:?}");
        // opening takes a while; once it plays it catches up, and the room is not pulled back to it
        g.opening();
        let loading = Now { loaded: false, ..at("e1", 0.0, true) };
        assert!(g.tick(Some(&loading)).is_empty());
        g.quiet_until = Instant::now();
        let acts = g.tick(Some(&at("e1", 90.0, false)));
        assert!(matches!(acts.last(), Some(Act::Seek { to }) if *to > 100.0), "{acts:?}");
        assert!(g.take_out().is_empty());
        // the guest pauses: the host follows
        g.quiet_until = Instant::now();
        g.sync.last_seek = None;
        g.last = Some(("e1".into(), 101.0, false, Instant::now()));
        g.tick(Some(&at("e1", 101.0, true)));
        let acts = pass(&mut g, &mut h, Some(&at("e1", 100.5, false)));
        assert_eq!(acts, [Act::Paused { on: true }]);
        // the host opens the next episode
        h.quiet_until = Instant::now();
        h.tick(Some(&Now { loaded: false, ..at("e2", 0.0, false) }));
        h.tick(Some(&at("e2", 1.0, false)));
        assert!(matches!(&pass(&mut h, &mut g, Some(&at("e1", 101.0, true)))[..], [Act::Open { item, .. }] if item.ep.url == "e2"));
        // left the player: back to where the room is
        assert!(matches!(g.rejoin(), Some(Act::Open { item, pos }) if item.ep.url == "e2" && pos >= 1.0));
        g.say("  hi  ");
        assert_eq!(pass(&mut g, &mut h, None), [Act::Notice { text: "Guest: hi".into() }]);
        h.on_wire(Wire::Bye { name: "Guest".into() }, None);
        assert_eq!((h.members.len(), h.chat.last().unwrap().1.as_str()), (1, "Guest left"));
    }

    #[test]
    fn small_gaps_are_closed_by_speed() {
        let mut g = Room::new("g", false, true, false);
        g.on_wire(Wire::State { ep_url: "e".into(), pos: 50.0, paused: false, at: now_ms() }, None);
        assert!(matches!(g.tick(Some(&at("e", 49.0, false)))[..], [Act::Rate { x }] if x > 1.05));
        assert!(g.catching_up && g.gap(Some(&at("e", 49.0, false))).unwrap() > 0.9);
    }

    #[test]
    fn old_peers_still_understood() {
        // v0.1.1 sends no `at` and knows no Ping
        let w: Wire = serde_json::from_str(r#"{"t":"state","ep_url":"u","pos":3.0,"paused":false}"#).unwrap();
        assert!(matches!(w, Wire::State { at: 0, .. }));
        let t = serde_json::to_string(&Wire::State { ep_url: "u".into(), pos: 12.5, paused: true, at: 7 }).unwrap();
        assert_eq!(t, r#"{"t":"state","ep_url":"u","pos":12.5,"paused":true,"at":7}"#);
    }
}
