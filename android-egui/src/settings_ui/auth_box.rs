//! The sign-in box: the one-time code, the sign-in page, the log and the answer field. Settings >
//! Accounts and first-time setup draw it, with the state in `settings_live`.

use super::*;

impl NaronApp {
    /// Shown while a sign-in runs or has output. `reply` is the text of the code field.
    pub(crate) fn auth_box(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context, fields_live: bool, reply: &mut String) {
        let ctx = ctx.clone();
        let l = &self.settings_live;
        if l.auth_running || !l.auth_url.is_empty() || !l.auth_logs.is_empty() || l.auth_device_code.is_some() {
            let mut act = None;
            pbox(ui, pal, |ui| {
                let l = &self.settings_live;
                let device_code = l.auth_device_code.clone();
                let is_device_auth = l.auth_url_device.is_some() || device_code.is_some();
                if let Some(code) = &device_code {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        let code_g = TextStyle::web(Family::Mono, Weight::W700, 16.0)
                            .tracking(0.08)
                            .galley(ui, code, pal.text);
                        let pad = vec2(12.0, 6.0);
                        let (cr, _) = ui.allocate_exact_size(code_g.size() + pad * 2.0, Sense::hover());
                        ui.painter().rect(
                            cr,
                            8.0,
                            pal.surface_raised,
                            Stroke::new(1.0, pal.agent_line),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().galley(cr.min + pad, code_g, pal.text);
                        if btn(ui, pal, Kind::Primary, Size::Sm, Some(Icon::Copy), "Copy code", true)
                            .clicked()
                        {
                            act = Some(("copy_code", code.clone()));
                        }
                    });
                }
                if !l.auth_url.is_empty() {
                    let prefer_auto = self.settings.active().is_this_phone();
                    let primary = l
                        .auth_url_device
                        .clone()
                        .or_else(|| {
                            if prefer_auto {
                                l.auth_url_auto.clone().or(l.auth_url_manual.clone())
                            } else {
                                l.auth_url_manual.clone().or(l.auth_url_auto.clone())
                            }
                        })
                        .unwrap_or_else(|| l.auth_url.clone());
                    let primary_is_device = Some(&primary) == l.auth_url_device.as_ref();
                    let secondary = if primary_is_device {
                        None
                    } else if Some(&primary) == l.auth_url_auto.as_ref() {
                        l.auth_url_manual.clone()
                    } else {
                        l.auth_url_auto.clone()
                    };
                    let primary_is_manual = !primary_is_device && Some(&primary) == l.auth_url_manual.as_ref();
                    let secondary_is_manual = secondary.is_some() && secondary == l.auth_url_manual;
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Primary,
                            Size::Sm,
                            None,
                            "Open sign-in page",
                            true,
                        )
                        .clicked()
                        {
                            platform::open_url(&ctx, &primary);
                        }
                        if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Copy link", true)
                            .clicked()
                        {
                            act = Some(("copy", primary.clone()));
                        }
                        if let Some(sec) = &secondary {
                            let label = if secondary_is_manual {
                                "Use a code instead"
                            } else {
                                "Auto sign-in link"
                            };
                            if btn(ui, pal, Kind::Ghost, Size::Sm, None, label, true).clicked() {
                                platform::open_url(&ctx, sec);
                            }
                        }
                    });
                    hint(
                        ui,
                        pal,
                        if primary_is_device {
                            "Copy the one-time code above, open the sign-in page, and enter it. Naron finishes automatically."
                        } else if primary_is_manual {
                            "After signing in, copy the code the page shows and paste it below."
                        } else {
                            "Sign in in the browser; Naron finishes the login automatically."
                        },
                    );
                }
                if !l.auth_logs.is_empty() {
                    pre(ui, pal, "auth-log", &l.auth_logs.clone(), 140.0, 12.0);
                }
                let l = &self.settings_live;
                if l.auth_running
                    && let Some(b) = l.auth_backend.filter(|b| *b != Backend::Local)
                {
                    let prompt = l.auth_prompt.clone();
                    // .auth-inline-form
                    inline_form(ui, |ui, w| {
                        if b == Backend::Claude
                            && let Some(p) = prompt.as_deref().filter(|p| *p != "code")
                        {
                            let label = match p {
                                "theme" => "Use default theme",
                                "method" => "Use Claude subscription",
                                _ => "Retry Claude sign-in",
                            };
                            if btn(ui, pal, Kind::Secondary, Size::Sm, None, label, true).clicked()
                            {
                                act = Some(("prompt", String::new()));
                            }
                        }
                        if !is_device_auth && (b != Backend::Claude || prompt.as_deref() == Some("code")) {
                            let send_w = btn_width(ui, Size::Sm, None, "Send");
                            let stop_w = btn_width(ui, Size::Sm, None, "Stop");
                            let field_w = (w - send_w - stop_w - 16.0).max(60.0);
                            let out = ui
                                .allocate_ui(vec2(field_w, 44.0), |ui| {
                                    input(
                                        ui,
                                        pal,
                                        fields_live,
                                        "auth-code",
                                        reply,
                                        "Paste auth code (if prompted)…",
                                        FieldKind::Secret,
                                        true,
                                    )
                                })
                                .inner;
                            let can = !reply.trim().is_empty();
                            if (btn(ui, pal, Kind::Secondary, Size::Sm, None, "Send", can)
                                .clicked()
                                || out.submitted)
                                && can
                            {
                                act = Some(("code", reply.trim().to_owned()));
                                reply.clear();
                            }
                        }
                        if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Stop", true).clicked() {
                            act = Some(("stop", String::new()));
                        }
                    });
                    let _ = b;
                }
            });
            if let Some((what, text)) = act {
                let b = self.settings_live.auth_backend.unwrap_or(Backend::Claude);
                match what {
                    "copy" => self.copy(&ctx, &text, "Sign-in link"),
                    "copy_code" => self.copy(&ctx, &text, "One-time code"),
                    "prompt" | "code" => {
                        self.settings_live.auth_prompt = None;
                        self.conn.send(request::auth_input(b, &text));
                    }
                    _ => {
                        self.settings_live.auth_running = false;
                        self.settings_live.auth_prompt = None;
                        self.settings_live.auth_device_code = None;
                        self.conn.send(request::auth_cancel(b));
                    }
                }
            }
        }
    }
}
