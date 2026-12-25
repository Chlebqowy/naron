//! The phone path: a resumable installer that shows one step at a time. The step is never stored:
//! it is worked out again from real checks (the app list, Android's permission, what Termux
//! reports, the bridge's own answers), so a task switch, the app being killed or a reboot lands on
//! the right step, and nothing is ever shown as done that isn't.
//!
//! Choose an agent, install Termux, allow access, configure Termux, install the bridge, install the
//! agent, sign in, ready.

mod probe;

use super::{Page, page_head};
use crate::chat_fold::show_fold_pill;
use crate::connection::AgentAvailability;
use crate::fx;
use crate::settings::SetupStep;
use crate::style::{Icon, Palette};
use crate::tos::{TosAction, TosSubject};
use crate::widgets::*;
use crate::{NaronApp, TERMUX_ALLOW_CMD, platform};
use egui::Ui;
use naron_proto::{Backend, request};
use probe::{Probe, Reply, SetupStatus};
use std::time::{Duration, Instant};

const FDROID: &str = "https://f-droid.org/packages/com.termux/";
const GITHUB: &str = "https://github.com/termux/termux-app/releases";
/// How often Termux and the bridge are asked while a step waits on them.
const POLL: Duration = Duration::from_secs(2);
/// An install that shows no sign of life for this long gets troubleshooting advice.
const SLOW: Duration = Duration::from_secs(600);
/// What the bridge, Python and Git need, and what the agent needs on top (the setup script checks too).
const NEEDED_MB: u64 = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stage {
    Agent,
    Termux,
    Access,
    Configure,
    Bridge,
    Install,
    SignIn,
    Ready,
}

impl Stage {
    const ALL: [Stage; 8] = [Stage::Agent, Stage::Termux, Stage::Access, Stage::Configure, Stage::Bridge, Stage::Install, Stage::SignIn, Stage::Ready];

    fn title(self) -> &'static str {
        match self {
            Stage::Agent => "Choose an agent",
            Stage::Termux => "Install Termux",
            Stage::Access => "Allow access",
            Stage::Configure => "Set up Termux",
            Stage::Bridge => "Install the bridge",
            Stage::Install => "Install the agent",
            Stage::SignIn => "Sign in",
            Stage::Ready => "Ready",
        }
    }
}

/// What is true right now, from real checks. Nothing here is a guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The agent being set up now; the last one once all are done.
    pub agent: Option<Backend>,
    /// Everything the user picked, in setup order.
    pub agents: Vec<Backend>,
    pub termux: bool,
    pub permission: bool,
    /// Termux's answer to the last probe: `None` until one came.
    pub reply: Option<Reply>,
    /// The bridge answers Naron.
    pub connected: bool,
    /// The agent is installed, as the bridge or Termux says; `None` if neither could be asked yet.
    pub installed: Option<bool>,
    pub signed_in: bool,
}

/// Where the installer is, from `facts` alone.
pub(crate) fn stage(f: &Facts) -> Stage {
    let probe = match &f.reply {
        Some(Reply::Ok(p)) => Some(p),
        _ => None,
    };
    if f.agent.is_none() {
        Stage::Agent
    } else if !f.termux {
        Stage::Termux
    } else if !f.permission {
        Stage::Access
    } else if !f.connected && probe.is_none() {
        // A bridge that already answers proves Termux accepts commands; otherwise Termux is asked.
        Stage::Configure
    } else if !f.connected {
        Stage::Bridge
    } else if f.installed != Some(true) {
        Stage::Install
    } else if !f.signed_in {
        Stage::SignIn
    } else {
        Stage::Ready
    }
}

pub(crate) struct PhoneSetup {
    query: u32,
    asked: Option<(u32, Instant)>,
    reply: Option<Reply>,
    probed_at: Option<Instant>,
    /// Naron sent the bridge to Termux at this time, so the wait is the bridge's.
    bootstrapped: Option<Instant>,
    connect_at: Option<Instant>,
    asked_permission: bool,
    install_sent: bool,
    /// Agents whose sign-in the user confirmed (the ones Naron cannot check itself).
    signed: Vec<Backend>,
    /// The agents ticked on the first step, before Continue.
    picked: Vec<Backend>,
    auth_reply: String,
    log_open: bool,
    help_open: bool,
    /// demo: facts shown instead of the real ones (`setup-phone-*`).
    demo: Option<Facts>,
}

impl PhoneSetup {
    pub fn new() -> Self {
        Self {
            query: 0,
            asked: None,
            reply: None,
            probed_at: None,
            bootstrapped: None,
            connect_at: None,
            asked_permission: false,
            install_sent: false,
            signed: Vec::new(),
            picked: Vec::new(),
            auth_reply: String::new(),
            log_open: false,
            help_open: false,
            demo: None,
        }
    }

