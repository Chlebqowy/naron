//! What a spoken phrase means where there is no screen to tap (the car, and voice replies to
//! notifications). Only a whole phrase counts, so a message that merely contains "stop" is
//! still a message.

use naron_proto::Backend;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Stops the turn (and the voice).
    Stop,
    /// Ends the conversation with the car until it is started again.
    End,
    /// With an agent, or the one there is.
    NewChat(Option<Backend>),
    NextChat,
    PreviousChat,
    Agent(Backend),
    /// Asks which agents there are.
    Agents,
    /// The model by its spoken name; empty asks which there are.
    Model(String),
    /// One of the effort levels, `higher`, `lower`, or empty to ask.
    Effort(String),
    Status,
    Repeat,
    Approve,
    Deny,
    Help,
}

const PHRASES: &[(Command, &[&str])] = &[
    (Command::Stop, &["stop", "stop it", "cancel", "halt", "stop working", "cancel that"]),
    (Command::End, &["goodbye", "bye", "stop listening", "be quiet", "end", "exit", "that's all", "thats all"]),
    (Command::NewChat(None), &["new chat", "new session", "new conversation", "start a new chat", "start a new session", "start over"]),
    (Command::NextChat, &["next chat", "next session", "next conversation", "next"]),
    (Command::PreviousChat, &["previous chat", "previous session", "previous conversation", "last chat", "previous", "go back"]),
    (Command::Agents, &["agent", "provider", "change agent", "change the agent", "switch agent", "change provider", "change the provider", "switch provider", "which agents are there"]),
    (Command::Status, &["status", "what's happening", "whats happening", "what are you doing", "are you done", "is it done"]),
    (Command::Repeat, &["repeat", "repeat that", "say that again", "say it again", "again", "read the last reply", "what did you say"]),
    (Command::Approve, &["approve", "approve it", "allow", "allow it", "yes approve", "yes allow it"]),
    (Command::Deny, &["deny", "deny it", "reject", "reject it", "don't allow it", "dont allow it", "no deny"]),
    (Command::Help, &["help", "commands", "what can i say", "voice commands"]),
];

const AGENTS: &[(Backend, &[&str])] = &[
    (Backend::Claude, &["claude", "claude code", "cloud", "cloud code"]),
    (Backend::Codex, &["codex", "code x", "codecs"]),
    (Backend::Agy, &["antigravity", "anti gravity", "agy", "gemini"]),
    (Backend::Kimi, &["kimi", "kimmy", "kimi code"]),
    (Backend::Local, &["local", "the local model"]),
];

/// The words of a phrase without politeness, in lower case.
fn plain(said: &str) -> String {
    let plain: String = said.chars().map(|c| if c == '’' { '\'' } else { c }).filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'' | '.' | '-')).collect();
    let plain = plain.to_lowercase().replace('-', " ");
    let mut words: Vec<&str> = plain.split_whitespace().map(|w| w.trim_matches('.')).filter(|w| !w.is_empty()).collect();
    while words.first().is_some_and(|w| ["please", "ok", "okay", "hey", "naron"].contains(w)) {
        words.remove(0);
    }
    while words.last() == Some(&"please") {
        words.pop();
    }
    words.join(" ")
}

pub fn parse(said: &str) -> Option<Command> {
    let phrase = plain(said);
    if let Some((command, _)) = PHRASES.iter().find(|(_, all)| all.contains(&phrase.as_str())) {
        return Some(command.clone());
    }
    if let Some(agent) = new_chat(&phrase).and_then(agent) {
        return Some(Command::NewChat(Some(agent)));
    }
    if let Some(agent) = ["agent", "provider"].iter().find_map(|what| setting(&phrase, what)).and_then(agent) {
        return Some(Command::Agent(agent));
    }
    if let Some(name) = setting(&phrase, "model") {
        return Some(Command::Model(name.to_owned()));
    }
    if let Some(level) = setting(&phrase, "effort").or_else(|| phrase.strip_suffix(" effort")).and_then(effort) {
        return Some(Command::Effort(level.to_owned()));
    }
    agent(switch(&phrase)?).map(Command::Agent)
}

fn agent(said: &str) -> Option<Backend> {
    AGENTS.iter().find(|(_, names)| names.contains(&said)).map(|(b, _)| *b)
}

/// The agent's name in "new Codex session", "start a new chat with Codex" and the like.
fn new_chat(phrase: &str) -> Option<&str> {
    const CHATS: [&str; 3] = ["chat", "session", "conversation"];
    let phrase = ["start ", "open ", "create ", "make "].iter().find_map(|verb| phrase.strip_prefix(verb)).unwrap_or(phrase);
    let rest = phrase.strip_prefix("a ").unwrap_or(phrase).strip_prefix("new ")?;
    CHATS.iter().find_map(|chat| {
        let with = rest.strip_prefix(chat).and_then(|r| [" with ", " in ", " on "].iter().find_map(|w| r.strip_prefix(w)));
        with.or_else(|| rest.strip_suffix(chat)?.strip_suffix(' '))
    })
}

