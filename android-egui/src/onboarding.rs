//! First-time setup: where should AI run? A full-screen page before the chat on a fresh
//! installation, also reachable from Settings > Bridges ("Guided setup").
//!
//! `Settings::setup_step` keeps the progress and `Connection::held` keeps Naron from connecting to
//! or starting anything before a bridge is set up. Pages only draw and report a choice; the
//! transitions are all here.

mod api;
mod phone;
mod welcome;

use crate::fx::{self, Motion};
use crate::settings::{self, SetupStep};
use crate::settings_ui::SettingsTab;
use crate::style::{ButtonKind, Palette, button};
use crate::widgets::{col, hint, para};
use crate::fonts::{Family, TextStyle, Weight};
use crate::{NaronApp, platform, theme};
use api::ApiSetup;
use egui::{Id, Rect, Ui, UiBuilder, pos2, vec2};
use naron_proto::direct_api::ApiProvider;

/// Widest the page's column gets on tablets and in landscape.
const PAGE_W: f32 = 480.0;
const HEADER_H: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Welcome,
    Phone,
    Api,
}

impl Page {
    const ALL: [Page; 3] = [Page::Welcome, Page::Phone, Page::Api];
}

pub(crate) struct Onboarding {
    pub page: Page,
    /// Opened from Settings: it can be closed, and leaves what is set up alone.
    pub revisit: bool,
    pub api: ApiSetup,
}

/// A path picked on the welcome page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Computer,
    Phone,
    Api,
}

impl NaronApp {
    /// Goes on with first-time setup after a launch, where it was left.
    pub(crate) fn resume_setup(&mut self) {
        let page = match self.settings.setup_step {
            SetupStep::Done => return,
            SetupStep::Welcome | SetupStep::Computer => Page::Welcome,
            SetupStep::Phone => Page::Phone,
            SetupStep::Api => Page::Api,
        };
        self.show_setup(page, false);
        if self.settings.setup_step == SetupStep::Computer {
            self.open_computer_settings();
        }
    }

    /// Setup opened by the user after it was finished (or never needed).
    pub(crate) fn revisit_setup(&mut self, page: Page) {
        self.sheet = None;
        self.drawer_open = false;
        platform::hide_keyboard();
        self.show_setup(page, true);
    }

    /// Setup hides the chat, so its shortcuts and typing don't apply.
    pub(crate) fn setup_covers(&self) -> bool {
        self.onboarding.is_some() && self.sheet.is_none()
    }

    /// demo: setup on a fresh installation (`state=setup|setup-phone|setup-api…|not-set-up`).
    pub(crate) fn demo_setup(&mut self, state: &str) {
        self.conn.hold();
        self.settings.no_bridge = true;
        self.settings.setup_step = match state {
            "not-set-up" => return,
            "setup" => SetupStep::Welcome,
            "setup-phone" => SetupStep::Phone,
            _ => SetupStep::Api,
        };
        self.resume_setup();
        if let Some(setup) = self.onboarding.as_mut() {
            setup.api.demo_state(state);
        }
    }

    fn show_setup(&mut self, page: Page, revisit: bool) {
        let provider = ApiProvider::from_backend(self.settings.agent);
        self.onboarding = Some(Onboarding { page, revisit, api: ApiSetup::new(&self.settings, provider) });
    }

    /// Every frame, before connecting: first-time setup ends once a bridge is set up, wherever
    /// that happened (pairing, Save in Settings, Termux).
    pub(crate) fn track_setup(&mut self) {
        if self.settings.no_bridge != self.conn.held() {
            self.settings.no_bridge = self.conn.held();
            self.mark_dirty();
        }
        let Some(setup) = self.onboarding.as_ref().filter(|s| !s.revisit) else { return };
        if !self.conn.held() {
            self.onboarding = None;
            self.set_step(SetupStep::Done);
        } else if setup.page == Page::Welcome && self.sheet.is_none() && self.settings.setup_step == SetupStep::Computer {
            // Settings was closed without a computer: the choice is open again.
            self.set_step(SetupStep::Welcome);
        }
    }

    /// Records first-time progress at once: the user may leave for another app right away.
    fn set_step(&mut self, step: SetupStep) {
        if self.settings.setup_step != step {
            self.settings.setup_step = step;
            self.save_now();
        }
    }

    fn go_to(&mut self, page: Page) {
        platform::hide_keyboard();
        let Some(setup) = self.onboarding.as_mut() else { return };
        setup.page = page;
        if !setup.revisit {
            self.set_step(match page {
                Page::Welcome => SetupStep::Welcome,
                Page::Phone => SetupStep::Phone,
                Page::Api => SetupStep::Api,
            });
        }
    }

