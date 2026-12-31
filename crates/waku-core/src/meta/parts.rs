//! The parts of a franchise: which season each AniList entry is, and where a source has it.
//! Kept on disk a week (`<cache>/order/<id>.json`).

use super::anilist::{OrderItem, watch_order};
use super::{AnimeMeta, match_score, queries_for};
use crate::http::{Http, par_map};
use crate::manager::SourceManager;
use crate::model::AnimeCard;
use crate::text::{latin_part, norm, part_of, season_number, season_of};
use anyhow::Result;

const KEEP_SECS: u64 = 7 * 86_400;
/// A page this close to an entry is that entry; pages of some other arc of the same show stay just under it.
const SURE: f64 = 0.93;

/// Every part of the show's franchise in air-date order, 18+ ones left out.
pub fn franchise(http: &Http, id: u64) -> Result<Vec<OrderItem>> {
    let path = crate::profile::cache_dir().join("order").join(format!("{id}.json"));
    let young = path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a.as_secs() < KEEP_SECS);
    let kept = || serde_json::from_str::<Vec<OrderItem>>(&std::fs::read_to_string(&path).ok()?).ok();
    let mut items = match kept().filter(|_| young) {
        Some(v) => v,
        None => {
            let v = watch_order(http, id)?;
            let _ = path.parent().map(std::fs::create_dir_all);
            let _ = std::fs::write(&path, serde_json::to_string(&v)?);
            v
        }
    };
    items.retain(|i| !i.meta.adult || i.meta.anilist_id == Some(id));
    Ok(items)
}

fn titles(m: &AnimeMeta) -> impl Iterator<Item = &str> {
    [&m.title_english, &m.title_romaji].into_iter().flatten().map(String::as_str)
}

/// (season, part) of each entry; None for movies, OVAs and side stories. AniList has an entry per season, and
/// one more for a season's second half ("Season 3 Part 2").
pub fn numbers(items: &[OrderItem]) -> Vec<Option<(u32, u32)>> {
    let mut last = (0, 1);
    // a film cut into episodes for TV is not a season ("Mugen Ressha-hen (TV)")
    let films: Vec<String> = items.iter().filter(|i| i.meta.format.as_deref() == Some("MOVIE")).filter_map(|i| i.meta.title_romaji.as_deref()).map(norm).collect();
    let recut = |m: &AnimeMeta| m.title_romaji.as_deref().is_some_and(|t| films.contains(&norm(&t.replace("(TV)", ""))));
    items
        .iter()
        .map(|i| {
            if !i.main || !matches!(i.meta.format.as_deref(), Some("TV" | "TV_SHORT" | "ONA")) || recut(&i.meta) {
                return None;
            }
            let part = titles(&i.meta).find_map(part_of).unwrap_or(1);
            let mut now = match titles(&i.meta).find_map(season_of) {
                Some(s) => (s, part),
                None if part > 1 => (last.0.max(1), part),
                None => (last.0 + 1, 1),
            };
            if now == last {
                now.1 += 1;
            }
            last = now;
            Some(now)
        })
        .collect()
}

/// One line of the season menu on a title page.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Choice {
    /// AniList's entry; None for a season the page has and AniList does not
    pub id: Option<u64>,
    /// the season on the page itself: nothing to look for
    pub on_page: Option<u32>,
    /// 0 = a movie, OVA or side story
    pub season: u32,
    /// 0 = the season is in one piece
    pub part: u32,
    pub title_english: Option<String>,
    pub title_romaji: Option<String>,
    pub format: Option<String>,
    pub episodes: Option<u32>,
    pub year: Option<u32>,
    pub released: bool,
    /// the page is about this one
    pub here: bool,
}