    /// Whether the installer holds the connection: a bridge was asked for, and setup ends with it.
    pub(crate) fn busy(&self) -> bool {
        self.bootstrapped.is_some() || self.reply.is_some()
    }

    /// demo: `setup-phone-<stage>`, with the facts that stage follows from.
    pub(crate) fn demo_state(&mut self, state: &str) {
        let Some(name) = state.strip_prefix("setup-phone-") else { return };
        let mut f = Facts { agent: Some(Backend::Claude), agents: vec![Backend::Claude], termux: true, permission: true, reply: None, connected: false, installed: None, signed_in: false };
        let probe = |p: Probe| Some(Reply::Ok(p));
        let waiting = Probe { props: true, free_mb: Some(5200), ..Probe::default() };
        match name {
            "agent" => {
                f.agent = None;
                f.agents.clear();
            }
            "agent-picked" => {
                f.agent = None;
                f.agents.clear();
                self.picked = vec![Backend::Claude, Backend::Codex];
            }
            "install-many" => {
                f.agents = vec![Backend::Claude, Backend::Codex, Backend::Kimi];
                f.agent = Some(Backend::Codex);
                f.reply = probe(Probe { bridge: true, health: true, ..waiting });
                f.connected = true;
                f.installed = Some(false);
            }
            "termux" => f.termux = false,
            "access" => f.permission = false,
            "configure" => {}
            "bridge" => f.reply = probe(waiting),
            "installing" => {
                f.reply = probe(Probe {
                    alive: true,
                    status: Some(SetupStatus { stage: "packages".into(), state: "running".into(), error: String::new(), message: "Installing Node.js, Python and Git (a few minutes)".into() }),
                    ..waiting
                });
                self.bootstrapped = Some(Instant::now());
            }
            "failed" => {
                f.reply = probe(Probe {
                    status: Some(SetupStatus { stage: "packages".into(), state: "failed".into(), error: "network".into(), message: "Could not install the Termux packages. Check the internet connection and try again.".into() }),
                    ..waiting
                });
            }
            "storage" => f.reply = probe(Probe { free_mb: Some(310), ..waiting }),
            "install" => {
                f.reply = probe(Probe { bridge: true, health: true, ..waiting });
                f.connected = true;
                f.installed = Some(false);
            }
            "signin" => {
                f.reply = probe(Probe { bridge: true, health: true, ..waiting });
                f.connected = true;
                f.installed = Some(true);
            }
            "ready" => {
                f.reply = probe(Probe { bridge: true, health: true, ..waiting });
                f.connected = true;
                f.installed = Some(true);
                f.signed_in = true;
                f.agents = vec![Backend::Claude, Backend::Codex];
            }
            _ => {}
        }
        self.demo = Some(f);
    }

    fn view(&self) -> View {
        View {
            asked_permission: self.asked_permission,
            install_sent: self.install_sent,
            log_open: self.log_open,
            help_open: self.help_open,
            answered: self.reply.is_some(),
        }
    }

    fn polling(&self) -> bool {
        self.probed_at.is_none_or(|t| t.elapsed() >= POLL)
    }
}

/// What the page needs to know of [`PhoneSetup`] while it draws.
#[derive(Debug, Clone, Copy, Default)]
struct View {
    asked_permission: bool,
    install_sent: bool,
    log_open: bool,
    help_open: bool,
    answered: bool,
}

/// What the user asked for on this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Toggle(Backend),
    Continue,
    OpenUrl(&'static str),
    Recheck,
    Allow,
    AppSettings,
    CopyOpen,
    InstallBridge,
    OpenTermux,
    InstallAgent,
    SignIn,
    SignedIn,
    OpenChat,
    ToggleLog,
    ToggleHelp,
}

impl NaronApp {
    /// The step before the page's, in words: what is done, so far.
    pub(super) fn phone_page(&mut self, ui: &mut Ui, pal: &Palette, live: bool) {
        let ctx = ui.ctx().clone();
        self.refresh_phone(&ctx);
        self.poll_phone_auth();
        let facts = self.phone_facts();
        let now = stage(&facts);
        if facts.agent.is_some() && facts.agent != self.settings.setup_agent && self.onboarding.as_ref().is_some_and(|s| s.phone.demo.is_none()) {
            self.settings.setup_agent = facts.agent;
            self.mark_dirty();
        }
        self.keep_connection_for(now, &ctx);
        page_head(ui, pal, "Set up this phone", "Agents run in Termux, a free terminal app. Naron does the work; you only approve what Android asks.");

        let mut act = None;
        col(ui, 16.0, |ui| {
            super::motion::rail(ui, pal, now as usize, Stage::ALL.len());
            self.stage_list(ui, pal, &facts, now);
            self.stage_card(ui, pal, &ctx, &facts, now, live, &mut act);
        });
        if let Some(act) = act {
            self.phone_act(act, &ctx);
        }
        if let Some(setup) = self.onboarding.as_ref().map(|s| &s.phone) {
            // Waiting on Termux or the bridge: look again soon, without the user doing anything.
            if now != Stage::Ready && now != Stage::Agent && setup.demo.is_none() {
                ctx.request_repaint_after(Duration::from_millis(700));
            }
        }
    }

