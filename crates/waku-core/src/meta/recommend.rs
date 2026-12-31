//! What to watch next, from what the user has watched: AniList's recommendations for those shows, ranked by how
//! many of them agree and by the genres the user watches most.

use super::{AnimeMeta, anilist, identify};
use crate::http::Http;
use crate::text::{latin_part, norm};
use anyhow::Result;
use std::collections::HashMap;

/// A show the user knows: page, title and what is known about it.
pub type Known = (String, String, Option<AnimeMeta>);

fn name(m: &AnimeMeta) -> String {
    norm(&latin_part(m.title_romaji.as_deref().or(m.title_english.as_deref()).unwrap_or("")))
}

/// `have`: the names of every show the user knows, with or without details.
fn rank(known: &[AnimeMeta], have: &[String], found: Vec<(u64, f32, AnimeMeta)>) -> Vec<AnimeMeta> {
    let mut genres: HashMap<&str, f32> = HashMap::new();
    for g in known.iter().flat_map(|m| &m.genres) {
        *genres.entry(g).or_default() += 1.0 / known.len() as f32;
    }
    let mut sums: Vec<(f32, AnimeMeta)> = Vec::new();
    for (_, strength, m) in found {
        let owned = known.iter().any(|k| k.anilist_id == m.anilist_id) || known.iter().map(name).chain(have.iter().cloned()).any(|n| !n.is_empty() && n == name(&m)); // another season of it either
        if owned || m.adult || m.status.as_deref() == Some("NOT_YET_RELEASED") {
            continue;
        }
        match sums.iter_mut().find(|x| x.1.anilist_id == m.anilist_id) {
            Some(x) => x.0 += strength,
            None => {
                let taste = m.genres.iter().filter_map(|g| genres.get(g.as_str())).sum::<f32>() / m.genres.len().max(1) as f32;
                sums.push((strength + taste, m));
            }
        }
    }
    sums.sort_by(|a, b| b.0.total_cmp(&a.0));
    sums.into_iter().map(|x| x.1).take(20).collect()
}

/// `shows`: most recent first, without 18+ ones. Also answers what was looked up on the way, to be kept.
pub fn recommend(http: &Http, shows: Vec<Known>) -> Result<(Vec<AnimeMeta>, Vec<(String, String, AnimeMeta)>)> {
    let have: Vec<String> = shows.iter().map(|s| norm(&latin_part(&s.1))).collect();
    let (mut known, mut looked_up): (Vec<AnimeMeta>, Vec<_>) = Default::default();
    for (url, title, meta) in shows.into_iter().take(25) {
        let meta = match meta {
            Some(m) => m,
            // a show that came from another device has no details here yet: a few at a time
            None if looked_up.len() < 5 => {
                let m = identify(http, &title, &url, 0)?;
                looked_up.push((url, title, m.clone()));
                m
            }
            None => continue,
        };
        if meta.matched && !meta.adult {
            known.push(meta);
        }
    }
    let ids: Vec<u64> = known.iter().filter_map(|m| m.anilist_id).take(12).collect();
    if ids.is_empty() {
        return Ok((Vec::new(), looked_up));
    }
    Ok((rank(&known, &have, anilist::recommendations(http, &ids)?), looked_up))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agreement_and_taste_come_first() {
        let m = |id: u64, title: &str, genres: &[&str]| AnimeMeta {
            anilist_id: Some(id),
            title_romaji: Some(title.into()),
            genres: genres.iter().map(|g| g.to_string()).collect(),
            ..Default::default()
        };
        let known = [m(1, "Aaa", &["Action"]), m(2, "Bbb", &["Action", "Comedy"])];
        let adult = AnimeMeta { adult: true, ..m(9, "Adult", &["Action"]) };
        let found = vec![
            (1, 1.0, m(3, "Horror Show", &["Horror"])),
            (1, 0.6, m(4, "Both Like It", &["Action"])),
            (2, 0.7, m(4, "Both Like It", &["Action"])),
            (2, 1.0, m(5, "Aaa Season 2", &["Action"])),
            (2, 1.0, m(1, "Aaa", &["Action"])),
            (1, 1.0, adult),
            (1, 1.0, m(7, "Known By Name", &["Action"])),
            (1, 0.9, m(6, "Action Show", &["Action"])),
        ];
        assert_eq!(rank(&known, &[norm("Known By Name")], found).iter().map(|m| m.anilist_id.unwrap()).collect::<Vec<_>>(), [4, 6, 3]);
    }
}
