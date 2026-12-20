mod agent;
mod aurora;
pub(crate) mod backdrop;
mod burst;
mod draw;
mod eclipse;
mod gift;
mod headline;
mod spectrum;
use crate::{
    fonts::{Weight, display},
    fx::Fx,
    style::Icon,
    style::{self, ButtonKind},
    text_field::{self, FieldKind, TextFieldOptions},
};
use data_encoding::BASE64URL_NOPAD as B64;
use ring::signature::{ED25519, UnparsedPublicKey};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn verify(token: &str, public: &str, now: u64) -> Result<u64, &'static str> {
    let invalid = "Invalid gift key";
    if token.len() > 200 {
        return Err(invalid);
    }
    let (body, sig) = token.rsplit_once('.').ok_or(invalid)?;
    let decode = |s: &str| B64.decode(s.as_bytes()).map_err(|_| invalid);
    UnparsedPublicKey::new(&ED25519, decode(public)?)
        .verify(body.as_bytes(), &decode(sig)?)
        .map_err(|_| invalid)?;
    let mut fields = body.split('.');
    if fields.next() != Some("naron1") {
        return Err(invalid);
    }
    let end = fields
        .next()
        .ok_or(invalid)?
        .parse::<u64>()
        .map_err(|_| invalid)?;
    if end == 0 {
        Ok(u64::MAX)
    } else if end <= now {
        Err("Gift key expired")
    } else {
        Ok(end)
    }
}

#[derive(Default)]
pub struct Preview {
    pub closed: bool,
    pending: Option<agent::Request>,
    expanded: bool,
    activated: Option<burst::Burst>,
    file: Option<PathBuf>,
    input: String,
    until: u64,
    message: &'static str,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
const PUBLIC: &str = match option_env!("NARON_PUBLIC_KEY") {
    Some(key) => key,
    None => "",
};

impl Preview {
    pub fn load(dir: Option<&Path>) -> Self {
        let file = dir.map(|d| d.join("premium-preview.key"));
        let mut state = Self {
            file,
            ..Default::default()
        };
        if let Some(key) = state.file.as_ref().and_then(|p| fs::read_to_string(p).ok()) {
            match verify(&key, PUBLIC, now()) {
                Ok(end) => state.until = end,
                Err(e) => state.message = e,
            }
        }
        state
    }

