//! Terms of Service consent modal and AI accuracy/safety notice shown before installing
//! an agent CLI or enabling a Direct API provider.

use crate::fonts::{Family, Weight};
use crate::fx::{self, Floating};
use crate::settings::DirectApiEntry;
use crate::style::{Icon, Palette, paint_icon};
use crate::theme::{Tone, fade};
use crate::tos::{AI_WARNING_BODY, AI_WARNING_TITLE, TosAction, TosSubject};
use crate::widgets::*;
use crate::{NaronApp, platform};
use egui::{Id, Rect, Sense, Stroke, Ui, UiBuilder, vec2};
use naron_proto::{Backend, request};

const MODAL_W: f32 = 380.0;
const MODAL_PAD: f32 = 16.0;

/// What waits for the user's agreement.
#[derive(Debug, Clone)]
pub(crate) struct PendingTos {
    pub subject: TosSubject,
    pub action: TosAction,
    pub agreed: bool,
}

impl NaronApp {
    /// Asks for consent to `subject`'s terms, then runs `action`. Terms accepted earlier are not
    /// asked for again, except to review them.
    pub(crate) fn request_tos(&mut self, subject: TosSubject, action: TosAction) {
        let agreed = self.settings.has_accepted_tos(subject.key());
        self.tos_modal = Some(PendingTos { subject, action, agreed });
    }

    pub(crate) fn close_tos_modal(&mut self) -> bool {
        self.tos_modal.take().is_some()
    }

    fn execute_tos_action(&mut self, action: TosAction) {
        match action {
            TosAction::InstallCli { backend, update } => {
                let name = match backend {
                    Backend::Claude => "Claude Code",
                    Backend::Codex => "OpenAI Codex CLI",
                    Backend::Kimi => "Kimi Code CLI",
                    _ => "Antigravity CLI",
                };
                self.settings_live.setup_running = true;
                self.settings_live.setup_logs = format!(
                    "{} {name}…\n",
                    if update { "Updating" } else { "Installing" }
                );
                self.conn.send(if update {
                    request::setup_update(backend)
                } else {
                    request::setup_install(backend)
                });
            }
            TosAction::EnableApi { provider, open_chat } => {
                let Some(entry) = self.api_draft.take() else { return };
                if let Some(sheet) = self.sheet.as_mut() {
                    sheet.direct_api.entry_mut(provider).enabled = true;
                }
                *self.settings.direct_api.entry_mut(provider) = DirectApiEntry { enabled: true, ..entry };
                self.mark_dirty();
                if open_chat {
                    self.finish_api_setup(provider);
                } else {
                    self.toast(format!("{} enabled", provider.label()));
                }
            }
            TosAction::ReviewOnly => {}
        }
    }

    /// The consent modal over whatever asked (Settings, first-time setup), while one is pending.
    pub(crate) fn tos_modal(&mut self, ctx: &egui::Context, safe: Rect, pal: &Palette) {
        let Some(mut pending) = self.tos_modal.take() else {
            return;
        };
        if pending.action != TosAction::ReviewOnly && self.settings.has_accepted_tos(pending.subject.key()) {
            self.execute_tos_action(pending.action);
            return;
        }
        let tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = &fx::Env {
            t: &tokens,
            frost: None,
            busy: false,
            launching: false,
            fx: fx::Fx::of(ctx),
        };
        let subject = pending.subject;
        let mut cancel = false;
        let mut confirm = false;
        let review_only = pending.action == TosAction::ReviewOnly;
        let id = Id::unique("tos-consent-modal").with(subject.key());
        let dismissed = notice_modal(ctx, id, safe, env, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Edit,
                Icon::Shield,
                subject.title(),
                Some(&format!("Terms of Service & AI notice · {}", subject.vendor())),
            );

            // Summary points
            col(ui, 4.0, |ui| {
                for point in subject.summary_points() {
                    hint(ui, pal, &format!("• {point}"));
                }
            });

            // Link to official vendor TOS
            if let Some(url) = subject.tos_url() {
                actions(ui, |ui| {
                    if btn(
                        ui,
                        pal,
                        Kind::Secondary,
                        Size::Sm,
                        None,
                        subject.tos_label(),
                        true,
                    )
                    .clicked()
                    {
                        platform::open_url(ctx, url);
                    }
                });
            }

            accuracy_warning(ui, pal);

            if !review_only {
                checkbox_row(
                    ui,
                    pal,
                    &mut pending.agreed,
                    "I agree to the provider's Terms of Service and understand that AI responses may be inaccurate.",
                    true,
                    true,
                );
            }

            actions(ui, |ui| {
                if review_only {
                    if btn(ui, pal, Kind::Primary, Size::Sm, None, "Close", true).clicked() {
                        cancel = true;
                    }
                } else {
                    if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Cancel", true).clicked() {
                        cancel = true;
                    }
                    if btn(
                        ui,
                        pal,
                        Kind::Primary,
                        Size::Sm,
                        None,
                        "Agree & continue",
                        pending.agreed,
                    )
                    .clicked()
                    {
                        confirm = true;
                    }
                }
            });
        });

        if confirm {
            self.settings.accept_tos(subject.key());
            self.mark_dirty();
            self.execute_tos_action(pending.action);
        } else if !cancel && !dismissed {
            self.tos_modal = Some(pending);
        }
    }

    /// One-time safety warning modal shown the first time the user switches into `auto` mode.
    pub(crate) fn auto_mode_modal(&mut self, ctx: &egui::Context, safe: Rect, pal: &Palette) {
        let Some(mut agreed) = self.auto_mode_prompt else {
            return;
        };
        let fx_clock = fx::Fx::of(ctx);
        let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = fx::Env {
            t: &fx_tokens,
            frost: self.backdrop.frost(),
            busy: false,
            launching: false,
            fx: fx_clock,
        };
        let mut cancel = false;
        let mut confirm = false;
        let id = Id::unique("auto-mode-safety-modal");
        let dismissed = notice_modal(ctx, id, safe, &env, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Alert,
                crate::tos::AUTO_MODE_TITLE,
                Some(crate::tos::AUTO_MODE_SUBTITLE),
            );

            col(ui, 4.0, |ui| {
                for point in crate::tos::AUTO_MODE_POINTS {
                    hint(ui, pal, &format!("• {point}"));
                }
            });

            accuracy_warning(ui, pal);

            checkbox_row(
                ui,
                pal,
                &mut agreed,
                "I understand that Auto mode runs tools and commands without confirmation.",
                true,
                true,
            );

            actions(ui, |ui| {
                if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Cancel", true).clicked() {
                    cancel = true;
                }
                if btn(ui, pal, Kind::Primary, Size::Sm, None, "Enable auto mode", agreed).clicked() {
                    confirm = true;
                }
            });
        });

        if cancel || dismissed {
            self.auto_mode_prompt = None;
        } else if confirm {
            self.auto_mode_prompt = None;
            self.settings.accept_tos(crate::tos::AUTO_MODE_TOS_KEY);
            self.mark_dirty();
            self.apply_mode("auto");
        } else {
            self.auto_mode_prompt = Some(agreed);
        }
    }
}