    /// Completed stages one line each, the current one named.
    fn stage_list(&self, ui: &mut Ui, pal: &Palette, facts: &Facts, now: Stage) {
        let agent = facts.agents.iter().map(|b| agent_name(*b)).collect::<Vec<_>>().join(", ");
        col(ui, 4.0, |ui| {
            for s in Stage::ALL {
                if s as u8 > now as u8 {
                    break;
                }
                let done = (s as u8) < now as u8;
                let colour = if done { pal.text_muted } else { pal.text };
                let text = match (s, done) {
                    (Stage::Agent, true) => format!("{}: {agent}", if facts.agents.len() > 1 { "Choose agents" } else { s.title() }),
                    (_, true) => s.title().to_owned(),
                    _ => format!("{} of {}: {}", s as u8 + 1, Stage::ALL.len(), s.title()),
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
                    if done {
                        crate::style::paint_icon(ui.painter(), Icon::Check, r.center(), 13.0, pal.success);
                    } else {
                        ui.painter().circle_filled(r.center(), 3.5, pal.agent[0]);
                    }
                    line(ui, ts(crate::fonts::Family::Sans, if done { crate::fonts::Weight::W400 } else { crate::fonts::Weight::W600 }, 13.0), &text, colour);
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_card(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context, facts: &Facts, now: Stage, live: bool, act: &mut Option<Act>) {
        let backend = facts.agent;
        let name = backend.map(agent_name).unwrap_or_default();
        let view = self.onboarding.as_ref().map(|s| s.phone.view()).unwrap_or_default();
        let probe = match &facts.reply {
            Some(Reply::Ok(p)) => Some(p.clone()),
            _ => None,
        };
        match now {
            Stage::Agent => {
                let picked = self.onboarding.as_ref().map(|s| s.phone.picked.clone()).unwrap_or_default();
                col(ui, 12.0, |ui| {
                    for (i, b) in [Backend::Agy, Backend::Claude, Backend::Codex, Backend::Kimi].into_iter().enumerate() {
                        // Antigravity has no Android x86_64 build.
                        if b == Backend::Agy && cfg!(target_arch = "x86_64") {
                            continue;
                        }
                        let (hues, text) = agent_blurb(b);
                        let on = picked.contains(&b);
                        if super::motion::reveal(ui, "agent", 1 + i, |ui| choice_card_toggle(ui, pal, hues, Icon::agent(b), agent_name(b), text, on)).clicked() {
                            *act = Some(Act::Toggle(b));
                        }
                    }
                    hint(ui, pal, "Pick one or more: they all work together on this phone, one after another. You can add others later in Settings.");
                    let n = picked.len();
                    let label = match n {
                        0 => "Pick at least one agent".to_owned(),
                        1 => "Continue with 1 agent".to_owned(),
                        n => format!("Continue with {n} agents"),
                    };
                    actions(ui, |ui| {
                        if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::ChevronRight), &label, n > 0).clicked() {
                            *act = Some(Act::Continue);
                        }
                    });
                });
            }
            Stage::Termux => {
                section_text(ui, pal, "Naron runs agents inside Termux. Install it from F-Droid or GitHub, not from Google Play: that version is outdated and can't be used. Naron notices when it is installed.");
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::External), "Get Termux from F-Droid", true).clicked() {
                        *act = Some(Act::OpenUrl(FDROID));
                    }
                    if btn(ui, pal, Kind::Secondary, Size::Md, Some(Icon::External), "From GitHub", true).clicked() {
                        *act = Some(Act::OpenUrl(GITHUB));
                    }
                });
                waiting(ui, pal, ctx, "Waiting for Termux to be installed…");
                if btn(ui, pal, Kind::Ghost, Size::Sm, Some(Icon::Refresh), "Check again", true).clicked() {
                    *act = Some(Act::Recheck);
                }
            }
            Stage::Access => {
                section_text(ui, pal, "Naron needs Android's permission to run commands in Termux. It uses it only to set up and start the bridge on this phone. It is asked once, here.");
                if view.asked_permission {
                    notice_box(ui, pal, pal.warning, Icon::Alert, "Android hasn't granted it yet. Tap Allow and accept, or open Naron's settings → Permissions and allow \"Run commands in Termux environment\".");
                }
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Shield), "Allow Termux access", true).clicked() {
                        *act = Some(Act::Allow);
                    }
                    if view.asked_permission && btn(ui, pal, Kind::Secondary, Size::Md, Some(Icon::Settings), "Open Android settings", true).clicked() {
                        *act = Some(Act::AppSettings);
                    }
                });
            }
            Stage::Configure => {
                section_text(ui, pal, "Termux has to accept commands from other apps. Naron can't change Termux's private settings, so you paste one command, once. Open Termux, wait until its first start has finished, long-press to paste, and press Enter.");
                let refused = match &facts.reply {
                    Some(Reply::Refused { err, message }) => Some((*err, message.clone())),
                    _ => None,
                };
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Copy), "Copy & open Termux", true).clicked() {
                        *act = Some(Act::CopyOpen);
                    }
                });
                hint(ui, pal, "The command is safe to run again.");
                waiting(ui, pal, ctx, "Waiting for Termux to answer…");
                if let Some((err, message)) = refused.filter(|_| view.answered) {
                    hint(ui, pal, "Termux hasn't accepted the command yet. If you pasted it, run it again after Termux has finished its first start.");
                    if err != 0 || !message.is_empty() {
                        hint(ui, pal, &format!("Termux said (code {err}): {}", if message.is_empty() { "no message" } else { &message }));
                    }
                }
            }
            Stage::Bridge => self.bridge_stage(ui, pal, ctx, probe.as_ref(), act),
            Stage::Install => {
                section_text(ui, pal, &format!("{name} is not installed yet. Naron installs it in Termux with its own installer; this takes a few minutes."));
                let running = self.settings_live.setup_running;
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Primary, Size::Md, None, &install_label(facts, name), !running && facts.connected).clicked() {
                        *act = Some(Act::InstallAgent);
                    }
                });
                if running {
                    waiting(ui, pal, ctx, &last_line(&self.settings_live.setup_logs, &format!("Installing {name}…")));
                } else if view.install_sent && !self.settings_live.setup_logs.is_empty() {
                    notice_box(ui, pal, pal.danger, Icon::Alert, &format!("{name} did not finish installing. Check the log below, then install again: it continues where it stopped."));
                }
                log_fold(ui, pal, view.log_open, act, &self.settings_live.setup_logs);
            }
            Stage::SignIn => self.signin_stage(ui, pal, ctx, facts, live, act),
            Stage::Ready => {
                let all = facts.agents.iter().map(|b| agent_name(*b)).collect::<Vec<_>>().join(", ");
                let text = if facts.agents.len() > 1 { format!("{all} are installed and signed in on this phone. Pick between them in the chat whenever you like.") } else { format!("{name} is installed and signed in on this phone.") };
                notice_box(ui, pal, pal.success, Icon::Check, &text);
                super::motion::burst(ui, ctx, pal);
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Chat), "Open the chat", true).clicked() {
                        *act = Some(Act::OpenChat);
                    }
                });
            }
        }
        if !matches!(now, Stage::Agent | Stage::Ready) {
            let open = view.help_open;
            if show_fold_pill(ui, open, Icon::Wrench, pal.text_muted, "Troubleshooting", &[], None) {
                *act = Some(Act::ToggleHelp);
            }
            if open {
                col(ui, 6.0, |ui| {
                    for line in troubleshooting(now) {
                        hint(ui, pal, line);
                    }
                });
            }
        }
    }

    fn bridge_stage(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context, probe: Option<&Probe>, act: &mut Option<Act>) {
        let sent = self.onboarding.as_ref().and_then(|s| s.phone.bootstrapped);
        let status = probe.and_then(|p| p.status.as_ref());
        let files = probe.is_some_and(|p| p.bridge);
        let running = probe.is_some_and(|p| p.alive && status.is_some_and(|s| s.state == "running"));
        let failed = status.filter(|s| s.state == "failed");
        let interrupted = probe.is_some_and(Probe::interrupted);
        let low = probe.and_then(|p| p.free_mb).filter(|mb| *mb < NEEDED_MB && !files);

        if let Some(mb) = low {
            notice_box(ui, pal, pal.warning, Icon::Alert, &format!("Only {mb} MB are free on this phone and the bridge needs about {NEEDED_MB} MB. Free some space (delete apps or files), then continue."));
        }
        if files && !running {
            // Installed: starting it is Naron's job.
            section_text(ui, pal, &format!("The {} bridge is installed and starting.", platform::app_name()));
            waiting(ui, pal, ctx, "Starting the bridge…");
        } else if running {
            let text = status.map(|s| s.message.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| "Installing…".into());
            section_text(ui, pal, &format!("Termux is installing the {} bridge. This takes a few minutes and continues even if you leave the app.", platform::app_name()));
            waiting(ui, pal, ctx, &text);
            actions(ui, |ui| {
                if btn(ui, pal, Kind::Secondary, Size::Sm, Some(Icon::External), "Watch it in Termux", true).clicked() {
                    *act = Some(Act::OpenTermux);
                }
            });
        } else {
            let text = if interrupted {
                "The install was interrupted before it finished. It is safe to start it again: it repairs what was cut short and continues."
            } else {
                "The app now installs its bridge in Termux: Node.js, Python, Git and its own files. A Termux window opens to show the progress; come back here when it says it finished."
            };
            section_text(ui, pal, text);
            if platform::is_testing() {
                section_text(ui, pal, crate::guide::TESTING_BRIDGE);
            }
            if let Some(f) = failed {
                // The script's message already says what to do about it.
                notice_box(ui, pal, pal.danger, Icon::Alert, &f.message);
            }
            let label = if failed.is_some() || interrupted || sent.is_some() { "Try again" } else if platform::is_testing() { "Install the Naron Testing bridge" } else { "Install the bridge" };
            actions(ui, |ui| {
                if btn(ui, pal, Kind::Primary, Size::Md, None, label, low.is_none()).clicked() {
                    *act = Some(Act::InstallBridge);
                }
                if btn(ui, pal, Kind::Ghost, Size::Md, Some(Icon::External), "Open Termux", true).clicked() {
                    *act = Some(Act::OpenTermux);
                }
            });
            if let Some(t) = sent.filter(|t| t.elapsed() > SLOW) {
                let _ = t;
                hint(ui, pal, "This is taking longer than usual. Open Termux to see where it is; a slow connection is the usual reason.");
            } else if sent.is_some() && failed.is_none() {
                waiting(ui, pal, ctx, "Waiting for the installer to report…");
            }
        }
    }

    fn signin_stage(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context, facts: &Facts, live: bool, act: &mut Option<Act>) {
        let b = facts.agent.unwrap_or(Backend::Claude);
        let name = agent_name(b);
        let auto = matches!(b, Backend::Claude | Backend::Codex);
        section_text(ui, pal, &format!("Sign in to {name} so it can answer. Naron opens the provider's own sign-in page; your password is never seen by Naron."));
        let running = self.settings_live.auth_running;
        actions(ui, |ui| {
            let label = if b == Backend::Kimi { "Open the sign-in terminal" } else { "Sign in" };
            if btn(ui, pal, Kind::Primary, Size::Md, None, label, !running && (facts.connected || self.settings.setup_agent.is_none())).clicked() {
                *act = Some(Act::SignIn);
            }
            if !auto && b != Backend::Kimi && btn(ui, pal, Kind::Secondary, Size::Md, Some(Icon::Check), "I've signed in", true).clicked() {
                *act = Some(Act::SignedIn);
            }
        });
        if !auto {
            hint(ui, pal, "Naron can't check this sign-in by itself. Tap \"I've signed in\" when the page says you are.");
        }
        let mut reply = std::mem::take(&mut self.onboarding.as_mut().map(|s| &mut s.phone.auth_reply).map(std::mem::take).unwrap_or_default());
        self.auth_box(ui, pal, ctx, live, &mut reply);
        if let Some(s) = self.onboarding.as_mut() {
            s.phone.auth_reply = reply;
        }
    }

    /// Runs the checks that are due: the app list and permission every frame (cheap), Termux and the
    /// bridge every couple of seconds, only while a step waits on them.
    fn refresh_phone(&mut self, _ctx: &egui::Context) {
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.phone) else { return };
        if setup.demo.is_some() {
            return;
        }
        if let Some((id, _)) = setup.asked
            && let Some(answer) = platform::take_termux_result(id)
        {
            setup.asked = None;
            setup.reply = Some(probe::parse(&answer));
        }
        // A probe that never came back (Termux killed, refused to start) is asked again.
        if setup.asked.is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(12)) {
            setup.asked = None;
        }
    }

    /// Every agent picked for setup (builds from before several could be picked saved just one).
    fn setup_agents(&self) -> Vec<Backend> {
        if self.settings.setup_agents.is_empty() { self.settings.setup_agent.into_iter().collect() } else { self.settings.setup_agents.clone() }
    }

    /// The facts as they are now. Starts the next probe when one is due.
    fn phone_facts(&mut self) -> Facts {
        if let Some(f) = self.onboarding.as_ref().and_then(|s| s.phone.demo.clone()) {
            return f;
        }
        let termux = platform::is_termux_installed();
        let permission = termux && self.termux_permission();
        let agents = self.setup_agents();
        let connected = self.conn.status() == crate::connection::Status::Connected && !self.conn.held();
        let installed_of = |app: &Self, b: Backend| -> Option<bool> {
            let info = app.settings_live.version_info.as_ref().and_then(|v| v.get("agents")).and_then(|a| a.get(b.as_str())).and_then(|i| i.get("installed")).and_then(|x| x.as_bool());
            if connected {
                let available = app.settings.target(crate::settings::PHONE_ID).is_some_and(|t| app.conn.agent_availability(t, b) == AgentAvailability::Available);
                Some(info.unwrap_or(false) || available)
            } else {
                match app.onboarding.as_ref().and_then(|s| s.phone.reply.as_ref()) {
                    Some(Reply::Ok(p)) => Some(p.agent(b)),
                    _ => None,
                }
            }
        };
        let signed_of = |app: &Self, b: Backend| -> bool {
            app.settings_live.auth_status.get(&b).copied().unwrap_or(false) && matches!(b, Backend::Claude | Backend::Codex)
                || app.onboarding.as_ref().is_some_and(|s| s.phone.signed.contains(&b))
        };
        // The first agent that is not installed and signed in yet is the one in hand; all done: the last.
        let agent = agents.iter().copied().find(|b| !(installed_of(self, *b) == Some(true) && signed_of(self, *b))).or(agents.last().copied());
        let installed = agent.and_then(|b| installed_of(self, b));
        let signed_in = agent.is_some_and(|b| signed_of(self, b));
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.phone) else {
            return Facts { agent, agents, termux, permission, reply: None, connected, installed, signed_in };
        };
        // Termux can be asked only when it is there, allowed, and no question is open.
        if termux && permission && setup.asked.is_none() && setup.polling() {
            setup.query = setup.query.wrapping_add(1);
            if platform::termux_query(setup.query, probe::SCRIPT) {
                setup.asked = Some((setup.query, Instant::now()));
            }
            setup.probed_at = Some(Instant::now());
        }
        let reply = if termux && permission { setup.reply.clone() } else { None };
        Facts { agent, agents, termux, permission, reply, connected, installed, signed_in }
    }

    /// Before the bridge step nothing connects or starts: the connection stays held, so there is no
    /// "connection lost" while Termux is still being set up. From there on, Naron connects by itself
    /// until the bridge answers.
    fn keep_connection_for(&mut self, now: Stage, ctx: &egui::Context) {
        let Some(setup) = self.onboarding.as_ref().map(|s| &s.phone) else { return };
        if setup.demo.is_some() {
            return;
        }
        if now < Stage::Bridge && !self.conn.held() {
            self.conn.hold();
            return;
        }
        if now < Stage::Bridge {
            return;
        }
        let files = matches!(&setup.reply, Some(Reply::Ok(p)) if p.bridge);
        let due = setup.connect_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(4));
        let installing = matches!(&setup.reply, Some(Reply::Ok(p)) if p.alive);
        if self.conn.status() != crate::connection::Status::Connected && files && !installing && due {
            let Some(target) = self.settings.target(crate::settings::PHONE_ID).cloned() else { return };
            self.settings.active_target = target.id.clone();
            self.settings.run_on_phone = true;
            self.conn.connect(&target, ctx);
            if let Some(s) = self.onboarding.as_mut() {
                s.phone.connect_at = Some(Instant::now());
            }
        }
    }

    fn phone_act(&mut self, act: Act, ctx: &egui::Context) {
        match act {
            Act::Toggle(b) => {
                if let Some(s) = self.onboarding.as_mut() {
                    match s.phone.picked.iter().position(|x| *x == b) {
                        Some(i) => {
                            s.phone.picked.remove(i);
                        }
                        None => s.phone.picked.push(b),
                    }
                }
            }
            Act::Continue => {
                let mut picked = self.onboarding.as_ref().map(|s| s.phone.picked.clone()).unwrap_or_default();
                // Kimi signs in inside its own terminal and ends setup there: it goes last.
                picked.sort_by_key(|b| *b == Backend::Kimi);
                if let Some(first) = picked.first().copied() {
                    self.settings.setup_agent = Some(first);
                    self.settings.setup_agents = picked;
                    self.settings.agent = first;
                    self.settings.active_target = crate::settings::PHONE_ID.into();
                    self.settings.run_on_phone = true;
                    self.mark_dirty();
                    self.save_now();
                }
            }
            Act::OpenUrl(url) => platform::open_url(ctx, url),
            Act::Recheck => self.termux_permission = None,
            Act::Allow => {
                if let Some(s) = self.onboarding.as_mut() {
                    s.phone.asked_permission = true;
                }
                if !platform::request_termux_permission(false) {
                    self.toast("Install Termux first, then try again");
                }
            }
            Act::AppSettings => {
                platform::open_app_settings();
            }
            Act::CopyOpen => {
                platform::copy_to_clipboard(ctx, TERMUX_ALLOW_CMD);
                if !platform::open_termux() {
                    self.toast("Termux is not installed yet");
                } else {
                    self.toast("Copied. Long-press in Termux to paste, then press Enter");
                }
            }
            Act::InstallBridge => {
                let ok = self.conn.bootstrap_termux();
                if ok {
                    if let Some(s) = self.onboarding.as_mut() {
                        s.phone.bootstrapped = Some(Instant::now());
                        s.phone.probed_at = None;
                    }
                    self.settings.active_target = crate::settings::PHONE_ID.into();
                } else {
                    self.toast("Could not start the installer. Check that Termux allows other apps (step 4).");
                }
            }
            Act::OpenTermux => {
                if !platform::open_termux() {
                    self.toast("Termux is not installed yet");
                }
            }
            Act::InstallAgent => {
                if let Some(b) = self.settings.setup_agent {
                    if let Some(s) = self.onboarding.as_mut() {
                        s.phone.install_sent = true;
                    }
                    self.request_tos(TosSubject::Cli(b), TosAction::InstallCli { backend: b, update: false });
                }
            }
            Act::SignIn => {
                if let Some(b) = self.settings.setup_agent {
                    if b == Backend::Kimi {
                        // Kimi signs in inside its own terminal: setup ends there.
                        self.finish_phone_setup(true, Backend::Kimi);
                    } else {
                        self.start_auth(b);
                    }
                }
            }
            Act::SignedIn => {
                if let Some(s) = self.onboarding.as_mut()
                    && let Some(b) = self.settings.setup_agent
                {
                    s.phone.signed.push(b);
                }
            }
            Act::OpenChat => {
                let first = self.setup_agents().first().copied().or(self.settings.setup_agent);
                if let Some(b) = first {
                    self.finish_phone_setup(false, b);
                }
            }
            Act::ToggleLog => {
                if let Some(s) = self.onboarding.as_mut() {
                    s.phone.log_open = !s.phone.log_open;
                }
            }
            Act::ToggleHelp => {
                if let Some(s) = self.onboarding.as_mut() {
                    s.phone.help_open = !s.phone.help_open;
                }
            }
        }
    }

    /// The agent is ready: a chat with it. `sign_in_first`: Kimi's terminal sign-in instead.
    fn finish_phone_setup(&mut self, sign_in_first: bool, backend: Backend) {
        self.onboarding = None;
        platform::hide_keyboard();
        self.conn.release();
        self.settings.setup_step = SetupStep::Done;
        self.settings.no_bridge = false;
        self.switch_backend(backend);
        if sign_in_first {
            self.active_tab = crate::ViewTab::Shell;
            self.show_agent_tui = true;
        } else {
            self.active_tab = crate::ViewTab::Chat;
            self.new_session_for(backend);
        }
        self.save_now();
    }

    /// Settings made while the installer was open: the connection check that polls the bridge.
    pub(crate) fn poll_phone_auth(&mut self) {
        if self.onboarding.as_ref().is_some_and(|s| s.page == Page::Phone) && self.conn.status() == crate::connection::Status::Connected {
            let due = self.onboarding.as_ref().is_some_and(|s| s.phone.polling());
            if due {
                self.conn.send(request::auth_status());
                if let Some(s) = self.onboarding.as_mut() {
                    s.phone.probed_at = Some(Instant::now());
                }
            }
        }
    }
}

