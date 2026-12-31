//! Text that leaves the app by the user's own hand: a link to an anime, and a problem report. The Android app
//! writes the same link (Share.kt), so either app opens what the other shared.

use crate::{AnimeCard, SourceManager};
use regex::Regex;
use url::Url;

/// `waku://anime?s=<source>&u=<page>&t=<title>`; None for 18+ sources, which are never shared.
pub fn link(m: &SourceManager, source: &str, url: &str, title: &str) -> Option<String> {
    if m.is_adult(source) || m.base(source).is_none() {
        return None;
    }
    let q = url::form_urlencoded::Serializer::new(String::new()).append_pair("s", source).append_pair("u", url).append_pair("t", title).finish();
    Some(format!("waku://anime?{}", q.replace('+', "%20")))
}

/// The link inside a pasted text, if there is one.
pub fn find(text: &str) -> Option<&str> {
    let at = text.find("waku://anime?")?;
    text[at..].split_whitespace().next()
}

/// The card a link names; None unless it is a page on one of this app's own (not 18+) sources.
pub fn card(m: &SourceManager, link: &str) -> Option<AnimeCard> {
    let link = Url::parse(link).ok()?;
    let get = |k: &str| link.query_pairs().find(|p| p.0 == k).map(|p| p.1.into_owned());
    let (source, url) = (get("s")?, get("u")?);
    let base = m.get(&source).filter(|_| !m.is_adult(&source))?.base().to_string();
    // anyone can write a link: never load an address outside the source's own site
    let page = Url::parse(&url).ok()?;
    if page.scheme() != "https" || page.origin() != Url::parse(&base).ok()?.origin() {
        return None;
    }
    Some(AnimeCard { source, url, title: get("t").unwrap_or_default(), poster: None, badge: None })
}

/// An error text on one line, with links cut to the site: they can carry the IP address and sessions.
pub fn safe_cause(cause: &str) -> String {
    let one = cause.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("; ");
    let cut = Regex::new(r#"https?://([^/\s"')]+)[^\s"')]*"#).unwrap().replace_all(&one, "$1").into_owned();
    cut.chars().take(300).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let site = |id: &str, adult| crate::profile::SiteProfile { id: id.into(), name: id.into(), base: format!("https://{id}.com"), adult, ..Default::default() };
        let m = SourceManager::from_profiles(vec![site("a", false), site("x", true)]);
        let l = link(&m, "a", "https://a.com/เรื่อง/?p=1&q=2", "ชื่อ + A&B").unwrap();
        let c = card(&m, find(&format!("ชื่อ\n{l}\n\nวางข้อความนี้")).unwrap()).unwrap();
        assert_eq!((c.source.as_str(), c.url.as_str(), c.title.as_str()), ("a", "https://a.com/เรื่อง/?p=1&q=2", "ชื่อ + A&B"));
        assert!(link(&m, "x", "https://x.com/1", "t").is_none());
        for bad in ["s=x&u=https://x.com/1", "s=a&u=https://evil.com/1", "s=a&u=http://a.com/1", "s=a&u=https://a.com@evil.com/", "s=a&u=https://a.com:8443/", "s=a", "s=no&u=https://a.com/1"] {
            assert!(card(&m, &format!("waku://anime?{bad}")).is_none(), "{bad}");
        }
        assert_eq!(safe_cause("no: https://cdn.x.com/v?ip=1.2.3.4&t=9 (403)\n\n next"), "no: cdn.x.com (403); next");
    }
}