/// Keep the entire notice in the usable viewport. A child UI measures the scroll
/// area without advancing the modal cursor, so the padded height is allocated once.
pub(crate) fn notice_modal(
    ctx: &egui::Context,
    id: Id,
    safe: Rect,
    env: &fx::Env<'_>,
    pal: &Palette,
    contents: impl FnOnce(&mut Ui),
) -> bool {
    let width = (safe.width() - 28.0).clamp(1.0, MODAL_W);
    let max_height = (safe.height() - 28.0).max(1.0);
    let area = egui::Modal::default_area(id).constrain_to(safe);
    let opening = !ctx.memory(|m| m.areas().visible_last_frame(&area.layer()));
    egui::Modal::new(id)
        .area(area)
        .backdrop_color(egui::Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            // egui's own backdrop leaves the status bar strip bright.
            let full = ctx.viewport_rect();
            ui.painter().with_clip_rect(full).rect_filled(full, 0.0, pal.scrim);
            let outer = Rect::from_min_size(ui.cursor().min, vec2(width, max_height));
            let pad = MODAL_PAD.min(width.min(max_height) * 0.25);
            let inner = outer.shrink(pad);
            if let Some(prev) = ctx.memory(|m| m.area_rect(id)) {
                let rect = Rect::from_min_size(outer.min, vec2(width, prev.height().min(max_height)));
                fx::floating(ui.painter(), rect, Floating::WorkspacePopover, env);
            }
            let mut body = ui.new_child(UiBuilder::new().max_rect(inner));
            body.spacing_mut().item_spacing = vec2(8.0, 10.0);
            let mut scroll = egui::ScrollArea::vertical()
                .auto_shrink([false, true])
                .min_scrolled_height(0.0)
                .max_height(inner.height());
            if opening {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            let content = scroll.show(&mut body, contents);
            let height = content.content_size.y.min(inner.height()) + 2.0 * pad;
            ui.allocate_exact_size(vec2(width, height), Sense::hover());
        })
        .should_close()
}

fn accuracy_warning(ui: &mut Ui, pal: &Palette) {
    let warn_frame = egui::Frame::NONE
        .fill(fade(pal.warning, 0.10))
        .stroke(Stroke::new(1.0, fade(pal.warning, 0.45)))
        .corner_radius(10.0)
        .inner_margin(10.0);
    warn_frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        ui.horizontal(|ui| {
            let (ir, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(ui.painter(), Icon::Alert, ir.center(), 15.0, pal.warning);
            line(
                ui,
                ts(Family::Sans, Weight::W600, 12.5),
                AI_WARNING_TITLE,
                pal.warning,
            );
        });
        let st = ts(Family::Sans, Weight::W400, 11.5);
        let g = st.galley_wrapped(ui, AI_WARNING_BODY, pal.text_secondary, ui.available_width());
        let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
        ui.painter().galley(r.min, g, pal.text_secondary);
    });
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
fn update_notice_stays_centered_and_fits_after_resize() {
    let subject = TosSubject::Cli(Backend::Codex);
    let id = Id::unique("tos-consent-modal").with(subject.key());
    let mut harness = egui_kittest::Harness::builder()
        .with_size(vec2(360.0, 740.0))
        .with_accessibility_check(false)
        .allow_missing_glyphs()
        .build_eframe(|cc| {
            let demo = crate::DemoOptions::from_hash("state=populated&open=settings&effects=fast").unwrap();
            let mut app = NaronApp::with_demo(cc, demo);
            app.tos_modal = Some(PendingTos {
                subject,
                action: TosAction::InstallCli { backend: Backend::Codex, update: true },
                agreed: false,
            });
            app
        });
    for size in [vec2(360.0, 740.0), vec2(320.0, 200.0), vec2(740.0, 360.0)] {
        harness.set_size(size).run_steps(20);
        let rect = harness.ctx.memory(|m| m.area_rect(id)).unwrap();
        let screen = harness.ctx.content_rect();
        assert!(screen.shrink(12.0).contains_rect(rect), "{rect:?} in {screen:?}");
        assert!(rect.center().distance(screen.center()) < 1.0, "{rect:?} in {screen:?}");
    }
}