    pub(crate) fn choose_setup(&mut self, choice: Choice, ctx: &egui::Context) {
        let revisit = self.onboarding.as_ref().is_some_and(|s| s.revisit);
        match choice {
            Choice::Api => self.go_to(Page::Api),
            Choice::Computer => {
                if revisit {
                    self.onboarding = None;
                } else {
                    self.set_step(SetupStep::Computer);
                }
                self.open_computer_settings();
            }
            Choice::Phone if revisit && !self.conn.held() => {
                // A bridge is in use already: pick this phone's, with its usual start and repair.
                self.onboarding = None;
                if let Some(phone) = self.settings.target(settings::PHONE_ID).cloned() {
                    self.switch_target(phone, ctx);
                }
            }
            Choice::Phone => {
                self.settings.active_target = settings::PHONE_ID.into();
                self.settings.run_on_phone = true;
                self.mark_dirty();
                self.go_to(Page::Phone);
            }
        }
    }

    fn open_computer_settings(&mut self) {
        self.open_settings(SettingsTab::Bridges);
        if let Some(sheet) = self.sheet.as_mut() {
            sheet.run_on_phone = false;
            sheet.editing = settings::PC_ID.into();
        }
    }

    /// One step back. False on a page there is no way back from: the first one of a fresh install.
    pub(crate) fn setup_back(&mut self) -> bool {
        match self.onboarding.as_ref() {
            Some(s) if s.page != Page::Welcome => self.go_to(Page::Welcome),
            Some(s) if s.revisit => self.onboarding = None,
            _ => return false,
        }
        true
    }

    /// The API path is done: straight into a chat with that provider. No bridge is started.
    pub(crate) fn finish_api_setup(&mut self, provider: ApiProvider) {
        self.onboarding = None;
        self.active_tab = crate::ViewTab::Chat;
        platform::hide_keyboard();
        self.new_session_for(provider.backend());
        self.settings.setup_step = SetupStep::Done;
        self.save_now();
    }

    /// The whole screen while setup is open (the backdrop is already painted).
    pub(crate) fn setup_screen(&mut self, ui: &mut Ui, safe: Rect, pal: &Palette) {
        let Some((page, revisit)) = self.onboarding.as_ref().map(|s| (s.page, s.revisit)) else { return };
        self.chat.clear_selection();
        let ctx = ui.ctx().clone();
        let mut shown = fx::Presence::SHOWN;
        for p in Page::ALL {
            let presence = fx::presence(&ctx, Id::unique(("setup-page", p as u8)), p == page, Motion::Float);
            if p == page {
                shown = presence;
            }
        }
        let width = (safe.width() - 32.0).clamp(1.0, PAGE_W);
        let x = safe.center().x - width / 2.0;
        // The text of Back, not its invisible box, lines up with the page.
        let has_back = page != Page::Welcome || revisit;
        let header = Rect::from_min_size(pos2(x - 12.0, safe.top() + 4.0), vec2(width, if has_back { HEADER_H } else { 0.0 }));
        let mut back = false;
        if has_back {
            ui.scope_builder(UiBuilder::new().max_rect(header).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
                back = button(ui, ButtonKind::Ghost, None, if page == Page::Welcome { "Close" } else { "Back" }, pal, true).clicked();
            });
        }
        let body = Rect::from_min_max(pos2(safe.left(), header.bottom()), safe.max);
        // Native fields sit above everything egui draws: not during the entry, nor under a modal.
        let live = !shown.animating && self.tos_modal.is_none() && self.sheet.is_none();
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(body));
            ui.set_opacity(shown.opacity);
            egui::ScrollArea::vertical().id_salt(("setup-scroll", page as u8)).auto_shrink([false, false]).show(ui, |ui| {
                let top = ui.cursor().top() + shown.offset.y;
                let column = Rect::from_min_max(pos2(x, top), pos2(x + width, f32::INFINITY));
                ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                    ui.set_width(width);
                    col(ui, 16.0, |ui| match page {
                        Page::Welcome => {
                            if let Some(choice) = self.welcome_page(ui, pal, body.height()) {
                                self.choose_setup(choice, &ctx);
                            }
                        }
                        Page::Phone => self.phone_page(ui, pal, &ctx),
                        Page::Api => self.api_page(ui, pal, live),
                    });
                    ui.add_space(24.0);
                });
            });
        });
        if back {
            self.setup_back();
        }
    }
}

