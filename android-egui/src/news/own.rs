//! What is new in Naron itself, announced like the agents' news: one card at a time over any
//! agent's empty chat, after that agent's own. A card goes away for good when it is used or closed,
//! and for everyone with the release in its `until`. Add a release's highlights here and drop the
//! ones that ran out. Acrux has the same in its `ui/news/own.rs`.

use super::News;
use crate::style::Icon;

struct Feature {
    id: &'static str,
    title: &'static str,
    body: &'static str,
    button: &'static str,
    /// The command the button runs.
    command: &'static str,
    icon: Icon,
    /// The bridge has to be there for it.
    bridge: bool,
    /// The first release (`A.B`) that doesn't announce it any more.
    until: (u32, u32),
}

/// Highlights, the most important first. Those of 3.4 stay through 3.5: 3.4 came out before these
/// cards.
const FEATURES: [Feature; 4] = [
    Feature {
        id: "naron:forge",
        title: "Issues and pull requests",
        body: "The Git tab shows them from GitHub and GitLab. Your agent can explain an issue, review a pull request line by line and fix what it finds.",
        button: "Show pull requests",
        command: "/prs",
        icon: Icon::Branch,
        bridge: true,
        until: (3, 6),
    },
    Feature {
        id: "naron:drive",
        title: "Go hands-free with drive mode",
        body: "Talk to your agent and hear its replies, also with the screen off. Say \"help\" for the spoken commands, and use /drive to start or stop it.",
        button: "Start drive mode",
        command: "/drive",
        icon: Icon::Speaker,
        bridge: true,
        until: (3, 6),
    },
    Feature {
        id: "naron:voice",
        title: "Dictate your messages",
        body: "With an empty box, the send button is a microphone. Your words appear as you speak. /speech has the language and more.",
        button: "Speech settings",
        command: "/speech",
        icon: Icon::Mic,
        bridge: false,
        until: (3, 6),
    },
    Feature {
        id: "naron:tasks",
        title: "Build & test without the agent",
        body: "Run your project's own build, run and test commands from here with /task.",
        button: "Show commands",
        command: "/task",
        icon: Icon::Wrench,
        bridge: true,
        until: (3, 6),
    },
];

fn release(version: &str) -> (u32, u32) {
    let mut parts = version.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// The cards Naron `version` has, with a bridge or without one.
pub(super) fn cards(version: &str, bridge: bool) -> impl Iterator<Item = News> {
    let now = release(version);
    FEATURES.iter().filter(move |f| now < f.until && (bridge || !f.bridge)).map(|f| News {
        id: f.id.into(),
        title: f.title.into(),
        body: f.body.into(),
        action: f.button.into(),
        ..Default::default()
    })
}

/// The icon and the command of one of these cards.
pub(super) fn find(id: &str) -> Option<(Icon, &'static str)> {
    FEATURES.iter().find(|f| f.id == id).map(|f| (f.icon, f.command))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_stop_with_the_release_after() {
        for version in ["3.5.0-pre2", "3.5.0", "3.5.2+1"] {
            assert_eq!(cards(version, true).next().map(|n| n.id).as_deref(), Some("naron:forge"), "{version}");
        }
        for version in ["3.6.0", "3.10.0", "4.0.0"] {
            assert_eq!(cards(version, true).count(), 0, "{version}");
        }
    }

    #[test]
    fn without_a_bridge_only_what_works_without_one() {
        assert_eq!(cards("3.5.0", false).map(|n| n.id).collect::<Vec<_>>(), ["naron:voice"]);
    }

    #[test]
    fn every_card_has_a_known_command() {
        for card in cards("3.5.0", true) {
            let (_, command) = find(&card.id).unwrap();
            assert!(crate::composer::SLASH_COMMANDS.iter().any(|c| c.name == command), "{command}");
        }
    }
}
