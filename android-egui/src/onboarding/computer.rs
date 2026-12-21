//! The computer path: scan the QR code Acrux or the Naron bridge shows, check the code both
//! devices display, and connect. A pasted link and a manual address with a token are the
//! alternatives. Pairing itself is `pairing.rs`; nothing is saved before both sides confirmed.

use super::page_head;
use crate::chat_fold::show_fold_pill;
use crate::pairing::PairingRequest;
use crate::settings::{self, Pairing, Settings, TargetKind};
use crate::style::{Icon, Palette};
use crate::text_field::FieldKind;
use crate::widgets::*;
use crate::{NaronApp, fx, platform};
use crate::fonts::{Family, TextStyle, Weight};
use crate::theme;
use egui::Ui;

/// Where the page is. Only [`Stage::Start`] takes input.
pub(crate) enum Stage {
    Start,
    /// The camera is open in the scanner activity.
    Scanning,
    /// The host answered: both devices show a code to compare.
    Pairing(Box<PairingRequest>),
    /// Paired or typed in: connecting and finding agents.
    Connecting,
}

/// What went wrong, and the one thing to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    pub text: String,
    pub details: String,
    /// Offer Android's page for Naron: the camera was refused for good.
    pub settings: bool,
}

impl Problem {
    fn new(text: &str, details: &str) -> Self {
        Self { text: text.into(), details: details.into(), settings: false }
    }
}

pub(crate) struct ComputerSetup {
    pub stage: Stage,
    paste: String,
    advanced: bool,
    url: String,
    token: String,
    problem: Option<Problem>,
    details_open: bool,
    help_open: bool,
    /// The scanner's text, taken up by the next frame.
    scanned: Option<String>,
    copied: bool,
}

impl ComputerSetup {
    pub fn new() -> Self {
        Self {
            stage: Stage::Start,
            paste: String::new(),
            advanced: false,
            url: String::new(),
            token: String::new(),
            problem: None,
            details_open: false,
            help_open: false,
            scanned: None,
            copied: false,
        }
    }

    /// demo: the page in `state` (`setup-computer-*`), without a network (`demo.rs`).
    pub(crate) fn demo_state(&mut self, state: &str) {
        match state {
            "setup-computer-scanning" => self.stage = Stage::Scanning,
            "setup-computer-connecting" => self.stage = Stage::Connecting,
            "setup-computer-denied" => self.problem = Some(explain_scan("blocked")),
            "setup-computer-invalid" => self.problem = Some(explain_pairing("")),
            "setup-computer-unreachable" => self.problem = Some(explain_pairing("The host did not respond.")),
            "setup-computer-advanced" => self.advanced = true,
            "setup-computer-help" => self.help_open = true,
            _ => {}
        }
    }

    /// Whether the page has the connection in hand: setup must not end under it.
    pub(crate) fn busy(&self) -> bool {
        matches!(self.stage, Stage::Connecting)
    }

    /// The explanation on show, for tests.
    #[cfg(test)]
    pub(super) fn problem_text(&self) -> Option<&str> {
        self.problem.as_ref().map(|p| p.text.as_str())
    }

    fn fail(&mut self, problem: Problem) {
        self.stage = Stage::Start;
        self.details_open = false;
        self.problem = Some(problem);
    }
}

/// An invitation link with an address, an invite and the certificate to pin.
fn invitation(text: &str) -> Result<Pairing, Problem> {
    match settings::parse_pairing(text) {
        Some(p) if p.url.is_some() && p.invite.is_some() && p.fingerprint.is_some() => Ok(p),
        // The older form, with the access token inside.
        Some(p) if p.url.is_some() && p.token.as_deref().is_some_and(|t| !t.is_empty()) => Err(Problem::new(
            "This is an older link with the access token inside. Open Advanced below: the address and token are filled in, check them and connect.",
            "",
        )),
        _ => Err(explain_pairing("")),
    }
}

