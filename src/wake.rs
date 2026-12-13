//! Which messages wake an agent.

use std::collections::HashSet;

use nostr::{Event, PublicKey};

/// Messages people write: chat (kind 9), rich chat (40002), and forum posts
/// (45001) and comments (45003).
pub const MESSAGE_KINDS: [u16; 4] = [9, 40002, 45001, 45003];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Mention,
    Dm,
}

impl Wake {
    pub fn as_str(self) -> &'static str {
        match self {
            Wake::Mention => "mention",
            Wake::Dm => "dm",
        }
    }
}

/// Whether `event` wakes the agent `me`.
///
/// `in_dm` says whether the event's channel is a DM the agent belongs to.
/// `fleet` holds every agent this bridge runs: in a DM, their messages wake
/// another agent only by mentioning it, so two agents in one DM do not wake
/// each other on every reply.
pub fn decide(
    event: &Event,
    me: &PublicKey,
    in_dm: bool,
    fleet: &HashSet<PublicKey>,
) -> Option<Wake> {
    if event.pubkey == *me || !MESSAGE_KINDS.contains(&event.kind.as_u16()) {
        return None;
    }
    if tag(event, "buzz:workflow") == Some("true") {
        return None;
    }
    let me_hex = me.to_hex();
    let mentioned = event
        .tags
        .iter()
        .map(|tag| tag.as_slice())
        .any(|t| t.len() >= 2 && t[0] == "p" && t[1] == me_hex);

    match (in_dm, mentioned) {
        (true, true) => Some(Wake::Dm),
        (true, false) if !fleet.contains(&event.pubkey) => Some(Wake::Dm),
        (false, true) => Some(Wake::Mention),
        _ => None,
    }
}

/// The channel (`h` tag) the event was posted in.
pub fn channel_id(event: &Event) -> Option<&str> {
    tag(event, "h")
}

/// The thread root of a reply, read with Buzz's own NIP-10 parser so the
/// bridge and the relay agree on what is a thread. `None` for a top-level message.
pub fn thread_root(event: &Event) -> Option<String> {
    buzz_core::nip10::parse_thread_markers(&event.tags)
        .resolve()
        .map(|(root, _parent)| root)
}

/// The first value of the event's first `name` tag.
pub fn tag<'a>(event: &'a Event, name: &str) -> Option<&'a str> {
    event
        .tags
        .iter()
        .map(|tag| tag.as_slice())
        .find(|t| t.len() >= 2 && t[0] == name)
        .map(|t| t[1].as_str())
}

#[cfg(test)]
mod tests {
    use nostr::{EventBuilder, Keys, Kind, Tag};

    use super::*;

    const CHANNEL: &str = "00000000-0000-4000-8000-000000000001";

    fn message(author: &Keys, kind: u16, extra: &[&[&str]]) -> Event {
        let mut tags = vec![Tag::parse(["h", CHANNEL]).unwrap()];
        tags.extend(extra.iter().map(|t| Tag::parse(t.iter().copied()).unwrap()));
        EventBuilder::new(Kind::Custom(kind), "hi")
            .tags(tags)
            .sign_with_keys(author)
            .unwrap()
    }

    #[test]
    fn a_mention_in_a_channel_wakes_the_agent() {
        let me = Keys::generate();
        let person = Keys::generate();
        let hex = me.public_key().to_hex();
        let event = message(&person, 9, &[&["p", &hex]]);

        assert_eq!(
            decide(&event, &me.public_key(), false, &HashSet::new()),
            Some(Wake::Mention)
        );
    }

    #[test]
    fn a_rich_message_mention_wakes_the_agent() {
        let me = Keys::generate();
        let hex = me.public_key().to_hex();
        let event = message(&Keys::generate(), 40002, &[&["p", &hex]]);

        assert_eq!(
            decide(&event, &me.public_key(), false, &HashSet::new()),
            Some(Wake::Mention)
        );
    }

    #[test]
    fn a_channel_message_without_the_mention_tag_does_not_wake() {
        let me = Keys::generate();
        let other = Keys::generate().public_key().to_hex();
        let event = message(&Keys::generate(), 9, &[&["p", &other]]);

        assert_eq!(
            decide(&event, &me.public_key(), false, &HashSet::new()),
            None
        );
    }

    #[test]
    fn an_agent_never_wakes_on_its_own_message() {
        let me = Keys::generate();
        let hex = me.public_key().to_hex();
        let event = message(&me, 9, &[&["p", &hex]]);

        assert_eq!(
            decide(&event, &me.public_key(), true, &HashSet::new()),
            None
        );
    }

    #[test]
    fn workflow_messages_do_not_wake() {
        let me = Keys::generate();
        let hex = me.public_key().to_hex();
        let event = message(
            &Keys::generate(),
            9,
            &[&["buzz:workflow", "true"], &["p", &hex]],
        );

        assert_eq!(
            decide(&event, &me.public_key(), false, &HashSet::new()),
            None
        );
    }

    #[test]
    fn any_message_from_a_person_in_a_dm_wakes_the_agent() {
        let me = Keys::generate();
        let event = message(&Keys::generate(), 9, &[]);

        assert_eq!(
            decide(&event, &me.public_key(), true, &HashSet::new()),
            Some(Wake::Dm)
        );
    }

    #[test]
    fn another_fleet_agent_in_a_dm_wakes_only_with_a_mention() {
        let me = Keys::generate();
        let scribe = Keys::generate();
        let fleet = HashSet::from([me.public_key(), scribe.public_key()]);
        let plain = message(&scribe, 9, &[]);
        let hex = me.public_key().to_hex();
        let mention = message(&scribe, 9, &[&["p", &hex]]);

        assert_eq!(decide(&plain, &me.public_key(), true, &fleet), None);
        assert_eq!(
            decide(&mention, &me.public_key(), true, &fleet),
            Some(Wake::Dm)
        );
    }

    #[test]
    fn reactions_and_other_kinds_do_not_wake() {
        let me = Keys::generate();
        let hex = me.public_key().to_hex();
        let event = message(&Keys::generate(), 7, &[&["p", &hex]]);

        assert_eq!(
            decide(&event, &me.public_key(), true, &HashSet::new()),
            None
        );
    }

    #[test]
    fn thread_root_matches_how_buzz_reads_threads() {
        let author = Keys::generate();
        let root = "a".repeat(64);
        let parent = "b".repeat(64);
        let nested = message(
            &author,
            9,
            &[&["e", &root, "", "root"], &["e", &parent, "", "reply"]],
        );
        let direct = message(&author, 9, &[&["e", &root, "", "reply"]]);
        let top = message(&author, 9, &[]);
        // Buzz treats both as top-level: a lone root marker anchors nothing,
        // and an id that is not 64 hex characters is not a thread link.
        let lone_root = message(&author, 9, &[&["e", &root, "", "root"]]);
        let bad_id = message(&author, 9, &[&["e", "note", "", "reply"]]);

        assert_eq!(thread_root(&nested).as_deref(), Some(root.as_str()));
        assert_eq!(thread_root(&direct).as_deref(), Some(root.as_str()));
        assert_eq!(thread_root(&top), None);
        assert_eq!(thread_root(&lone_root), None);
        assert_eq!(thread_root(&bad_id), None);
        assert_eq!(channel_id(&top), Some(CHANNEL));
    }
}