/// "Model X", "change the model to X" and the like: X, or nothing for "change the model".
fn setting<'a>(phrase: &'a str, what: &str) -> Option<&'a str> {
    let verbs = ["set", "change", "switch", "use", "choose", "pick"];
    let (first, rest) = phrase.split_once(' ').unwrap_or((phrase, ""));
    let asked = verbs.contains(&first);
    let rest = if asked { rest.strip_prefix("the ").unwrap_or(rest) } else { phrase };
    let value = rest.strip_prefix(what).filter(|v| v.is_empty() || v.starts_with(' '))?.trim_start();
    let (to, value) = value.strip_prefix("to").filter(|v| v.is_empty() || v.starts_with(' ')).map_or((false, value), |v| (true, v.trim_start()));
    // "Model the data as a tree" is a message.
    let sentence = value.split(' ').count() > 5 || !to && value.split(' ').any(|w| ["the", "a", "an", "to", "in", "as", "for", "with", "and"].contains(&w));
    (!sentence).then_some(value)
}

/// The level that was meant, as the bridge calls it.
fn effort(said: &str) -> Option<&'static str> {
    Some(match said {
        "" => "",
        "minimal" | "minimum" => "minimal",
        "low" | "the lowest" | "lowest" => "low",
        "medium" | "normal" | "mid" => "medium",
        "high" => "high",
        "xhigh" | "x high" | "extra high" | "very high" => "xhigh",
        "max" | "maximum" | "maximal" | "the highest" | "highest" => "max",
        "higher" | "up" | "more" => "higher",
        "lower" | "down" | "less" => "lower",
        _ => return None,
    })
}

fn switch(phrase: &str) -> Option<&str> {
    ["switch to ", "change to ", "talk to ", "use "].iter().find_map(|verb| phrase.strip_prefix(verb))
}

/// What "switch to X" names, which may be a model.
pub fn switch_target(said: &str) -> Option<String> {
    switch(&plain(said)).map(str::to_owned)
}

/// The option `said` names: every word of it is in the option's name or id. The first (newest) wins,
/// unless one is called exactly that.
pub fn find_model<'a>(said: &str, options: impl Iterator<Item = (&'a str, &'a str)>) -> Option<&'a str> {
    let split = |text: &str| -> Vec<String> {
        let numbers = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
        let spaced = text.to_lowercase().replace(" point ", " ");
        spaced
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| numbers.iter().position(|n| *n == w).map_or_else(|| w.to_owned(), |n| n.to_string()))
            .collect()
    };
    let words = split(said);
    if words.is_empty() {
        return None;
    }
    let mut found = None;
    for (id, name) in options {
        let named = split(name);
        if named == words {
            return Some(id);
        }
        let ids = split(id);
        if found.is_none() && words.iter().all(|w| named.contains(w) || ids.contains(w)) {
            found = Some(id);
        }
    }
    found
}

/// Said for [`Command::Help`].
pub const HELP: &str = "Say what you want done and I pass it on. You can also say: status, repeat, stop, approve, deny, new chat, new Codex session, next chat, previous chat, switch to Claude, change the model, effort high, or goodbye.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_phrases_are_commands_and_sentences_are_not() {
        assert_eq!(parse("Okay, stop it please."), Some(Command::Stop));
        assert_eq!(parse("What’s happening?"), Some(Command::Status));
        assert_eq!(parse("Switch to cloud code"), Some(Command::Agent(Backend::Claude)));
        for message in ["stop the server and run the tests", "approve the pull request", "use tabs", "no", "yes", ""] {
            assert_eq!(parse(message), None, "{message}");
        }
    }

    #[test]
    fn model_and_effort_are_set_by_voice() {
        for said in ["Change the model to Opus.", "model opus", "Set model to opus please", "use model Opus"] {
            assert_eq!(parse(said), Some(Command::Model("opus".into())), "{said}");
        }
        assert_eq!(parse("Change the model"), Some(Command::Model(String::new())));
        for said in ["Effort high", "set the effort to high", "High effort.", "change effort to high"] {
            assert_eq!(parse(said), Some(Command::Effort("high".into())), "{said}");
        }
        assert_eq!(parse("effort extra high"), Some(Command::Effort("xhigh".into())));
        assert_eq!(parse("higher effort"), Some(Command::Effort("higher".into())));
        for message in ["model the data as a tree in Rust", "change the model class to a struct", "put more effort into the tests", "effort estimates are missing"] {
            assert_eq!(parse(message), None, "{message}");
        }
    }

    #[test]
    fn chats_and_agents_are_chosen_by_voice() {
        for said in ["New Codex session.", "start a new chat with codex", "create a new session with Codex please", "new conversation in code x"] {
            assert_eq!(parse(said), Some(Command::NewChat(Some(Backend::Codex))), "{said}");
        }
        assert_eq!(parse("Start a new session"), Some(Command::NewChat(None)));
        for said in ["change the provider to Kimi", "provider kimi", "set agent to Kimi", "switch to kimi"] {
            assert_eq!(parse(said), Some(Command::Agent(Backend::Kimi)), "{said}");
        }
        assert_eq!(parse("change the provider"), Some(Command::Agents));
        for message in ["new session class in the auth module", "create a new chat component", "change the provider class to a trait"] {
            assert_eq!(parse(message), None, "{message}");
        }
    }

    #[test]
    fn a_spoken_model_name_finds_the_option() {
        let options = || [("claude-opus-5-6", "Opus 5.6"), ("claude-opus-5-5", "Opus 5.5"), ("claude-sonnet-5-6", "Sonnet 5.6")].into_iter();
        assert_eq!(find_model("opus", options()), Some("claude-opus-5-6"));
        assert_eq!(find_model("Opus five point five", options()), Some("claude-opus-5-5"));
        assert_eq!(find_model("claude sonnet", options()), Some("claude-sonnet-5-6"));
        assert_eq!(find_model("tabs", options()), None);
    }
}
