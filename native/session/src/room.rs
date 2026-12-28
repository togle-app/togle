//! The room of a Geni session: one timeline that a person, the lead and the
//! sessions that they named share on one computer. A session gets into it
//! only when a person adds it there. Its link to the lead, its private chat
//! and its earlier messages stay out of the room.
use crate::{Provider, geni_work::plain, team::Agent, team::Key};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most sessions in one room, without the lead.
pub const MEMBERS: usize = 6;
/// The longest words of one post.
pub const TEXT: usize = 3_000;
/// Posts in one answer. `Request::Earlier` reads the ones before.
pub const PAGE: usize = 60;
/// What a member gets of the posts that it missed, in letters.
pub const MISSED: usize = 3_000;

pub const CHANGED: &str = "The room changed. Look at it again before you send.";
pub const GONE: &str = "This room is no longer available.";
pub const PAUSED: &str = "The room is paused. Resume it to send messages.";
pub const NOT_HERE: &str = "This session is not in the room.";
pub const FAR: &str = "Only sessions on this computer can join the room.";
pub const TOO_MANY: &str = "Add up to 6 sessions to the room.";
pub const EMPTY: &str = "Write a message first.";
pub const TOO_LONG: &str = "Shorten the message to 3,000 characters or fewer.";

/// How messages reach a member. A legacy explicit review stays in effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handoff {
    /// Each one waits for the person.
    Review,
    /// Members exchange messages until the room is paused.
    #[default]
    Automatic,
}

/// One session that a person put into the room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub key: Key,
    #[serde(default)]
    pub handoff: Handoff,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub agent: Agent,
    #[serde(default)]
    pub handoff: Handoff,
    /// It has the tools of Togle, so it can answer in the room and ask others.
    pub speaks: bool,
    /// It is in the room and has no link to the lead.
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub chat_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub lead: u64,
    /// Goes up with each change of the goal, the members and their handoff.
    pub revision: u64,
    pub goal: String,
    pub paused: bool,
    pub members: Vec<Member>,
    /// The latest of them, oldest first.
    pub posts: Vec<Post>,
    #[serde(default, skip_serializing_if = "crate::is_false")]
    pub earlier: bool,
    /// Retained for older windows. Current hosts impose no turn limit.
    #[serde(default = "unlimited")]
    pub left: u32,
}

fn unlimited() -> u32 {
    u32::MAX
}

/// Who wrote a post, as it was called then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "who", rename_all = "snake_case")]
pub enum Author {
    Person,
    Session {
        key: Key,
        title: String,
        provider: Provider,
        /// It leads the room.
        #[serde(default, skip_serializing_if = "crate::is_false")]
        lead: bool,
    },
}

/// One message in the timeline. A question and its answer are two posts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    /// Unix time in milliseconds.
    pub at: u64,
    pub from: Author,
    /// The session that it goes to. An answer goes to who asked, and none
    /// means the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<Author>,
    pub text: String,
    /// The post that it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<String>,
    /// The message of the person that all of this belongs to, by its post.
    pub request: String,
    #[serde(flatten)]
    pub state: State,
}

/// Where a post stands. An answer never changes the state of a receipt: the
/// question says `Answered` and the answer is a post of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// Everyone in the room can read it, and it wakes nobody.
    Shared,
    /// It waits until its session can take it.
    Waits,
    /// It stands in the history of its session, which works on it.
    Received,
    Answered,
    /// The person has to let it go on. Only the person sees it.
    Held {
        why: Hold,
    },
    /// Its session finished, and Togle can't tell whether something there
    /// answers it. The person can read it in that session.
    Unmatched {
        why: Why,
    },
    /// The right, the goal or the member went away before anyone read it.
    Withdrawn,
    /// Nobody can say whether it arrived. Togle never sends it again.
    Unknown,
    Refused {
        text: String,
    },
}

/// Why a post waits for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// An older host paused a conversation.
    Limit,
    /// The person wrote to that session after the question went in.
    Mixed,
    /// Its session runs commands without asking.
    Unasked,
    #[serde(other)]
    Review,
}

/// Why no answer can be matched to a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// Its CLI does not tell Togle which words answer which message.
    Unsupported,
    /// Someone stopped the turn.
    Interrupted,
    /// Other messages went into the same turn.
    Mixed,
    /// The turn ended with an error.
    Failed,
    /// The session ended.
    Ended,
    /// The turn ended without words.
    #[serde(other)]
    Silent,
}

impl Why {
    /// For the person.
    pub fn words(self) -> &'static str {
        match self {
            Self::Unsupported => "Read the answer in its session.",
            Self::Interrupted => "Someone stopped this turn before the answer was complete.",
            Self::Mixed => {
                "Other messages went into the same turn. Read the answer in its session."
            }
            Self::Failed => "The turn ended with an error.",
            Self::Ended => "The session ended before it answered.",
            Self::Silent => "The session finished without an answer.",
        }
    }
}

