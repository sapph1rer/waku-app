//! Friends of the account: anime and watch party invitations sent between them, and what they are watching.

use crate::account::{Account, HTTP, send, url};
use crate::{SourceManager, share};
use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Something that can be opened: `link` is a waku:// link (see `share.rs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watching {
    pub link: String,
    pub title: String,
    /// number of the episode, as text
    pub ep: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Person {
    pub username: String,
    pub name: String,
    /// number of the picture, 0 = none
    pub avatar: u64,
    #[serde(deserialize_with = "lenient")]
    pub watching: Option<Watching>,
    /// when that was told
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Body {
    Anime { link: String, title: String },
    /// come and watch: the room's code, and what is on
    Party { code: String, title: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Letter {
    pub id: i64,
    pub username: String,
    pub name: String,
    pub at: u64,
    /// None: something a newer version sends
    #[serde(deserialize_with = "lenient")]
    pub body: Option<Body>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Friends {
    pub friends: Vec<Person>,
    /// want to be friends
    pub asked: Vec<Person>,
    /// did not answer yet
    pub waiting: Vec<Person>,
    /// the newest first
    pub mail: Vec<Letter>,
}

/// Other people's apps write these: what does not fit is nothing.
fn lenient<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).ok())
}

/// A party invitation is worth this long, and "watching" is told anew every ten minutes.
const INVITE: u64 = 3 * 3600;
const NOW: u64 = 15 * 60;

impl Friends {
    /// Leaves out what is over or unknown, and keeps texts short.
    fn tidy(mut self, now: u64) -> Friends {
        let short = |s: &mut String, n: usize| *s = s.chars().filter(|c| !c.is_control()).take(n).collect();
        for p in &mut self.friends {
            p.watching.take_if(|_| p.at + NOW < now);
            if let Some(w) = &mut p.watching {
                short(&mut w.title, 150);
                short(&mut w.ep, 12);
            }
        }
        self.mail.retain_mut(|m| match &mut m.body {
            Some(Body::Anime { title, .. }) => {
                short(title, 150);
                true
            }
            Some(Body::Party { title, code }) => {
                short(title, 150);
                short(code, 20);
                m.at + INVITE >= now
            }
            None => false,
        });
        self
    }

    /// What waits for an answer.
    pub fn news(&self) -> usize {
        self.asked.len() + self.mail.len()
    }
}

impl Account {
    fn friends_job(&self, path: &str, body: Option<Value>) -> Result<Friends> {
        let r = match body {
            Some(b) => HTTP.post(url(path)).json(&b),
            None => HTTP.get(url(path)),
        };
        let f: Friends = send(self.auth(r))?.json()?;
        Ok(f.tidy(crate::store::now()))
    }
    pub fn friends(&self) -> Result<Friends> {
        self.friends_job("friends", None)
    }
    /// Asks, or agrees when they asked.
    pub fn add_friend(&self, username: &str) -> Result<Friends> {
        self.friends_job("friends", Some(json!({"username": username})))
    }
    /// Also turns a request down and takes one back.
    pub fn remove_friend(&self, username: &str) -> Result<Friends> {
        self.friends_job("friends/remove", Some(json!({"username": username})))
    }
    pub fn remove_letter(&self, id: i64) -> Result<Friends> {
        self.friends_job("mail/remove", Some(json!({"id": id})))
    }
    pub fn send_to(&self, username: &str, body: &Body) -> Result<()> {
        send(self.auth(HTTP.post(url("mail")).json(&json!({"to": username, "body": body}))))?;
        Ok(())
    }
    /// Shows friends what is on; None: nothing. 18+ shows are never told.
    pub fn tell_watching(&self, m: &SourceManager, now: Option<(&str, &str, &str, &str)>) -> Result<()> {
        let w = now.and_then(|(source, page, title, ep)| Some(Watching { link: share::link(m, source, page, title)?, title: title.into(), ep: ep.into() }));
        send(self.auth(HTTP.put(url("watching")).json(&w)))?;
        Ok(())
    }
    /// The file with somebody's picture; fetched once.
    pub fn picture_of(&self, username: &str, avatar: u64) -> Result<PathBuf> {
        if username.is_empty() || !username.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(anyhow!("bad username"));
        }
        let dir = crate::profile::cache_dir().join("friends");
        let file = dir.join(format!("{username}-{avatar}.jpg"));
        if !file.exists() {
            let b = send(self.auth(HTTP.get(url(&format!("avatar/{username}")))))?.bytes()?;
            std::fs::create_dir_all(&dir)?;
            std::fs::write(&file, b)?;
        }
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_others_send() {
        let j = json!({
            "friends": [
                {"username": "a", "name": "A", "avatar": 2, "watching": {"link": "waku://x", "title": "T\nU", "ep": "3"}, "at": 10_000},
                {"username": "b", "name": "B", "avatar": 0, "watching": {"title": 5}, "at": 10_000},
                {"username": "c", "name": "C", "avatar": 0, "watching": {"link": "x"}, "at": 5_000},
                {"username": "d", "name": "D", "avatar": 0, "watching": null, "at": 0},
            ],
            "asked": [{"username": "e", "name": "E", "avatar": 0}],
            "mail": [
                {"id": 5, "username": "a", "name": "A", "at": 1, "body": {"k": "party", "code": "X", "title": "old"}},
                {"id": 4, "username": "a", "name": "A", "at": 9_999, "body": {"k": "party", "code": "K7F3-9QMX", "title": "T"}},
                {"id": 3, "username": "a", "name": "A", "at": 1, "body": {"k": "anime", "link": "waku://x", "title": "x".repeat(500)}},
                {"id": 2, "username": "a", "name": "A", "at": 1, "body": {"k": "something new"}},
            ]
        });
        let f = serde_json::from_value::<Friends>(j).unwrap().tidy(10_900);
        assert_eq!(f.friends.iter().map(|p| p.watching.is_some()).collect::<Vec<_>>(), [true, false, false, false]);
        assert_eq!(f.friends[0].watching.as_ref().unwrap().title, "TU");
        assert_eq!(f.mail.iter().map(|m| m.id).collect::<Vec<_>>(), [4, 3]);
        assert!(matches!(&f.mail[1].body, Some(Body::Anime { title, .. }) if title.len() == 150));
        assert_eq!(f.news(), 3);
        // the phone reads it back as it was
        assert_eq!(serde_json::from_value::<Friends>(json!(f)).unwrap(), f);
    }
}