    fn redeem(&mut self, public: &str) -> Result<(), &'static str> {
        let key = self.input.trim();
        let end = verify(key, public, now())?;
        if end <= self.until {
            return Err("Current access lasts as long or longer");
        }
        if let Some(file) = &self.file {
            let tmp = file.with_extension("tmp");
            fs::create_dir_all(file.parent().unwrap())
                .and_then(|_| fs::write(&tmp, key))
                .and_then(|_| fs::rename(tmp, file))
                .map_err(|_| "Could not save key")?;
        }
        self.until = end;
        self.input.clear();
        Ok(())
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }
    /// The plan status label and whether a plan is active at `t`.
    fn status(&self, t: u64) -> (String, bool) {
        let label = match self.until {
            0 => "PREVIEW · NO ACTIVE PLAN".into(),
            u64::MAX => "LIFETIME ACCESS".into(),
            end if end <= t => "GIFT EXPIRED".into(),
            end => format!("GIFT ACTIVE · {} DAYS LEFT", (end - t).div_ceil(86400)),
        };
        (label, self.until > t)
    }
    fn activate(&mut self, ctx: &egui::Context, chat: bool) {
        self.message = match self.redeem(PUBLIC) {
            Ok(()) => {
                self.expanded = false;
                let fx = Fx::of(ctx);
                let lead = if chat { burst::FLIGHT } else { burst::GATHER };
                self.activated = fx.full().then_some(burst::Burst {
                    start: fx.deco() + lead,
                    chat,
                });
                "Gift activated"
            }
            Err(e) => e,
        };
        ctx.request_repaint();
    }
    pub fn show(&mut self, ui: &mut egui::Ui, safe: egui::Rect) {
        let p = &backdrop::palette();
        let ctx = ui.ctx().clone();
        style::apply_visuals(&ctx, p, false);
        crate::fonts::set_mode(&ctx, crate::settings::FontMode::default());
        ui.reset_style();
        let t = now();
        let (status, active) = self.status(t);
        if active && self.until != u64::MAX {
            ctx.request_repaint_after(std::time::Duration::from_secs((self.until - t).min(60)));
        }
        let burst = self.activated.filter(|b| !b.chat);
        let since = burst.and_then(|b| b.since(Fx::of(&ctx)));
        let ignited = active && since.is_none_or(|s| s >= 0.);
        let lit =
            ctx.animate_value_with_time(egui::Id::unique("premium lit"), ignited as u8 as f32, 0.6);
        let under = ctx.layer_painter(egui::LayerId::background());
        let mood = backdrop::Mood::Hero;
        backdrop::paint(&under, ctx.content_rect(), mood, burst::surge(since));
        let slot = under.add(egui::Shape::Noop);
        let mut hero = safe.center_top();
        ui.scope_builder(egui::UiBuilder::new().max_rect(safe.shrink(16.)), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let top = ui.cursor().min;
                hero = eclipse::paint(ui, p, lit, burst::flare(since));
                ui.vertical_centered(|ui| {
                    let sweep = since.filter(|s| (0.0..1.4).contains(s)).map(|s| s / 1.4);
                    headline::title(ui, "Naron Premium", p, sweep);
                    ui.add_space(6.);
                    let pop = since.map_or(0., |s| (s - 0.3) / 0.8);
                    headline::status(ui, p, &status, active, pop);
                });
                ui.add_space(16.);
                style::card(ui, p, None, |ui| {
                    style::field_label(ui, "WHAT’S INCLUDED");
                    ui.add_space(5.);
                    for line in [
                        "Lorem ipsum dolor sit amet",
                        "Consectetur adipiscing elit",
                        "Sed do eiusmod tempor",
                    ] {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui
                                .allocate_exact_size(egui::Vec2::splat(16.), egui::Sense::hover());
                            style::paint_icon(ui.painter(), Icon::Check, rect.center(), 14., p.ink);
                            ui.label(line);
                        });
                    }
                });
                ui.add_space(12.);
                if self.until != u64::MAX {
                    ui.columns(2, |cols| {
                        for (idx, (title, price, url)) in [
                            ("Monthly", "$3", option_env!("NARON_MONTHLY_URL")),
                            ("Lifetime", "$60", option_env!("NARON_LIFETIME_URL")),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let ui = &mut cols[idx];
                            let best = idx == 1;
                            let card = ui.scope(|ui| {
                                style::card(ui, p, best.then_some(p.agent[1]), |ui| {
                                    ui.vertical_centered(|ui| {
                                        style::field_label(ui, title);
                                        ui.label(
                                            egui::RichText::new(price)
                                                .font(display(Weight::W700, 27.))
                                                .color(p.text),
                                        );
                                        ui.label(if idx == 0 { "Per month" } else { "Pay once" });
                                        let link = url.filter(|u| {
                                            u.starts_with("https://buy.stripe.com/test_")
                                        });
                                        if let Some(url) = link
                                            && style::button(
                                                ui,
                                                if best {
                                                    ButtonKind::Primary
                                                } else {
                                                    ButtonKind::Secondary
                                                },
                                                None,
                                                "Select",
                                                p,
                                                true,
                                            )
                                            .clicked()
                                        {
                                            crate::platform::open_url(ui.ctx(), url);
                                        }
                                    });
                                })
                            });
                            if best {
                                let spin = Fx::of(ui.ctx()).deco() as f32 * 40.;
                                crate::fx::gradient_border(
                                    ui.painter(),
                                    card.response.rect,
                                    p.corners.card,
                                    1.5,
                                    spin,
                                    &[
                                        (0., p.agent[1]),
                                        (0.45, crate::style::alpha(p.agent[2], 0.35)),
                                        (1., p.agent[0]),
                                    ],
                                );
                            }
                        }
                    });
                    ui.add_space(6.);
                    ui.vertical_centered(|ui| {
                        ui.small("Preview only · No real charges");
                    });
                    ui.add_space(8.);
                    if style::button(
                        ui,
                        ButtonKind::Secondary,
                        Some(if self.expanded {
                            Icon::ChevronUp
                        } else {
                            Icon::ChevronDown
                        }),
                        "Redeem a gift key",
                        p,
                        true,
                    )
                    .clicked()
                    {
                        self.expanded = !self.expanded;
                        if self.expanded {
                            ui.scroll_to_cursor(Some(egui::Align::Min));
                        }
                    }
                    if self.expanded {
                        style::card(ui, p, None, |ui| {
                            let label = ui.label("Gift key");
                            style::field_box(ui, false, p, |ui| {
                                text_field::text_field(
                                    ui,
                                    "premium-key",
                                    &mut self.input,
                                    &TextFieldOptions {
                                        kind: FieldKind::Secret,
                                        hint: "Paste your key",
                                        ..Default::default()
                                    },
                                )
                                .response
                                .labelled_by(label.id);
                            });
                            if style::button(
                                ui,
                                ButtonKind::Primary,
                                None,
                                "Redeem",
                                p,
                                !self.input.trim().is_empty() && !PUBLIC.is_empty(),
                            )
                            .clicked()
                            {
                                self.activate(ui.ctx(), false);
                                if !self.expanded {
                                    ui.scroll_to_rect(
                                        egui::Rect::from_min_size(top, egui::Vec2::ZERO),
                                        Some(egui::Align::Min),
                                    );
                                }
                            }
                            if PUBLIC.is_empty() {
                                ui.label("Issuer not configured");
                            }
                        });
                    }
                }
                ui.add_space(12.);
                ui.vertical_centered(|ui| {
                    if !self.message.is_empty() {
                        let ok = self.message == "Gift activated";
                        ui.label(egui::RichText::new(self.message).color(if ok {
                            p.ink
                        } else {
                            p.danger
                        }));
                        ui.add_space(4.);
                    }
                    self.closed =
                        style::button(ui, ButtonKind::Ghost, None, "Close preview", p, true)
                            .clicked();
                });
            });
        });
        if let (Some(b), Some(s)) = (burst, since) {
            under.set(slot, egui::Shape::Vec(burst::behind(&ctx, p, hero, s)));
            let top =
                egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("premium burst"));
            burst::above(&ctx.layer_painter(top), p, hero, 1., b, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn signed_grants() {
        let key = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let public = B64.encode(key.public_key().as_ref());
        let issue = |end: u64| {
            let body = format!("naron1.{end}.id");
            format!("{body}.{}", B64.encode(key.sign(body.as_bytes()).as_ref()))
        };
        let token = issue(123);
        assert_eq!(verify(&token, &public, 122), Ok(123));
        assert!(verify(&token, &public, 123).is_err());
        assert!(verify(&token.replace("123", "0"), &public, 122).is_err());
        for bad in ["", "broken", &"x".repeat(201)] {
            assert!(verify(bad, &public, 0).is_err());
        }
        let file = std::env::temp_dir().join(format!("naron-test-{}.key", std::process::id()));
        let mut state = Preview {
            input: issue(0),
            file: Some(file.clone()),
            ..Default::default()
        };
        state.redeem(&public).unwrap();
        state.input = issue(now() + 600);
        assert!(state.redeem(&public).is_err());
        assert_eq!(
            verify(&fs::read_to_string(&file).unwrap(), &public, now()),
            Ok(u64::MAX)
        );
        fs::remove_file(file).unwrap();
    }
}
