//! What Termux can tell Naron without a bridge: one short background command, answered through
//! Termux's PendingIntent. Everything the phone installer shows as done was read from here or from
//! the running bridge, never assumed.

use crate::platform::TermuxAnswer;
use naron_proto::Backend;

/// Prints `key=value` lines. Safe to run at any time, also while a setup runs: it takes no lock.
/// `$NARON_HOME` (the launcher folder) and `$NARON_LOCAL_PORT` come from the shell the app starts it in.
pub(super) const SCRIPT: &str = r#"H="$HOME"; S="$NARON_HOME/setup-status.json"
export PATH="$PREFIX/bin:$H/.local/bin:$PATH"
has() { command -v "$1" >/dev/null 2>&1 && echo 1 || echo 0; }
echo "probe=1"
echo "props=$(grep -qE '^allow-external-apps *= *true' "$H/.termux/termux.properties" 2>/dev/null && echo 1 || echo 0)"
echo "node=$(has node)"
echo "bridge=$([ -f "$NARON_HOME/bridge/server.mjs" ] && [ -d "$NARON_HOME/bridge/node_modules/ws" ] && echo 1 || echo 0)"
echo "health=$(curl -fs --max-time 2 http://127.0.0.1:$NARON_LOCAL_PORT/health >/dev/null 2>&1 && echo 1 || echo 0)"
echo "free_mb=$(df -Pk "$PREFIX" 2>/dev/null | awk 'NR==2{print int($4/1024)}')"
for a in claude codex agy kimi; do echo "agent_$a=$(has $a)"; done
pid=$(sed -n 's/.*"pid":\([0-9]*\).*/\1/p' "$S" 2>/dev/null)
echo "alive=$([ -n "$pid" ] && kill -0 "$pid" 2>/dev/null && echo 1 || echo 0)"
echo "status=$(cat "$S" 2>/dev/null | tr -d '\n')""#;

/// `setup-status.json` in the launcher folder, as the setup scripts write it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SetupStatus {
    pub stage: String,
    /// `running`, `done` or `failed`.
    pub state: String,
    /// `network`, `storage`, `dependency` or `other`, for a failure.
    pub error: String,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Probe {
    /// Termux accepts commands from other apps (`allow-external-apps`).
    pub props: bool,
    pub node: bool,
    /// The bridge's files and dependencies are in place.
    pub bridge: bool,
    /// The bridge answers on this phone.
    pub health: bool,
    pub free_mb: Option<u64>,
    /// claude, codex, agy, kimi.
    pub agents: [bool; 4],
    /// A setup process is still running (the status file's pid is alive).
    pub alive: bool,
    pub status: Option<SetupStatus>,
}

/// What a probe came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reply {
    Ok(Probe),
    /// Termux didn't run it: `allow-external-apps` is off, or Termux refused or failed.
    Refused { err: i32, message: String },
}

impl Probe {
    pub fn agent(&self, backend: Backend) -> bool {
        match backend {
            Backend::Claude => self.agents[0],
            Backend::Codex => self.agents[1],
            Backend::Agy => self.agents[2],
            Backend::Kimi => self.agents[3],
            Backend::Local => false,
        }
    }

    /// A setup that was running when the phone slept, Termux was killed or the app was closed: it is
    /// said to be running, but nothing is.
    pub fn interrupted(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.state == "running") && !self.alive
    }
}

pub(crate) fn parse(answer: &TermuxAnswer) -> Reply {
    // Termux reports "no error" as Activity.RESULT_OK (-1), so only a positive code is an error.
    if answer.err > 0 || !answer.stdout.contains("probe=1") {
        let message = if answer.errmsg.is_empty() { answer.stderr.trim().to_owned() } else { answer.errmsg.clone() };
        return Reply::Refused { err: answer.err, message };
    }
    let mut probe = Probe::default();
    for line in answer.stdout.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let on = value.trim() == "1";
        match key {
            "props" => probe.props = on,
            "node" => probe.node = on,
            "bridge" => probe.bridge = on,
            "health" => probe.health = on,
            "free_mb" => probe.free_mb = value.trim().parse().ok(),
            "agent_claude" => probe.agents[0] = on,
            "agent_codex" => probe.agents[1] = on,
            "agent_agy" => probe.agents[2] = on,
            "agent_kimi" => probe.agents[3] = on,
            "alive" => probe.alive = on,
            "status" => probe.status = status(value),
            _ => {}
        }
    }
    Reply::Ok(probe)
}

fn status(json: &str) -> Option<SetupStatus> {
    let v: serde_json::Value = serde_json::from_str(json.trim()).ok()?;
    let text = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_owned();
    Some(SetupStatus { stage: text("stage"), state: text("state"), error: text("error"), message: text("message") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(stdout: &str) -> TermuxAnswer {
        TermuxAnswer { exit: 0, err: 0, stdout: stdout.into(), ..Default::default() }
    }

    #[test]
    fn a_probe_is_read_line_by_line() {
        let out = "probe=1\nprops=1\nnode=1\nbridge=0\nhealth=0\nfree_mb=4200\nagent_claude=1\nagent_codex=0\nagent_agy=0\nagent_kimi=0\nalive=1\n\
                   status={\"v\":1,\"stage\":\"packages\",\"state\":\"running\",\"error\":\"\",\"message\":\"Installing Node.js\",\"pid\":12,\"updated\":5}\n";
        let Reply::Ok(p) = parse(&answer(out)) else { panic!("{out}") };
        assert!(p.props && p.node && !p.bridge && !p.health && p.alive);
        assert_eq!(p.free_mb, Some(4200));
        assert!(p.agent(Backend::Claude) && !p.agent(Backend::Codex) && !p.agent(Backend::Local));
        let s = p.status.unwrap();
        assert_eq!((s.stage.as_str(), s.state.as_str(), s.message.as_str()), ("packages", "running", "Installing Node.js"));
    }

    #[test]
    fn a_running_status_without_a_process_is_an_interruption() {
        let running = "probe=1\nalive=0\nstatus={\"state\":\"running\",\"stage\":\"bridge\"}\n";
        let Reply::Ok(p) = parse(&answer(running)) else { panic!() };
        assert!(p.interrupted());
        let done = "probe=1\nalive=0\nstatus={\"state\":\"done\"}\n";
        let Reply::Ok(p) = parse(&answer(done)) else { panic!() };
        assert!(!p.interrupted());
        let none = "probe=1\nalive=0\nstatus=\n";
        let Reply::Ok(p) = parse(&answer(none)) else { panic!() };
        assert!(p.status.is_none() && !p.interrupted());
    }

    #[test]
    fn termux_refusing_the_command_is_not_a_probe() {
        let ok_minus_one = TermuxAnswer { err: -1, stdout: "probe=1\nprops=1\n".into(), ..Default::default() };
        assert!(matches!(parse(&ok_minus_one), Reply::Ok(_)));
        let refused = TermuxAnswer { err: 2, errmsg: "RUN_COMMAND is not allowed".into(), ..Default::default() };
        assert!(matches!(parse(&refused), Reply::Refused { err: 2, .. }));
        // No output from the script means it didn't run, whatever the codes say.
        assert!(matches!(parse(&answer("")), Reply::Refused { .. }));
    }

    #[test]
    fn the_script_only_reads() {
        for write in [" > ", ">>", "rm ", "mkdir", "pkg ", "npm ", "flock"] {
            let hits: Vec<_> = SCRIPT.lines().filter(|l| l.contains(write) && !l.contains("/dev/null") && !l.contains("< ")).collect();
            assert!(hits.is_empty(), "{write}: {hits:?}");
        }
    }
}
