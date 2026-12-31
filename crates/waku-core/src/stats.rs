//! How long the user watched what. Each device adds up its own time in notes `watch:<year>-<month>:<device>`
//! (`{page address: {s: source, t: title, p: poster, e: episodes finished, d: {day: seconds}}}`), so that nothing is
//! counted twice after a sync. Before the first of those, the resume points tell.

use crate::model::AnimeCard;
use crate::store::{Library, now};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicI64, Ordering};

/// Seconds to add to UTC, set by the app: days and months are the user's.
pub static UTC_OFFSET: AtomicI64 = AtomicI64::new(0);

/// (year, month, day) there.
fn date(when: u64) -> (i64, u32, u32) {
    // days to civil date, by Howard Hinnant
    let z = (when as i64 + UTC_OFFSET.load(Ordering::Relaxed)).div_euclid(86400) + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

pub fn this_month() -> (i64, u32) {
    let (y, m, _) = date(now());
    (y, m)
}

fn days(year: i64, month: u32) -> usize {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Show {
    pub card: AnimeCard,
    pub seconds: f64,
    pub episodes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    pub seconds: f64,
    pub episodes: u64,
    /// seconds of each day of the month, or of each month of the year
    pub bars: Vec<f64>,
    /// the most watched first
    pub shows: Vec<Show>,
}

impl Library {
    /// The player is at `pos` of an episode. Adds the time since the last call; `finished`: it just got to its end.
    pub(crate) fn count(&mut self, ep_url: &str, pos: f64, finished: bool, t: u64) {
        let Some(card) = self.history.iter().find(|h| h.ep_url == ep_url).map(|h| h.card.clone()) else { return };
        let mut secs = 0.0;
        if let Some((_, p, at)) = self.counting.as_ref().filter(|c| c.0 == ep_url) {
            let gone = t.saturating_sub(*at);
            if gone < 5 && !finished {
                return; // some players tell many times a second
            }
            if gone <= 120 {
                secs = (pos - p).clamp(0.0, gone as f64); // a jump forward is not time watched
            }
        }
        self.counting = Some((ep_url.into(), pos, t));
        if secs == 0.0 && !finished {
            return;
        }
        if self.device.is_empty() {
            let seed = format!("{:?} {}", std::time::SystemTime::now(), std::process::id());
            self.device = Sha256::digest(seed).iter().take(4).map(|b| format!("{b:02x}")).collect();
        }
        let since = format!("since:{}", self.device);
        if !self.notes.contains_key(&since) {
            self.note(&since, t.into());
        }
        let (year, month, day) = date(t);
        let key = format!("watch:{year:04}-{month:02}:{}", self.device);
        let mut all = self.notes.get(&key).map(|n| n.value.clone()).filter(Value::is_object).unwrap_or(json!({}));
        let show = &mut all[card.url.as_str()];
        if !show.is_object() {
            *show = json!({"s": card.source, "t": card.title, "p": card.poster, "e": 0, "d": {}});
        }
        show["e"] = json!(show["e"].as_u64().unwrap_or(0) + finished as u64);
        let day = &mut show["d"][day.to_string()];
        *day = json!((day.as_f64().unwrap_or(0.0) + secs).round());
        self.note(&key, all);
    }

    /// A month, or without one the whole year. `hidden`: sites that are not shown now.
    pub fn summary(&self, year: i64, month: Option<u32>, hidden: impl Fn(&str) -> bool) -> Summary {
        let mut out = Summary { bars: vec![0.0; month.map_or(12, |m| days(year, m))], ..Default::default() };
        let mut add = |m: u32, d: u32, secs: f64| {
            out.seconds += secs;
            if let Some(b) = out.bars.get_mut(if month.is_some() { d } else { m }.saturating_sub(1) as usize) {
                *b += secs;
            }
        };
        let wanted = |y: i64, m: u32| y == year && month.is_none_or(|x| x == m);
        let mut shows: Vec<Show> = Vec::new();
        for (k, n) in &self.notes {
            let Some((y, m)) = k.strip_prefix("watch:").and_then(|k| k.split(':').next()?.split_once('-')) else { continue };
            let (Ok(y), Ok(m)) = (y.parse(), m.parse()) else { continue };
            for (url, s) in n.value.as_object().into_iter().flatten().filter(|(url, _)| wanted(y, m) && !hidden(url)) {
                let text = |k: &str| s[k].as_str().map(String::from);
                let mut seconds = 0.0;
                for (d, secs) in s["d"].as_object().into_iter().flatten() {
                    let secs = secs.as_f64().unwrap_or(0.0);
                    add(m, d.parse().unwrap_or(0), secs);
                    seconds += secs;
                }
                let card = AnimeCard { source: text("s").unwrap_or_default(), url: url.clone(), title: text("t").unwrap_or_default(), poster: text("p"), badge: None };
                let episodes = s["e"].as_u64().unwrap_or(0);
                match shows.iter_mut().find(|x| x.card.url == card.url || crate::text::same_show(&x.card.title, &card.title)) {
                    Some(x) => (x.seconds, x.episodes) = (x.seconds + seconds, x.episodes + episodes),
                    None => shows.push(Show { card, seconds, episodes }),
                }
            }
        }
        let since = self.notes.iter().filter(|(k, _)| k.starts_with("since:")).filter_map(|(_, n)| n.value.as_u64()).min().unwrap_or(u64::MAX);
        let mut before = 0;
        for (url, p) in &self.progress {
            let (y, m, d) = date(p.when);
            // (marked by hand as watched, without a known length: no time was spent)
            if p.when < since && wanted(y, m) && !hidden(url) && (p.pos, p.dur) != (1440.0, 1440.0) {
                add(m, d, p.pos);
                before += (p.dur > 0.0 && p.pos / p.dur >= 0.9) as u64;
            }
        }
        out.episodes = before + shows.iter().map(|s| s.episodes).sum::<u64>();
        shows.retain(|s| s.seconds >= 60.0);
        shows.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
        out.shows = shows;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{HistoryEntry, Progress};

    fn watch(l: &mut Library, n: &str, from: u64, secs: u64, dur: f64) {
        let ep = format!("https://x/{n}/1");
        let card = AnimeCard { source: "x".into(), url: format!("https://x/{n}"), title: n.into(), poster: None, badge: None };
        l.history.insert(0, HistoryEntry { card, ep_num: 1.0, ep_label: String::new(), ep_url: ep.clone(), when: from, dub: false, pos: 0.0, dur: 0.0 });
        for s in 0..=secs * 4 {
            l.set_progress_at(&ep, s as f64 / 4.0, dur, false, from + s / 4); // four times a second
        }
    }

    #[test]
    fn dates() {
        assert_eq!((date(0), date(951_782_400), date(1_798_675_200)), ((1970, 1, 1), (2000, 2, 29), (2026, 12, 31)));
        assert_eq!((days(2026, 12), days(2028, 2), days(2100, 2)), (31, 29, 28));
    }

    #[test]
    fn adds_up() {
        let new_year = 1_798_761_600; // 1 January 2027
        let (mut pc, mut phone) = (Library::default(), Library::default());
        // from before there was any counting, on both devices
        for l in [&mut pc, &mut phone] {
            l.progress.insert("https://x/old/1".into(), Progress { pos: 1400.0, dur: 1400.0, when: new_year - 9 * 86400 });
            l.progress.insert("https://x/old/2".into(), Progress { pos: 1440.0, dur: 1440.0, when: new_year - 9 * 86400 });
        }
        watch(&mut pc, "naruto", new_year - 600, 1200, 1300.0);
        watch(&mut phone, "naruto", new_year + 86400, 300, 1300.0);
        watch(&mut phone, "secret", new_year + 86400, 400, 1300.0);
        // jumping about, a long pause, and marking by hand are not time watched
        let ep = "https://x/naruto/1";
        let at = new_year + 90000;
        phone.set_progress_at(ep, 10.0, 1300.0, false, at);
        phone.set_progress_at(ep, 900.0, 1300.0, false, at + 10);
        phone.set_progress_at(ep, 100.0, 1300.0, false, at + 20);
        phone.set_progress_at(ep, 700.0, 1300.0, false, at + 4000);
        phone.mark(&[ep.into()], true);
        let sent = phone.without(|s| s.contains("secret"));
        pc.merge(&sent);
        phone.merge(&pc.without(|_| false));

        let jan = pc.summary(2027, Some(1), |_| false);
        // (the five seconds up to midnight belong to the new day)
        assert_eq!((jan.seconds.round(), jan.episodes), (605.0 + 300.0 + 10.0, 1));
        assert_eq!((jan.bars.len(), jan.bars[0].round(), jan.bars[1].round()), (31, 605.0, 310.0));
        assert_eq!((jan.shows.len(), jan.shows[0].card.title.as_str()), (1, "naruto"), "both devices' time in one row");
        let year = pc.summary(2026, None, |_| false);
        assert_eq!((year.seconds.round(), year.episodes, year.bars[11].round()), (1995.0, 1, 1995.0));
        // what is not shared stays on its own device, and is not lost by a sync
        assert_eq!(phone.summary(2027, Some(1), |_| false).shows.len(), 2);
        assert_eq!(phone.summary(2027, Some(1), |s| s.contains("secret")).shows.len(), 1);
    }
}