fn log_fold(ui: &mut Ui, pal: &Palette, open: bool, act: &mut Option<Act>, log: &str) {
    if log.is_empty() {
        return;
    }
    if show_fold_pill(ui, open, Icon::File, pal.text_muted, "Log", &[], None) {
        *act = Some(Act::ToggleLog);
    }
    if open {
        pre(ui, pal, "setup-phone-log", log, 200.0, 11.0);
    }
}

fn agent_name(b: Backend) -> &'static str {
    match b {
        Backend::Claude => "Claude Code",
        Backend::Codex => "Codex",
        Backend::Agy => "Antigravity",
        Backend::Kimi => "Kimi Code",
        Backend::Local => "Local model",
    }
}

fn agent_blurb(b: Backend) -> ([egui::Color32; 2], &'static str) {
    let hues = crate::theme::agent_hues(crate::agent_of(b));
    match b {
        Backend::Claude => (hues, "Anthropic's coding agent. Sign in with a Claude subscription or Console account."),
        Backend::Codex => (hues, "OpenAI's coding agent. Sign in with ChatGPT or an API key."),
        Backend::Agy => (hues, "Google's Antigravity agent. Sign in with a Google account."),
        Backend::Kimi => (hues, "Moonshot's Kimi Code. Sign in with a Kimi membership."),
        Backend::Local => (hues, ""),
    }
}