/// What a scanner failure means for the user.
pub(crate) fn explain_scan(error: &str) -> Problem {
    match error {
        "denied" => Problem::new("Naron needs the camera only to read the QR code. Allow it and scan again, or paste the pairing link instead.", ""),
        "blocked" => Problem {
            text: "The camera is turned off for Naron. Allow it in Android's settings, or paste the pairing link instead.".into(),
            details: String::new(),
            settings: true,
        },
        "no_camera" => Problem::new("This device has no camera. Paste the pairing link instead.", ""),
        "cancelled" => Problem::new("", ""),
        _ => Problem::new("The camera could not start. Close other apps that use it and try again, or paste the pairing link.", ""),
    }
}

/// What a pairing failure means for the user, from the message the host or `naron-proto` gave.
pub(crate) fn explain_pairing(error: &str) -> Problem {
    let lower = error.to_ascii_lowercase();
    let text = if error.is_empty() || lower.contains("invalid pairing") || lower.contains("missing a valid") || lower.contains("point directly") {
        "That isn't a Naron pairing code. Scan the QR code from Acrux or the Naron bridge, or paste the whole link, which starts with orbit://pair."
    } else if lower.contains("expired") || lower.contains("no longer") || lower.contains("401") || lower.contains("unauthorized") {
        // The host refuses an invitation it has used or replaced as plainly as an old one.
        "This code ran out of time or was already used. Ask your computer for a new one and scan that."
    } else if lower.contains("declined") || lower.contains("another device") {
        "Your computer did not approve this phone. Make sure you answer the question on the computer, then scan a new code."
    } else if lower.contains("did not respond") || lower.contains("could not open") || lower.contains("closed the pairing") {
        "Couldn't reach your computer. Check that Acrux or the bridge is running, that both devices are on the same Wi-Fi (or the same private network), and that a firewall isn't blocking it. Then scan the code again."
    } else {
        "Pairing failed. Scan a fresh code from your computer and try again."
    };
    Problem::new(text, error)
}

impl NaronApp {
    pub(super) fn computer_page(&mut self, ui: &mut Ui, pal: &Palette, live: bool) {
        page_head(
            ui,
            pal,
            "Connect to your computer",
            "Your agents keep running on your computer; this phone controls them. It takes about a minute.",
        );
        let ctx = ui.ctx().clone();
        self.poll_scan();
        self.poll_pairing(&ctx);
        self.watch_connection();
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };

