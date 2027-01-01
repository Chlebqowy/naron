//! What is new in Naron itself, announced like the agents' news: one card at a time over any
//! agent's empty chat, after that agent's own. A card goes away for good when it is used or closed,
//! or when its A.B release ends. From 3.6 onward, pick at most one feature per release.
//! Choose the most important feature people might miss or need help using. Explain where
//! to find it and how to start. Skip the announcement if nothing needs explaining.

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
    /// The A.B release that announces this feature.
    release: (u32, u32),
}

/// Highlights, the most important first. Those of 3.4 stay through 3.5: 3.4 came out before these
/// cards.
const FEATURES: &[Feature] = &[
    Feature {
        id: "naron:forge",
        title: "Issues and pull requests",
        body: "The Git tab shows them from GitHub and GitLab. Your agent can explain an issue, review a pull request line by line and fix what it finds.",
        button: "Show pull requests",
        command: "/prs",
        icon: Icon::Branch,
        bridge: true,
        release: (3, 5),
    },
    Feature {
        id: "naron:drive",
        title: "Go hands-free with drive mode",
        body: "Talk to your agent and hear its replies, also with the screen off. Say \"help\" for the spoken commands, and use /drive to start or stop it.",
        button: "Start drive mode",
        command: "/drive",
        icon: Icon::Speaker,
        bridge: true,
        release: (3, 5),
    },
    Feature {
        id: "naron:voice",
        title: "Dictate your messages",
        body: "With an empty box, the send button is a microphone. Your words appear as you speak. /speech has the language and more.",
        button: "Speech settings",
        command: "/speech",
        icon: Icon::Mic,
        bridge: false,
        release: (3, 5),
    },
    Feature {
        id: "naron:tasks",
        title: "Build & test without the agent",
        body: "Run your project's own build, run and test commands from here with /task.",
        button: "Show commands",
        command: "/task",
        icon: Icon::Wrench,
        bridge: true,
        release: (3, 5),
    },
    Feature {
        id: "naron:folder-tasks",
        title: "Build and test from chat",
        body: "Type /tasks to see commands for this chat’s folder. In Shell, the Tasks button follows you when you change directories.",
        button: "Show commands",
        command: "/tasks",
        icon: Icon::Wrench,
        bridge: true,
        release: (3, 6),
    },
];

fn release(version: &str) -> (u32, u32) {
    let mut parts = version.split('.').map(|p| p.parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

fn highlights<'a>(features: &'a [Feature], version: &str, bridge: bool) -> impl Iterator<Item = &'a Feature> {
    let now = release(version);
    // Pick before checking connectivity or dismissal so neither can reveal a runner-up.
    let limit = if now >= (3, 6) { 1 } else { usize::MAX };
    features.iter().filter(move |f| f.release == now).take(limit).filter(move |f| bridge || !f.bridge)
}

/// The cards Naron `version` has, with a bridge or without one.
pub(super) fn cards(version: &str, bridge: bool) -> impl Iterator<Item = News> {
    highlights(FEATURES, version, bridge).map(|f| News {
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
    fn legacy_queue_stays_in_3_5() {
        for version in ["3.5.0-pre2", "3.5.0", "3.5.2+1"] {
            assert_eq!(cards(version, true).map(|n| n.id).collect::<Vec<_>>(),
                ["naron:forge", "naron:drive", "naron:voice", "naron:tasks"]);
        }
    }

    #[test]
    fn one_highlight_even_after_dismissal_or_disconnect() {
        for version in ["3.6.0-pre", "3.6.0", "3.6.2+1", "3.10.0", "4.0.0"] {
            let release = release(version);
            let candidates = [
                Feature { release, ..FEATURES[0] },
                Feature { release, ..FEATURES[2] },
            ];
            assert_eq!(highlights(&candidates, version, true).next().unwrap().id, "naron:forge");
            assert!(highlights(&candidates, version, true).all(|f| f.id == "naron:forge"));
            assert!(highlights(&candidates, version, false).next().is_none());
        }
    }

    #[test]
    fn without_a_bridge_only_what_works_without_one() {
        assert_eq!(cards("3.5.0", false).map(|n| n.id).collect::<Vec<_>>(), ["naron:voice"]);
    }

    #[test]
    fn every_card_has_a_known_command() {
        for card in FEATURES {
            let (_, command) = find(card.id).unwrap();
            assert!(crate::composer::SLASH_COMMANDS.iter().any(|c| c.name == command), "{command}");
        }
    }
}
