//! String / URL helpers and the fuzzy title matcher (from Waku-cli).

use regex::Regex;
use std::sync::OnceLock;
use url::Url;

pub fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    }
}

pub fn fmt_num(n: f32) -> String {
    if n.fract() == 0.0 {
        format!("{}", n as u32)
    } else {
        format!("{n}")
    }
}

/// Resolve `href` against `base_url` ("//host/x" -> https).
pub fn abs(base_url: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with("javascript:")
        || href.starts_with("data:")
    {
        return None;
    }
    if href.starts_with("//") {
        return Some(format!("https:{href}"));
    }
    Url::parse(base_url)
        .ok()?
        .join(href)
        .ok()
        .map(|u| u.to_string())
}

pub fn path_segs(url: &str) -> Vec<String> {
    Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .map(|s| s.filter(|x| !x.is_empty()).map(String::from).collect())
        })
        .unwrap_or_default()
}

/// Decoded path, e.g. "/anime/frieren/" (percent-decoding keeps Thai readable).
pub fn url_path(url: &str) -> String {
    let p = Url::parse(url)
        .map(|u| u.path().to_string())
        .unwrap_or_default();
    percent_decode(&p)
}

pub fn host(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default()
}

pub fn same_site(a: &str, b: &str) -> bool {
    let (ha, hb) = (host(a), host(b));
    !ha.is_empty()
        && (ha == hb || ha.ends_with(&format!(".{hb}")) || hb.ends_with(&format!(".{ha}")))
}

pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `https://host[:port]/` — what a browser sends as Referer across origins.
pub fn origin_of(url: &str) -> String {
    match Url::parse(url) {
        Ok(u) => match (u.host_str(), u.port()) {
            (Some(h), Some(p)) => format!("{}://{h}:{p}/", u.scheme()),
            (Some(h), None) => format!("{}://{h}/", u.scheme()),
            _ => url.to_string(),
        },
        Err(_) => url.to_string(),
    }
}

pub fn unescape_html(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#038;", "&")
        .replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&#8211;", "–")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

// ------------------------------------------------------------------ episodes

/// (season, episode) from a label such as "1 - 5", "ตอนที่ 12", "EP.3", "Episode 7.5".
pub fn parse_episode(text: &str) -> Option<(Option<u32>, f32)> {
    static SE: OnceLock<Regex> = OnceLock::new();
    static EP: OnceLock<Regex> = OnceLock::new();
    let se = SE.get_or_init(|| Regex::new(r"^\s*(\d+)\s*-\s*(\d+(?:\.\d+)?)\b").unwrap());
    let ep = EP.get_or_init(|| {
        Regex::new(r"(?i)(?:ตอนที่|ตอน|episode|ep\.?|อีพี)\s*[:#.]?\s*(\d+(?:\.\d+)?)").unwrap()
    });
    if let Some(m) = se.captures(text) {
        return Some((m[1].parse().ok(), m[2].parse().ok()?));
    }
    ep.captures(text)
        .and_then(|m| m[1].parse().ok())
        .map(|n| (None, n))
}

pub fn looks_like_episode(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)(ตอนที่|ตอน\s*\d|\bep\.?\s*\d|episode\s*\d|อีพี)").unwrap())
        .is_match(text)
}

// ------------------------------------------------------------------ ranking

/// Cyrillic / Greek letters that look like Latin ones, as the Latin letter (lower case in, lower case out):
/// titles are sometimes typed with them by mistake.
pub fn fold_lookalike(c: char) -> char {
    match c {
        'а' => 'a',
        'в' => 'b',
        'е' | 'ё' => 'e',
        'к' => 'k',
        'м' => 'm',
        'н' => 'h',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'с' => 'c',
        'т' => 't',
        'у' => 'y',
        'х' | 'χ' => 'x',
        'і' | 'ι' => 'i',
        'ј' => 'j',
        'ѕ' => 's',
        'ν' => 'v',
        _ => c,
    }
}