fn troubleshooting(stage: Stage) -> &'static [&'static str] {
    match stage {
        Stage::Termux => &["Install Termux from F-Droid or GitHub. The Google Play version is outdated.", "If you already installed it, tap Check again. Some phones need Naron reopened after Termux is installed."],
        Stage::Access => &["The permission is called \"Run commands in Termux environment\". Android shows it only after Termux is installed.", "If you tapped Don't allow twice, Android stops asking: allow it in Naron's app settings."],
        Stage::Configure => &["Open Termux once and wait until it has finished its first start (a prompt like $ appears).", "Paste the command with a long-press and press Enter, then return to Naron.", "Termux from Google Play doesn't work; use the F-Droid or GitHub version."],
        Stage::Bridge => &["Needs internet and about 900 MB of free space.", "If it says it was interrupted, Try again repairs and continues it.", "If Termux closes or the phone sleeps, come back here and tap Try again.", "Set Termux's battery use to Unrestricted so Android doesn't stop it."],
        Stage::Install => &["Needs internet. The log shows what the installer did.", "Antigravity needs an arm64 phone. Try again continues a stopped install."],
        Stage::SignIn => &["Sign-in opens the provider's page in your browser. Come back to Naron when it says you are signed in.", "Some pages need the code they show pasted back into Naron."],
        Stage::Agent | Stage::Ready => &[],
    }
}