/// What a person asks of a room.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Open {
        lead: u64,
    },
    Earlier {
        lead: u64,
        before: String,
    },
    /// The sessions of this computer that can join, members included.
    Choices {
        lead: u64,
    },
    /// Puts exactly these sessions into the room.
    Seats {
        lead: u64,
        revision: u64,
        seats: Vec<Seat>,
    },
    /// A message of the person. Without a name it goes to the lead. The same
    /// `id` never goes out twice.
    Say {
        lead: u64,
        revision: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Key>,
        text: String,
        id: String,
    },
    /// The person read a held post and lets it go on, or removes it.
    Decide {
        lead: u64,
        revision: u64,
        post: String,
        allow: bool,
    },
    /// Ends what still goes on for one message of the person. Unread posts
    /// are withdrawn. A turn that runs is not interrupted.
    Stop {
        lead: u64,
        request: String,
    },
}

impl Request {
    /// It changes nothing and sends nothing.
    pub fn looks(&self) -> bool {
        matches!(
            self,
            Self::Open { .. } | Self::Earlier { .. } | Self::Choices { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum Response {
    Room {
        room: Box<Room>,
    },
    Posts {
        posts: Vec<Post>,
        earlier: bool,
    },
    Choices {
        agents: Vec<Agent>,
    },
    /// Look at the room again, for this reason.
    Changed {
        text: String,
    },
    Refused {
        text: String,
    },
}

/// The members in the way they are kept, or what is wrong with them.
pub fn clean(seats: Vec<Seat>, lead: u64) -> Result<Vec<Seat>, &'static str> {
    let keys: BTreeSet<_> = seats.iter().map(|seat| &seat.key).collect();
    if seats.len() > MEMBERS {
        Err(TOO_MANY)
    } else if seats.iter().any(|seat| seat.key.host.is_some()) {
        Err(FAR)
    } else if keys.len() != seats.len() || seats.iter().any(|seat| seat.key.session == lead) {
        Err(CHANGED)
    } else {
        Ok(seats)
    }
}

/// The words of a post in the way they are kept, or what is wrong with them.
pub fn words(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        Err(EMPTY)
    } else if text.chars().count() > TEXT {
        Err(TOO_LONG)
    } else if !plain(text, TEXT) {
        Err(crate::collab::HIDDEN)
    } else {
        Ok(text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seat(session: u64) -> Seat {
        let key = Key {
            host: None,
            session,
        };
        Seat {
            key,
            handoff: Handoff::default(),
        }
    }

    #[test]
    fn a_room_takes_only_other_sessions_of_this_computer() {
        assert_eq!(clean(vec![seat(2), seat(3)], 1).unwrap().len(), 2);
        assert_eq!(clean(vec![seat(1)], 1), Err(CHANGED));
        assert_eq!(clean(vec![seat(2), seat(2)], 1), Err(CHANGED));
        assert_eq!(clean((2..9).map(seat).collect(), 1), Err(TOO_MANY));
        let mut far = seat(2);
        far.key.host = Some("server".into());
        assert_eq!(clean(vec![far], 1), Err(FAR));
        assert_eq!(seat(2).handoff, Handoff::Automatic);
    }

    #[test]
    fn a_room_defaults_to_automatic_delivery_and_preserves_explicit_legacy_choices() {
        let mut saved = serde_json::json!({
            "lead": 1, "revision": 0, "goal": "Review", "paused": true,
            "members": [], "posts": []
        });
        let room: Room = serde_json::from_value(saved.clone()).unwrap();
        assert!(room.paused);
        assert_eq!(room.left, u32::MAX);
        saved["left"] = 0.into();
        let old: Room = serde_json::from_value(saved).unwrap();
        assert_eq!(old.left, 0);
        let mut seat = serde_json::json!({"key": Key::here(2)});
        let new: Seat = serde_json::from_value(seat.clone()).unwrap();
        assert_eq!(new.handoff, Handoff::Automatic);
        seat["handoff"] = "review".into();
        let old: Seat = serde_json::from_value(seat).unwrap();
        assert_eq!(old.handoff, Handoff::Review);
    }

    #[test]
    fn an_older_window_reads_a_newer_reason_as_a_careful_one() {
        let hold: Hold = serde_json::from_str("\"later\"").unwrap();
        assert_eq!(hold, Hold::Review);
        let why: Why = serde_json::from_str("\"later\"").unwrap();
        assert_eq!(why, Why::Silent);
        assert_eq!(words("  "), Err(EMPTY));
        assert_eq!(words(" Hello ").unwrap(), "Hello");
    }
}