/// A page's title and the sentence under it.
fn page_head(ui: &mut Ui, pal: &Palette, title: &str, sub: &str) {
    col(ui, 4.0, |ui| {
        let style = TextStyle::web(Family::Display, Weight::W700, theme::TEXT_XL).tracking(-0.01).line_height(1.2);
        para(ui, style, title, pal.text);
        let style = TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_SM).line_height(1.5);
        para(ui, style, sub, pal.text_secondary);
    });
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::connection::Status;
    use crate::settings::{BridgeTarget, Settings};
    use egui_kittest::{Harness, kittest::Queryable};

    fn fresh() -> Settings {
        Settings { setup_step: SetupStep::Welcome, no_bridge: true, ..Settings::default() }
    }

    /// The app as launched with `settings` on disk.
    fn launch(settings: Settings) -> Harness<'static, NaronApp> {
        let mut harness = Harness::builder()
            .with_size(vec2(320.0, 568.0))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| {
                let mut app = NaronApp::with_settings(cc, settings, None);
                app.resume_setup();
                app
            });
        harness.run_steps(30);
        harness
    }

    fn page(h: &Harness<'_, NaronApp>) -> Option<Page> {
        h.state().onboarding.as_ref().map(|s| s.page)
    }

    #[test]
    fn a_fresh_install_waits_for_a_choice() {
        let h = launch(fresh());
        assert_eq!(page(&h), Some(Page::Welcome));
        assert_eq!(h.state().conn.status(), Status::NotSetUp);
        assert!(h.state().conn.error_text().is_none());
        h.get_by_label("On my computer");
        h.get_by_label("On this phone");
        h.get_by_label("With an API key");
    }

    #[test]
    fn existing_installs_skip_setup() {
        let h = launch(Settings::default());
        assert_eq!(page(&h), None);
        assert!(!h.state().conn.held());
    }

    #[test]
    fn each_path_survives_a_restart_and_can_be_changed() {
        for (label, step, expect) in [("With an API key", SetupStep::Api, Page::Api), ("On this phone", SetupStep::Phone, Page::Phone)] {
            let mut h = launch(fresh());
            h.get_by_label(label).click();
            h.run_steps(30);
            assert_eq!((page(&h), h.state().settings.setup_step), (Some(expect), step));
            let mut h = launch(h.state().settings.clone());
            assert_eq!(page(&h), Some(expect), "after a restart");
            h.get_by_label("Back").click();
            h.run_steps(30);
            assert_eq!((page(&h), h.state().settings.setup_step), (Some(Page::Welcome), SetupStep::Welcome));
            assert_eq!(h.state().conn.status(), Status::NotSetUp);
        }
    }

    #[test]
    fn the_computer_path_ends_with_a_computer_and_not_with_a_closed_sheet() {
        let mut h = launch(fresh());
        h.get_by_label("On my computer").click();
        h.run_steps(30);
        assert_eq!(h.state().sheet.as_ref().map(|s| s.editing.as_str()), Some(settings::PC_ID));
        // A restart on the way opens the same place again.
        let mut h = launch(h.state().settings.clone());
        assert!(h.state().sheet.is_some());
        let ctx = h.ctx.clone();
        h.state_mut().close_sheet(&ctx);
        h.run_steps(60);
        assert_eq!((page(&h), h.state().settings.setup_step), (Some(Page::Welcome), SetupStep::Welcome));
        assert!(h.state().settings.active().is_this_phone(), "the example PC address was not adopted");
        // A computer was paired.
        h.state_mut().conn.release();
        h.run_steps(2);
        let s = &h.state().settings;
        assert_eq!((page(&h), s.setup_step, s.no_bridge), (None, SetupStep::Done, false));
    }

    #[test]
    fn saving_the_example_computer_keeps_setup_open() {
        let mut h = launch(fresh());
        h.get_by_label("On my computer").click();
        h.run_steps(30);
        let ctx = h.ctx.clone();
        let save = |h: &mut Harness<'_, NaronApp>| {
            let mut sheet = h.state_mut().sheet.take().expect("open sheet");
            h.state_mut().save_sheet(&mut sheet, &ctx);
            h.state_mut().sheet = Some(sheet);
            h.state().conn.held()
        };
        assert!(save(&mut h), "an example address is not a connection");
        let sheet = h.state_mut().sheet.as_mut().unwrap();
        let pc = sheet.targets.iter_mut().find(|t| t.id == settings::PC_ID).unwrap();
        *pc = BridgeTarget { url: "https://10.1.2.3:8787".into(), token: "t".into(), ..pc.clone() };
        assert!(!save(&mut h));
    }

    #[test]
    fn an_api_key_alone_never_connects_to_a_bridge() {
        let mut h = launch(Settings { setup_step: SetupStep::Api, ..fresh() });
        let entry = settings::DirectApiEntry { enabled: true, api_key: "k".into(), ..Default::default() };
        h.state_mut().settings.direct_api.anthropic = entry;
        h.state_mut().finish_api_setup(ApiProvider::Anthropic);
        h.run_steps(30);
        let app = h.state();
        assert!(app.onboarding.is_none() && app.conn.held() && app.settings.no_bridge);
        assert!(app.active_session.as_deref().is_some_and(crate::direct_chat::is_direct_session));
        assert_eq!(app.settings.setup_step, SetupStep::Done);
        let again = launch(app.settings.clone());
        assert_eq!(page(&again), None);
        assert_eq!(again.state().conn.status(), Status::NotSetUp);
    }

    #[test]
    fn revisiting_changes_nothing_until_something_is_set_up() {
        let mut h = launch(Settings::default());
        h.state_mut().revisit_setup(Page::Welcome);
        h.run_steps(30);
        assert!(!h.state().conn.held(), "the connection in use stays");
        h.get_by_label("Close").click();
        h.run_steps(30);
        assert_eq!((page(&h), h.state().settings.setup_step), (None, SetupStep::Done));
    }
}