/// The season menu for a page that is entry `id` and holds `on_page` seasons: seasons first, then the rest.
pub fn choices(items: &[OrderItem], id: Option<u64>, on_page: &[u32]) -> Vec<Choice> {
    let numbers = numbers(items);
    let several = on_page.len() > 1;
    let make = |i: Option<&OrderItem>, (season, part): (u32, u32), on_page: Option<u32>| Choice {
        id: i.and_then(|i| i.meta.anilist_id),
        on_page,
        season,
        part,
        title_english: i.and_then(|i| i.meta.title_english.clone()),
        title_romaji: i.and_then(|i| i.meta.title_romaji.clone()),
        format: i.and_then(|i| i.meta.format.clone()),
        episodes: i.and_then(|i| i.meta.episodes),
        year: i.and_then(|i| i.meta.year),
        released: i.is_none_or(|i| i.meta.status.as_deref() != Some("NOT_YET_RELEASED")),
        here: !several && i.is_some_and(|i| i.meta.anilist_id == id),
    };
    let split = |s: u32| numbers.iter().flatten().any(|n| n.0 == s && n.1 > 1);
    let mut out = Vec::new();
    if several {
        for s in on_page {
            out.push(make(items.iter().zip(&numbers).find(|x| *x.1 == Some((*s, 1))).map(|x| x.0), (*s, 0), Some(*s)));
        }
    }
    for (i, n) in items.iter().zip(&numbers) {
        if let Some((s, p)) = n.filter(|n| !several || !on_page.contains(&n.0)) {
            out.push(make(Some(i), (s, if split(s) { p } else { 0 }), None));
        }
    }
    out.sort_by_key(|c| (c.season, c.part));
    out.extend(items.iter().zip(&numbers).filter(|x| x.1.is_none()).map(|(i, _)| make(Some(i), (0, 0), None)));
    out
}

fn says_movie(title: &str) -> bool {
    let t = title.to_lowercase();
    ["movie", "มูฟวี่", "ภาพยนตร์", "gekijou"].iter().any(|w| t.contains(w))
}

/// Named after a part of the story.
fn says_arc(title: &str) -> bool {
    let t = title.to_lowercase();
    t.contains("-hen") || t.split(|c: char| !c.is_alphanumeric()).any(|w| w == "arc" || w == "hen")
}

/// Which entry a page of a source is: (index, how sure). Sites write "Name Season 2 (2026) ชื่อไทย ซีซั่น 2" where
/// AniList has "Name: Some Arc" or "Name 2nd Season", so the season's number counts as much as the name.
fn entry_of(card: &AnimeCard, items: &[OrderItem], numbers: &[Option<(u32, u32)>]) -> Option<(usize, f64)> {
    let part = part_of(&card.title);
    // ("Name Part 2" is not "Name 2")
    let season = season_of(&card.title).or_else(|| season_number(&card.title).filter(|_| part.is_none()));
    let part = part.unwrap_or(1);
    static YEAR: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let year = YEAR.get_or_init(|| regex::Regex::new(r"\((?:19|20)\d\d\)").unwrap());
    let queries = queries_for(&year.replace_all(&card.title, " "), &card.url);
    let base = norm(&latin_part(&card.title));
    let movie = says_movie(&card.title);
    let same_name = |m: &AnimeMeta| titles(m).any(|t| !base.is_empty() && strsim::jaro_winkler(&norm(&latin_part(t)), &base) >= 0.93);
    let family = items.iter().any(|i| i.main && same_name(&i.meta));
    let mut best: Option<(usize, f64)> = None;
    for (i, (item, number)) in items.iter().zip(numbers).enumerate() {
        let mut score = queries.iter().map(|q| match_score(q, &item.meta, 0)).fold(0.0, f64::max);
        let film = item.meta.format.as_deref() == Some("MOVIE");
        match number {
            Some((s, p)) => {
                if family && !movie && season == Some(*s) && part == *p {
                    score = score.max(0.99);
                } else if season.is_some_and(|n| n != *s) || part != *p {
                    score -= 0.3;
                } else if season.is_none() && *s > 1 && score < 0.97 {
                    score -= 0.2; // a page without a number is the first season, or says the arc's name
                }
            }
            None if season.is_some() && score < 0.97 => score -= 0.3,
            None => {}
        }
        if says_arc(&card.title) && !titles(&item.meta).any(says_arc) {
            score -= 0.15;
        }
        if film != movie {
            score -= if movie { 0.25 } else { 0.06 };
        }
        if best.is_none_or(|b| score > b.1) {
            best = Some((i, score));
        }
    }
    best.filter(|b| b.1 >= SURE)
}

/// What to search a source for, best first.
fn search_names(want: &OrderItem, items: &[OrderItem]) -> Vec<String> {
    let first = items.iter().find(|i| i.main).unwrap_or(want);
    let mut out: Vec<String> = Vec::new();
    let all = [&want.meta.title_romaji, &want.meta.title_english].into_iter().flatten().cloned();
    let bases = titles(&want.meta).chain(titles(&first.meta)).map(latin_part);
    for n in all.chain(bases) {
        if n.chars().count() >= 3 && !out.iter().any(|x| norm(x) == norm(&n)) {
            out.push(n);
        }
    }
    out.truncate(5);
    out
}