        match &mut setup.stage {
            Stage::Scanning => {
                waiting(ui, pal, &ctx, "Opening the camera…");
                if btn(ui, pal, Kind::Ghost, Size::Md, None, "Cancel", true).clicked() {
                    setup.stage = Stage::Start;
                }
                return;
            }
            Stage::Connecting => {
                let url = self.settings.active().url.clone();
                waiting(ui, pal, &ctx, &format!("Connecting to {}…", host_of(&url)));
                if btn(ui, pal, Kind::Ghost, Size::Md, None, "Cancel", true).clicked() {
                    self.cancel_connecting();
                }
                return;
            }
            Stage::Pairing(request) => {
                let mut act = None;
                col(ui, 12.0, |ui| {
                    notice_box(ui, pal, pal.tone(theme::Tone::Read), Icon::Shield, "Check that your computer shows this same code. Only confirm if it does.");
                    let code = request.code.as_deref().map(|c| format!("{} {}", &c[..3], &c[3..]));
                    match code {
                        Some(code) => {
                            ui.vertical_centered(|ui| {
                                para(ui, TextStyle::web(Family::Mono, Weight::W700, 34.0).tracking(0.08), &code, pal.text);
                            });
                            hint(ui, pal, if request.confirmed { "Now approve it on your computer." } else { "Then confirm here, and approve it on your computer." });
                        }
                        None => waiting(ui, pal, &ctx, "Waiting for your computer…"),
                    }
                    actions(ui, |ui| {
                        if btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Check), "The codes match", request.can_confirm()).clicked() {
                            act = Some(true);
                        }
                        if btn(ui, pal, Kind::Ghost, Size::Md, None, "Cancel", true).clicked() {
                            act = Some(false);
                        }
                    });
                });
                match act {
                    Some(true) => request.confirm(),
                    Some(false) => setup.stage = Stage::Start,
                    None => {}
                }
                return;
            }
            Stage::Start => {}
        }

        let mut scan = false;
        let mut pair_text = None;
        let mut manual = None;
        let mut open_settings = false;
        col(ui, 16.0, |ui| {
            if let Some(problem) = setup.problem.as_ref().filter(|p| !p.text.is_empty()) {
                notice_box(ui, pal, pal.danger, Icon::Alert, &problem.text);
                if problem.settings {
                    actions(ui, |ui| {
                        open_settings = btn(ui, pal, Kind::Secondary, Size::Md, Some(Icon::Settings), "Open Android settings", true).clicked();
                    });
                }
                if !problem.details.is_empty() {
                    if show_fold_pill(ui, setup.details_open, Icon::File, pal.text_muted, "Details", &[], None) {
                        setup.details_open = !setup.details_open;
                    }
                    if setup.details_open {
                        pre(ui, pal, "setup-computer-details", &problem.details, 120.0, 11.0);
                    }
                }
            }

            col(ui, 8.0, |ui| {
                let can_scan = platform::can_scan_qr();
                if can_scan {
                    scan = btn(ui, pal, Kind::Primary, Size::Md, Some(Icon::Camera), "Scan QR code", true).clicked();
                    hint(ui, pal, "On your computer, open Acrux, then Settings → Bridges → Pair another device → Start sharing (or press Ctrl+Shift+L). The camera is only used to read the code.");
                } else {
                    hint(ui, pal, "On your computer, open Acrux, then Settings → Bridges → Pair another device → Start sharing, and paste the link below.");
                }
            });

            col(ui, 4.0, |ui| {
                field_label(ui, pal, "Or paste the pairing link");
                let out = input(ui, pal, live, "setup-computer-link", &mut setup.paste, "orbit://pair?…", FieldKind::Url, true);
                if out.changed {
                    setup.problem = None;
                }
                let ready = !setup.paste.trim().is_empty();
                actions(ui, |ui| {
                    if btn(ui, pal, Kind::Secondary, Size::Md, None, "Pair", ready).clicked() || (out.submitted && ready) {
                        pair_text = Some(setup.paste.clone());
                    }
                });
            });

            if show_fold_pill(ui, setup.help_open, Icon::Laptop, pal.text_muted, "Acrux or the bridge isn't running?", &[], None) {
                setup.help_open = !setup.help_open;
            }
            if setup.help_open {
                col(ui, 8.0, |ui| {
                    hint(ui, pal, "Acrux: open it on your computer, press Ctrl+Shift+L (or Settings → Bridges → Pair another device → Start sharing). It shows a QR code, and asks you to press \"Codes match\" when this phone shows the same code.");
                    hint(ui, pal, "The Naron bridge: install Node.js 20 or newer, open a terminal in Naron's bridge folder and run this. It prints a QR code and asks you to approve the phone.");
                    pre(ui, pal, "setup-computer-cmd", "node server.mjs --lan --print-pairing --token <a long random secret>", 60.0, 11.0);
                    actions(ui, |ui| {
                        if btn(ui, pal, Kind::Ghost, Size::Sm, Some(Icon::Copy), "Copy command", true).clicked() {
                            platform::copy_to_clipboard(&ctx, "node server.mjs --lan --print-pairing --token ");
                            setup.copied = true;
                        }
                    });
                    hint(ui, pal, "Your phone and computer need the same Wi-Fi, or a private network such as Tailscale. Never expose the bridge to the internet.");
                });
            }

            if show_fold_pill(ui, setup.advanced, Icon::Wrench, pal.text_muted, "Advanced: address and token", &[], None) {
                setup.advanced = !setup.advanced;
            }
            if setup.advanced {
                col(ui, 8.0, |ui| {
                    hint(ui, pal, "For a bridge started the older way. Only use an address you trust: the token is the bridge's lock.");
                    field_label(ui, pal, "Address");
                    input(ui, pal, live, "setup-computer-url", &mut setup.url, "https://192.168.1.20:8788", FieldKind::Url, true);
                    field_label(ui, pal, "Token");
                    input(ui, pal, live, "setup-computer-token", &mut setup.token, "The bridge's token", FieldKind::Secret, true);
                    let ready = !setup.url.trim().is_empty();
                    actions(ui, |ui| {
                        if btn(ui, pal, Kind::Secondary, Size::Md, None, "Connect", ready).clicked() {
                            manual = Some((setup.url.clone(), setup.token.clone()));
                        }
                    });
                });
            }
        });

        if open_settings {
            platform::open_app_settings();
        }
        if scan {
            self.begin_scan();
        } else if let Some(text) = pair_text {
            self.begin_pairing(&text, &ctx);
        } else if let Some((url, token)) = manual {
            self.connect_manual(&url, &token, &ctx);
        }
        if self.onboarding.as_mut().map(|s| std::mem::take(&mut s.computer.copied)).unwrap_or(false) {
            self.toast("Copied. Add your own secret after --token");
        }
    }

    fn begin_scan(&mut self) {
        platform::hide_keyboard();
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };
        setup.problem = None;
        if platform::scan_qr() {
            setup.stage = Stage::Scanning;
        } else {
            setup.problem = Some(explain_scan("failed"));
        }
    }

    /// The scanner's answer: pairing starts at once with a valid code, and never with anything else.
    fn poll_scan(&mut self) {
        let Some(scan) = platform::take_scan() else { return };
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };
        if !matches!(setup.stage, Stage::Scanning) {
            return;
        }
        match scan {
            platform::Scan::Failed(error) => setup.fail(explain_scan(&error)),
            platform::Scan::Text(text) => setup.scanned = Some(text),
        }
    }

    fn begin_pairing(&mut self, text: &str, ctx: &egui::Context) {
        platform::hide_keyboard();
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };
        setup.problem = None;
        match invitation(text) {
            Ok(link) => match PairingRequest::start(link, ctx) {
                Ok(request) => {
                    setup.paste.clear();
                    setup.stage = Stage::Pairing(Box::new(request));
                }
                Err(error) => setup.fail(explain_pairing(&error)),
            },
            Err(problem) => {
                // An older link: its address and token are in Advanced, nothing is connected yet.
                if let Some(old) = settings::parse_pairing(text).filter(|p| p.token.as_deref().is_some_and(|t| !t.is_empty())) {
                    setup.url = old.url.unwrap_or_default();
                    setup.token = old.token.unwrap_or_default();
                    setup.advanced = true;
                    setup.paste.clear();
                }
                setup.fail(problem);
            }
        }
    }

    /// What the host answered: the code to show, the token once approved, or why not.
    fn poll_pairing(&mut self, ctx: &egui::Context) {
        if let Some(text) = self.onboarding.as_mut().and_then(|s| s.computer.scanned.take()) {
            self.begin_pairing(&text, ctx);
        }
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };
        let Stage::Pairing(request) = &mut setup.stage else { return };
        match request.poll() {
            Some(Ok(paired)) => {
                let mut draft = Settings { targets: self.settings.targets.clone(), ..Settings::default() };
                let id = draft.adopt_paired(paired);
                self.settings.targets = draft.targets;
                self.settings.active_target = id;
                self.settings.run_on_phone = false;
                self.connect_to_active(ctx);
            }
            Some(Err(error)) => setup.fail(explain_pairing(&error)),
            None => {}
        }
    }

    /// Advanced: an address and token typed in or taken from an older link.
    fn connect_manual(&mut self, url: &str, token: &str, ctx: &egui::Context) {
        platform::hide_keyboard();
        let url = url.trim();
        let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) else { return };
        setup.problem = None;
        let link = Pairing { url: Some(url.into()), token: Some(token.trim().into()), kind: Some(TargetKind::Pc), ..Pairing::default() };
        let Some(parsed) = settings::parse_pairing(url).filter(|p| p.url.is_some()) else {
            setup.fail(Problem::new("That address doesn't look right. It starts with https:// and ends with the port, for example https://192.168.1.20:8788.", url));
            return;
        };
        let id = self.settings.apply_pairing(settings::PC_ID, Pairing { url: parsed.url, ..link });
        self.settings.active_target = id;
        self.settings.run_on_phone = false;
        self.connect_to_active(ctx);
    }

    fn connect_to_active(&mut self, ctx: &egui::Context) {
        let target = self.settings.active().clone();
        self.settings_live.reset_for_target();
        self.conn.connect(&target, ctx);
        self.mark_dirty();
        self.save_now();
        if let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) {
            setup.stage = Stage::Connecting;
        }
    }

    fn cancel_connecting(&mut self) {
        // The pairing is kept: the computer is in the list and Settings > Bridges can retry it.
        self.hold_unless_revisit();
        if let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) {
            setup.stage = Stage::Start;
        }
    }

    /// A first-time setup has no bridge to keep; one opened from Settings leaves the connection alone.
    fn hold_unless_revisit(&mut self) {
        if self.onboarding.as_ref().is_some_and(|s| !s.revisit) {
            self.conn.hold();
        }
    }

    /// Connecting ends in a chat, or says why not.
    fn watch_connection(&mut self) {
        use crate::connection::Status;
        if !self.onboarding.as_ref().is_some_and(|s| s.computer.busy()) {
            return;
        }
        match self.conn.status() {
            Status::Connected => self.finish_computer_setup(),
            Status::Offline => {
                let (text, raw) = self.conn.error_text().unwrap_or_default();
                let url = self.settings.active().url.clone();
                let text = if text.is_empty() { format!("Couldn't reach {}. Check that it is running and on the same network.", host_of(&url)) } else { text };
                self.hold_unless_revisit();
                if let Some(setup) = self.onboarding.as_mut().map(|s| &mut s.computer) {
                    setup.fail(Problem { text, details: raw, settings: false });
                }
            }
            _ => {}
        }
    }
}

