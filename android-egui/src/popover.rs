//! The titled popover sheet over the app (Changes, Tasks): scrim, floating frame, title and Close.

use egui::{Id, Rect, RichText, Ui, vec2};

use crate::NaronApp;
use crate::fx::{self, Floating, Fx, Motion};
use crate::style::{self, Palette};

impl NaronApp {
    /// Shows `add` in the popover `id` while `open` (and while it fades out); Close and a tap
    /// beside it clear `open`. `add` also gets whether native text fields may be on screen, which
    /// they may not while it moves. Returns whether anything is still on screen.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn popover(
        &self,
        ctx: &egui::Context,
        [screen, safe]: [Rect; 2],
        pal: &Palette,
        id: &str,
        title: &str,
        open: &mut bool,
        add: impl FnOnce(&mut Ui, bool),
    ) -> bool {
        let scrim = fx::presence(ctx, Id::unique((id, "scrim-presence")), *open, Motion::Scrim);
        let pres = fx::presence(ctx, Id::unique((id, "popover-presence")), *open, Motion::Float);
        if scrim.mounted {
            let dim = egui::Area::new(Id::unique((id, "dim")))
                .order(egui::Order::Middle)
                .fade_in(false)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let (rect, response) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                    ui.painter().rect_filled(rect, 0.0, pal.scrim.gamma_multiply(scrim.opacity));
                    response
                });
            if *open && dim.inner.clicked() {
                *open = false;
                ctx.request_repaint();
                return true;
            }
        }
        if !pres.mounted {
            return scrim.mounted;
        }
        let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = fx::Env {
            t: &fx_tokens,
            frost: self.backdrop.frost(),
            busy: self.chat.is_streaming(),
            launching: false,
            fx: Fx::of(ctx),
        };
        let top = safe.top() + (safe.height() * 0.10).clamp(8.0, 48.0);
        let frame = Rect::from_min_max(
            egui::pos2((screen.center().x - 240.0).max(screen.left() + 12.0), top),
            egui::pos2((screen.center().x + 240.0).min(screen.right() - 12.0), (safe.bottom() - 12.0).min(top + 560.0)),
        );
        let live = *open && !pres.exiting && pres.opacity > 0.95;
        egui::Area::new(Id::unique((id, "modal")))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(frame.min)
            .constrain(false)
            .show(ctx, |ui| {
                ctx.set_transform_layer(ui.layer_id(), pres.transform(frame));
                ui.set_opacity(pres.opacity);
                if pres.exiting {
                    ui.disable();
                }
                ui.set_clip_rect(frame.expand(60.0));
                fx::floating(ui.painter(), frame, Floating::WorkspacePopover, &env);
                ui.scope_builder(egui::UiBuilder::new().max_rect(frame.shrink(14.0)), |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).size(16.0).strong().color(pal.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::click());
                            style::paint_icon(ui.painter(), style::Icon::Close, rect.center(), 15.0, pal.text_secondary);
                            if response.on_hover_text("Close").clicked() {
                                *open = false;
                            }
                        });
                    });
                    add(ui, live);
                });
            });
        true
    }
}