impl SourceManager {
    /// The page of entry `id` on one source, and the season on that page when it holds several.
    fn part_on(&self, source: &str, items: &[OrderItem], numbers: &[Option<(u32, u32)>], id: u64) -> Option<(AnimeCard, Option<u32>)> {
        let at = items.iter().position(|i| i.meta.anilist_id == Some(id))?;
        let mut firsts: Vec<AnimeCard> = Vec::new(); // pages of the first season
        for name in search_names(&items[at], items) {
            // a site that is down stays down for the next name
            let mut best: Option<(f64, AnimeCard)> = None;
            for c in self.search(source, &name).ok()? {
                let Some((i, score)) = entry_of(&c, items, numbers) else { continue };
                if i == at {
                    if best.as_ref().is_none_or(|b| score > b.0) {
                        best = Some((score, c));
                    }
                } else if numbers[i] == Some((1, 1)) && !firsts.iter().any(|f| f.url == c.url) {
                    firsts.push(c);
                }
            }
            if let Some((_, c)) = best {
                return Some((c, None));
            }
        }
        // some sites put every season on one page
        let season = numbers[at].filter(|n| n.0 > 1 && n.1 == 1)?.0;
        firsts.into_iter().take(2).find(|c| self.detail(source, &c.url).is_ok_and(|d| d.episodes.iter().any(|e| e.season == season))).map(|c| (c, Some(season)))
    }