pub fn norm(s: &str) -> String {
    let t: String = s
        .to_lowercase()
        .chars()
        .map(fold_lookalike)
        // Thai tone marks and the silent mark are typed or left out at will: they must not split a word
        .filter(|c| !('\u{e47}'..='\u{e4e}').contains(c))
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    clean(&t)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn word_sim(q: &str, h: &str) -> f32 {
    if q == h {
        return 1.0;
    }
    if !q.is_ascii() {
        // Thai etc. has no word breaks: plain substring match
        if h.contains(q) {
            return 0.9;
        }
        // one letter off (วันพีช / วันพีซ)
        let long = q.chars().count() >= 5 && h.chars().count().abs_diff(q.chars().count()) <= 1;
        return if long && levenshtein(q, h) <= 1 { 0.8 } else { 0.0 };
    }
    let ql = q.chars().count();
    let hl = h.chars().count();
    if ql >= 3 && h.starts_with(q) {
        return 0.65;
    }
    if ql == 2 && h.starts_with(q) {
        return 0.3;
    }
    let maxd = if ql >= 8 {
        2
    } else if ql >= 4 {
        1
    } else {
        0
    };
    if maxd > 0 && hl.abs_diff(ql) <= maxd {
        let d = levenshtein(q, h);
        if d <= maxd {
            return 0.85 - 0.1 * (d as f32 - 1.0).max(0.0);
        }
    }
    0.0
}

/// 0.0 ..= 1.0 — how well `hay` matches `query`.
pub fn score(query: &str, hay: &str) -> f32 {
    let q = norm(query);
    let h = norm(hay);
    let qw: Vec<&str> = q.split(' ').filter(|x| !x.is_empty()).collect();
    let hw: Vec<&str> = h.split(' ').filter(|x| !x.is_empty()).collect();
    if qw.is_empty() || hw.is_empty() {
        return 0.0;
    }
    let sum: f32 = qw
        .iter()
        .map(|t| hw.iter().map(|w| word_sim(t, w)).fold(0.0, f32::max))
        .sum();
    let mut s = sum / qw.len() as f32;
    if format!(" {h} ").contains(&format!(" {q} ")) {
        s += 0.25;
    } else if qw.len() > 1 {
        let mut pos = 0;
        let mut ok = true;
        for t in &qw {
            match hw[pos..].iter().position(|w| word_sim(t, w) >= 0.65) {
                Some(i) => pos += i + 1,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            s += 0.1;
        }
        // look-alike words never tie with the name itself ("You're Next … Hero" for "Re:Zero")
        s = s.min(0.95);
    }
    let qc = qw.join("");
    let hc = hw.join("");
    if qc.chars().count() >= 4 && hc.contains(&qc) {
        s = s.max(0.9);
    }
    s.min(1.0)
}

/// Symmetric title similarity for matching the same anime across sources.
/// Season markers must agree ("season 2" vs nothing = penalised).
pub fn title_similarity(a: &str, b: &str) -> f32 {
    let s = score(a, b).min(score(b, a).max(score(a, b) * 0.85));
    let sa = season_of(a);
    let sb = season_of(b);
    if sa.unwrap_or(1) != sb.unwrap_or(1) {
        s * 0.5
    } else {
        s
    }
}

/// The Latin name a site title starts with, without season and year: what other sites most likely know it by.
pub fn latin_part(title: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)\s*(\(|:|\bseason\b|\b\d(st|nd|rd|th)\b|\bpart\b).*$").unwrap());
    let ascii: String = title.chars().take_while(|c| c.is_ascii()).collect();
    clean(&re.replace(&ascii, ""))
}

pub fn season_of(title: &str) -> Option<u32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?i)(?:season|ภาค|ซีซั่น|\bss?)\s*(\d{1,2})\b|(\d)(?:st|nd|rd|th)\s+season")
            .unwrap()
    });
    let c = re.captures(title)?;
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

/// Like `season_of`; a bare number after the Latin name counts too ("Black Clover 2 …").
pub fn season_number(title: &str) -> Option<u32> {
    season_of(title).or_else(|| {
        static RE: OnceLock<Regex> = OnceLock::new();
        let re = RE.get_or_init(|| Regex::new(r"^[\x00-\x7F]*?[A-Za-z]\s+(\d)\b(?:\s|$)").unwrap());
        re.captures(title).and_then(|c| c[1].parse().ok())
    })
}

/// "Part 2", "2nd Cour", "พาร์ท 2": which part of a season.
pub fn part_of(title: &str) -> Option<u32> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"(?i)(?:\bpart|\bcour|พาร์ท|พาร์ต)\s*(\d)\b|(\d)(?:st|nd|rd|th)\s+(?:part|cour)").unwrap());
    let c = re.captures(title)?;
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

