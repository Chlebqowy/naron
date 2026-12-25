//! What a spoken phrase means where there is no screen to tap (the car, and voice replies to
//! notifications). Only a whole phrase counts, so a message that merely contains "stop" is
//! still a message.

use naron_proto::Backend;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Stops the turn (and the voice).
    Stop,
    /// Ends the conversation with the car until it is started again.
    End,
    NewChat,
    NextChat,
    PreviousChat,
    Agent(Backend),
    Status,
    Repeat,
    Approve,
    Deny,
    Help,
}

const PHRASES: &[(Command, &[&str])] = &[
    (Command::Stop, &["stop", "stop it", "cancel", "halt", "stop working", "cancel that"]),
    (Command::End, &["goodbye", "bye", "stop listening", "be quiet", "end", "exit", "that's all", "thats all"]),
    (Command::NewChat, &["new chat", "new session", "new conversation", "start a new chat", "start over"]),
    (Command::NextChat, &["next chat", "next session", "next conversation", "next"]),
    (Command::PreviousChat, &["previous chat", "previous session", "previous conversation", "last chat", "previous", "go back"]),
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

pub fn parse(said: &str) -> Option<Command> {
    let plain: String = said.chars().map(|c| if c == '’' { '\'' } else { c }).filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '\'')).collect();
    let plain = plain.to_lowercase();
    let mut words: Vec<&str> = plain.split_whitespace().collect();
    while words.first().is_some_and(|w| ["please", "ok", "okay", "hey", "naron"].contains(w)) {
        words.remove(0);
    }
    while words.last() == Some(&"please") {
        words.pop();
    }
    let phrase = words.join(" ");
    if let Some((command, _)) = PHRASES.iter().find(|(_, all)| all.contains(&phrase.as_str())) {
        return Some(*command);
    }
    let agent = ["switch to ", "change to ", "talk to ", "use "].iter().find_map(|verb| phrase.strip_prefix(verb))?;
    AGENTS.iter().find(|(_, names)| names.contains(&agent)).map(|(b, _)| Command::Agent(*b))
}

/// Said for [`Command::Help`].
pub const HELP: &str = "Say what you want done and I pass it on. You can also say: status, repeat, stop, approve, deny, new chat, next chat, previous chat, switch to Claude, or goodbye.";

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
}