    /// The page of entry `id`: on this source, else on the first other one that has it.
    pub fn find_part(&self, source: &str, items: &[OrderItem], id: u64) -> Option<(AnimeCard, Option<u32>)> {
        let numbers = numbers(items);
        self.part_on(source, items, &numbers, id).or_else(|| {
            let others: Vec<&str> = self.sources().iter().map(|s| s.id()).filter(|s| *s != source && !self.is_adult(s) && !crate::health::source_down(s)).collect();
            par_map(&others, 8, |s| self.part_on(s, items, &numbers, id)).into_iter().flatten().next()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: u64, romaji: &str, english: &str, format: &str, main: bool) -> OrderItem {
        let s = |t: &str| (!t.is_empty()).then(|| t.to_string());
        OrderItem {
            meta: AnimeMeta { anilist_id: Some(id), title_romaji: s(romaji), title_english: s(english), format: s(format), ..Default::default() },
            relation: String::new(),
            main,
        }
    }
    fn page(title: &str) -> AnimeCard {
        AnimeCard { source: "x".into(), url: "https://x/1".into(), title: title.into(), poster: None, badge: None }
    }
    fn slayer() -> Vec<OrderItem> {
        vec![
            item(1, "Kimetsu no Yaiba", "Demon Slayer: Kimetsu no Yaiba", "TV", true),
            item(2, "Kimetsu no Yaiba: Mugen Ressha-hen", "Demon Slayer -Kimetsu no Yaiba- The Movie: Mugen Train", "MOVIE", true),
            item(5, "Kimetsu no Yaiba: Mugen Ressha-hen (TV)", "Demon Slayer: Kimetsu no Yaiba Mugen Train Arc", "TV", true),
            item(3, "Kimetsu no Yaiba: Yuukaku-hen", "Demon Slayer: Kimetsu no Yaiba Entertainment District Arc", "TV", true),
            item(4, "Kimetsu no Yaiba: Katanakaji no Sato-hen", "Demon Slayer: Kimetsu no Yaiba Swordsmith Village Arc", "TV", true),
        ]
    }

    #[test]
    fn seasons_are_numbered() {
        assert_eq!(numbers(&slayer()), [Some((1, 1)), None, None, Some((2, 1)), Some((3, 1))]);
        let titan = [
            item(1, "Shingeki no Kyojin", "Attack on Titan", "TV", true),
            item(2, "Shingeki no Kyojin OVA", "", "OVA", false),
            item(3, "Shingeki no Kyojin 2", "Attack on Titan Season 2", "TV", true),
            item(4, "Shingeki no Kyojin 3", "Attack on Titan Season 3", "TV", true),
            item(5, "Shingeki no Kyojin 3 Part 2", "Attack on Titan Season 3 Part 2", "TV", true),
            item(6, "Shingeki no Kyojin: The Final Season", "Attack on Titan Final Season", "TV", true),
            item(7, "Shingeki no Kyojin: The Final Season Part 2", "Attack on Titan Final Season Part 2", "TV", true),
        ];
        assert_eq!(numbers(&titan), [Some((1, 1)), None, Some((2, 1)), Some((3, 1)), Some((3, 2)), Some((4, 1)), Some((4, 2))]);
    }

    #[test]
    fn menu() {
        let items = slayer();
        let show = |v: Vec<Choice>| v.iter().map(|c| (c.season, c.id.unwrap_or(0), c.on_page, c.here)).collect::<Vec<_>>();
        // a page per season
        assert_eq!(show(choices(&items, Some(3), &[1])), [(1, 1, None, false), (2, 3, None, true), (3, 4, None, false), (0, 2, None, false), (0, 5, None, false)]);
        // the page holds the first two and one AniList does not know
        assert_eq!(
            show(choices(&items, Some(1), &[1, 2, 9])),
            [(1, 1, Some(1), false), (2, 3, Some(2), false), (3, 4, None, false), (9, 0, Some(9), false), (0, 2, None, false), (0, 5, None, false)]
        );
        assert_eq!(show(choices(&[], None, &[1, 2])), [(1, 0, Some(1), false), (2, 0, Some(2), false)]);
    }

    #[test]
    fn pages_find_their_entry() {
        let items = slayer();
        let n = numbers(&items);
        let id = |t: &str| entry_of(&page(t), &items, &n).map(|(i, _)| items[i].meta.anilist_id.unwrap());
        assert_eq!(id("Kimetsu no Yaiba ดาบพิฆาตอสูร ซับไทย"), Some(1));
        assert_eq!(id("Kimetsu no Yaiba Season 2 ดาบพิฆาตอสูร ภาค 2"), Some(3));
        assert_eq!(id("Kimetsu no Yaiba: Yuukaku-hen ดาบพิฆาตอสูร ย่านเริงรมย์"), Some(3));
        assert_eq!(id("Kimetsu no Yaiba Season 3 (2023) ดาบพิฆาตอสูร ซีซั่น 3"), Some(4));
        assert_eq!(id("Kimetsu no Yaiba Movie Mugen Ressha-hen เดอะมูฟวี่"), Some(2));
        assert_eq!(id("Demon Slayer Kimetsu No Yaiba Asakusa Arc (2021) ดาบพิฆาตอสูร ภาค ย่านอาซากุสะ"), None);
        assert_eq!(id("Naruto Shippuden นารูโตะ"), None);
        assert_eq!(id("Kimetsu no Yaiba Season 7"), None);
    }

    /// Asks AniList and the real sites: `cargo test -p waku-core live_parts -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_parts() {
        let m = SourceManager::load();
        for id in std::env::var("IDS").unwrap_or("101922,154587".into()).split(',').filter_map(|x| x.parse().ok()) {
            let t = std::time::Instant::now();
            let items = franchise(m.http(), id).unwrap();
            println!("--- {id}: {} parts, {:?}", items.len(), t.elapsed());
            for (i, n) in items.iter().zip(numbers(&items)) {
                println!("{:?} {:?} {:?} {:?} main={}", i.meta.anilist_id, n, i.meta.format, titles(&i.meta).next(), i.main);
            }
            for s in m.sources().iter().filter(|s| !m.is_adult(s.id())) {
                if std::env::var("HITS").is_ok() {
                    for c in search_names(&items[0], &items).iter().take(2).filter_map(|n| m.search(s.id(), n).ok()).flatten().take(14) {
                        println!("  {:<10} {} => {:?}", s.id(), c.title, entry_of(&c, &items, &numbers(&items)));
                    }
                    continue;
                }
                for (i, n) in items.iter().zip(numbers(&items)).filter(|(i, _)| i.main) {
                    let r = m.part_on(s.id(), &items, &numbers(&items), i.meta.anilist_id.unwrap());
                    println!("  {:<12} {n:?} -> {}", s.id(), r.map_or("-".into(), |(c, s)| format!("{} {s:?}", c.title)));
                }
            }
        }
    }
}