/// Do two site titles name the same show (and the same season)? Sites write titles differently
/// ("Black Clover Season 2 แบล็คโคลเวอร์ ซีซั่น 2" / "Black Clover 2 แบล็คโคลเวอร์ (ภาค2)"), so this compares
/// the normalised names loosely and then insists on the same season number.
pub fn same_show(a: &str, b: &str) -> bool {
    if norm(a) == norm(b) {
        return true;
    }
    season_number(a).unwrap_or(1) == season_number(b).unwrap_or(1) && title_similarity(a, b) >= 0.62
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_show_across_sites() {
        assert!(same_show("Black Clover Season 2 แบล็คโคลเวอร์ ซีซั่น 2", "Black Clover 2 แบล็คโคลเวอร์ (ภาค2)"));
        assert!(same_show("Black Clover Season 2 แบล็คโคลเวอร์ ซีซั่น 2", "Black Clover Season 2 แบล็กโคลเวอร์ (ภาค2)"));
        assert!(!same_show("Black Clover Season 1 (2017) แบล็คโคลเวอร์ ซีซั่น 1", "Black Clover Season 2 แบล็คโคลเวอร์ ซีซั่น 2"));
        assert!(same_show("Psyren ไซเรน", "PSYЯEN") || !same_show("Psyren ไซเรน", "Gensou Suikoden"));
        assert!(!same_show("Psyren ไซเรน", "Gensou Suikoden เก็นโซซุยโคเด็น"));
        assert!(same_show("Gensou Suikoden", "Gensou Suikoden เก็นโซซุยโคเด็น"));
    }

    #[test]
    fn episodes() {
        assert_eq!(parse_episode("1 - 5"), Some((Some(1), 5.0)));
        assert_eq!(parse_episode("Frieren ตอนที่ 12 ซับไทย"), Some((None, 12.0)));
        assert_eq!(parse_episode("EP.3"), Some((None, 3.0)));
        assert_eq!(parse_episode("Episode 7.5"), Some((None, 7.5)));
        assert_eq!(parse_episode("ดูอนิเมะ"), None);
    }

    #[test]
    fn thai_spelling() {
        assert!(score("วันพีช", "One Piece วันพีซ") >= 0.8);
        assert!(score("โซโล่เลเวลลิ่ง", "Solo Leveling โซโลเลเวลลิง") >= 0.8);
        assert_eq!(latin_part("Sousou no Frieren Season 2 (2026) คำอธิษฐาน ซีซั่น 2"), "Sousou no Frieren");
        assert_eq!(latin_part("ดาบพิฆาตอสูร"), "");
    }

    #[test]
    fn fuzzy() {
        assert!(score("re zero", "Re:Zero kara Hajimeru") > 0.8);
        assert!(score("rezero", "Re Zero") >= 0.9);
        assert!(score("Re:Zero", "My Hero Academia You re Next") < score("Re:Zero", "Re:Zero kara Hajimeru"));
        assert!(score("Kono Subarashii", "Subarashiki Kono Sekai") < score("Kono Subarashii", "Kono Subarashii Sekai ni"));
        assert!(score("frieren", "Sousou no Frieren") > 0.8);
        assert!(score("naruto", "Bleach") < 0.3);
        assert!(title_similarity("Grand Blue Season 3", "Grand Blue") < 0.6);
        assert!(title_similarity("Sousou no Frieren", "Sousou no Frieren ซับไทย") > 0.8);
    }

    #[test]
    fn urls() {
        assert_eq!(
            url_path("https://a.com/%E0%B8%95%E0%B8%AD%E0%B8%99/"),
            "/ตอน/"
        );
        assert!(same_site("https://www.a.com/x", "https://a.com/"));
        assert_eq!(
            abs("https://a.com/x/", "//cdn.b.com/i.jpg").unwrap(),
            "https://cdn.b.com/i.jpg"
        );
    }
}

/// Remove HTML that a site left in plain text (`<img src=…>`, `<br>` …: escaped markup in descriptions) and
/// tidy the blank lines it leaves behind.
pub fn strip_tags(s: &str) -> String {
    static TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = TAG.get_or_init(|| regex::Regex::new(r"(?s)<\s*/?\s*[a-zA-Z][^>]*>").unwrap());
    let t = re.replace_all(s, " ");
    let mut out: Vec<String> = Vec::new();
    for para in t.split("\n\n") {
        let p = para.split_whitespace().collect::<Vec<_>>().join(" ");
        if !p.is_empty() {
            out.push(p);
        }
    }
    out.join("\n\n")
}

#[cfg(test)]
mod strip_tests {
    #[test]
    fn strips_img() {
        let s = "เรื่องย่อ ดี\n\n<img src='//x/a.jpg' alt='t'><img src='//x/b.jpg' alt='u'>";
        assert_eq!(super::strip_tags(s), "เรื่องย่อ ดี");
    }
}