/// The last non-empty line of a log, for a one-line status.
fn last_line(log: &str, fallback: &str) -> String {
    log.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(120).collect()).unwrap_or_else(|| fallback.into())
}

fn section_text(ui: &mut Ui, pal: &Palette, text: &str) {
    para(ui, ts(crate::fonts::Family::Sans, crate::fonts::Weight::W400, 14.0), text, pal.text_secondary);
}

/// A spinner and one line: a step that waits on something real.
fn waiting(ui: &mut Ui, pal: &Palette, ctx: &egui::Context, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        fx::spinner(ui.painter(), r.center(), 16.0, pal.border_strong, pal.agent[0], fx::Fx::of(ctx));
        ctx.request_repaint();
        ui.add_space(8.0);
        hint(ui, pal, text);
    });
}

/// "Install Codex", or with several agents which one this is: "Install Codex (2 of 3)".
fn install_label(f: &Facts, name: &str) -> String {
    match f.agent.and_then(|a| f.agents.iter().position(|x| *x == a)) {
        Some(i) if f.agents.len() > 1 => format!("Install {name} ({} of {})", i + 1, f.agents.len()),
        _ => format!("Install {name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use probe::Probe;

    fn facts() -> Facts {
        Facts { agent: Some(Backend::Claude), agents: vec![Backend::Claude], termux: true, permission: true, reply: Some(Reply::Ok(Probe { props: true, ..Probe::default() })), connected: false, installed: None, signed_in: false }
    }

    #[test]
    fn the_stage_follows_from_the_facts_alone() {
        assert_eq!(stage(&Facts { agent: None, ..facts() }), Stage::Agent);
        assert_eq!(stage(&Facts { termux: false, ..facts() }), Stage::Termux);
        assert_eq!(stage(&Facts { permission: false, ..facts() }), Stage::Access);
        assert_eq!(stage(&Facts { reply: None, ..facts() }), Stage::Configure);
        assert_eq!(stage(&Facts { reply: Some(Reply::Refused { err: 2, message: String::new() }), ..facts() }), Stage::Configure);
        assert_eq!(stage(&facts()), Stage::Bridge);
        assert_eq!(stage(&Facts { connected: true, installed: Some(false), ..facts() }), Stage::Install);
        assert_eq!(stage(&Facts { connected: true, installed: Some(true), ..facts() }), Stage::SignIn);
        assert_eq!(stage(&Facts { connected: true, installed: Some(true), signed_in: true, ..facts() }), Stage::Ready);
    }

    #[test]
    fn satisfied_stages_are_skipped_after_any_restart() {
        // Everything is in place already (an earlier run, the bridge answering): straight to the end.
        let done = Facts { connected: true, installed: Some(true), signed_in: true, ..facts() };
        assert_eq!(stage(&done), Stage::Ready);
        // The bridge is not answering after a reboot: back to starting it, never to a fake "done".
        assert_eq!(stage(&Facts { connected: false, ..done }), Stage::Bridge);
        // An agent that can't be checked yet is not called installed.
        assert_eq!(stage(&Facts { connected: true, installed: None, ..facts() }), Stage::Install);
    }

    #[test]
    fn stages_are_in_install_order() {
        for pair in Stage::ALL.windows(2) {
            assert!((pair[0] as u8) < pair[1] as u8);
        }
        assert_eq!(last_line("a\n\n  b  \n", "x"), "b");
        assert_eq!(last_line("", "x"), "x");
    }
}