fn host_of(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest).trim_end_matches('/')
}

/// A spinner and one line, for anything that takes a moment.
fn waiting(ui: &mut Ui, pal: &Palette, ctx: &egui::Context, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
        fx::spinner(ui.painter(), r.center(), 16.0, pal.border_strong, pal.agent[0], fx::Fx::of(ctx));
        ctx.request_repaint();
        ui.add_space(8.0);
        hint(ui, pal, text);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_invitation_starts_pairing() {
        let fp = "ab".repeat(32);
        let invite = "cd".repeat(32);
        let link = format!("orbit://pair?url=https%3A%2F%2F10.0.0.2%3A8788&kind=pc&invite={invite}&fingerprint={fp}");
        assert!(invitation(&link).is_ok());
        // No certificate to pin: never trusted blindly.
        assert!(invitation(&format!("orbit://pair?url=https%3A%2F%2F10.0.0.2%3A8788&invite={invite}")).is_err());
        assert!(invitation("hello").is_err());
        assert!(invitation("").is_err());
        let old = invitation("orbit://pair?url=https%3A%2F%2F10.0.0.2%3A8788&token=t").unwrap_err();
        assert!(old.text.contains("older link"));
    }

    #[test]
    fn each_failure_has_its_own_next_step() {
        let text = |e: &str| explain_pairing(e).text;
        assert!(text("The pairing request expired.").contains("ran out of time"));
        assert!(text("Could not open the encrypted pairing invitation: HTTP error: 401 Unauthorized").contains("already used"));
        assert!(text("Declined on the other phone.").contains("did not approve"));
        assert!(text("The host did not respond.").contains("Wi-Fi"));
        assert!(text("Invalid pairing invitation.").contains("orbit://pair"));
        assert!(text("something else").contains("fresh code"));
        assert!(explain_scan("blocked").settings && !explain_scan("denied").settings);
        assert!(explain_scan("denied").text.contains("paste"));
        assert!(explain_scan("cancelled").text.is_empty());
        for e in ["no_camera", "failed"] {
            assert!(!explain_scan(e).text.is_empty());
        }
    }

    #[test]
    fn details_never_hold_a_token() {
        let p = explain_pairing("The host did not respond.");
        assert!(!p.details.contains("token"));
        assert_eq!(host_of("https://10.0.0.2:8788/"), "10.0.0.2:8788");
    }
}
