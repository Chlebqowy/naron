use crate::{
    style::Palette,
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

    pub fn show(&mut self, ui: &mut egui::Ui, safe: egui::Rect, p: &Palette) {
        ui.scope_builder(egui::UiBuilder::new().max_rect(safe.shrink(16.)), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("Naron Premium");
                let t = now();
                ui.label(match self.until {
                    0 => "Preview · No active plan".into(),
                    u64::MAX => "Lifetime access".into(),
                    end if end <= t => "Gift expired".into(),
                    end => {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs(
                                (end - t).min(60),
                            ));
                        format!("Gift active · {} days left", (end - t).div_ceil(86400))
                    }
                });
                ui.add_space(16.);
                if self.until != u64::MAX {
                    style::card(ui, p, None, |ui| {
                        ui.label("Test checkout · No real charges");
                        for (title, url) in [
                            ("$3 / month", option_env!("NARON_MONTHLY_URL")),
                            ("$60 lifetime", option_env!("NARON_LIFETIME_URL")),
                        ] {
                            let link =
                                url.filter(|u| u.starts_with("https://buy.stripe.com/test_"));
                            if style::button(
                                ui,
                                ButtonKind::Secondary,
                                None,
                                title,
                                p,
                                link.is_some(),
                            )
                            .clicked()
                                && let Some(url) = link
                            {
                                crate::platform::open_url(ui.ctx(), url);
                            }
                        }
                    });
                    ui.add_space(12.);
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
                            self.message = self.redeem(PUBLIC).err().unwrap_or("Gift activated");
                        }
                        if PUBLIC.is_empty() {
                            ui.label("Issuer not configured");
                        }
                    });
                }
                ui.label(self.message);
                self.closed =
                    style::button(ui, ButtonKind::Ghost, None, "Close preview", p, true).clicked();
            });
        });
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
