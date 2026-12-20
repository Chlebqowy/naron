//! Pairing with another device from its invitation: the request, the matching code and the
//! device's own token. Settings > Bridges draws it; nothing is saved before both sides confirmed.

use crate::settings::{self, BridgeTarget};
use naron_proto::pair::{PairClient, PairEvent};

pub(crate) struct PairingRequest {
    client: PairClient,
    target: settings::Pairing,
    /// The code both devices show, once the host has answered.
    pub code: Option<String>,
    /// The user confirmed the code here; the host may still have to.
    pub confirmed: bool,
}

impl PairingRequest {
    /// Contacts the host of an invitation link (one with an address and an invite).
    pub fn start(link: settings::Pairing, ctx: &egui::Context) -> Result<Self, String> {
        let mut target = BridgeTarget::pc();
        target.url = link.url.clone().unwrap_or_default();
        let repaint = ctx.clone();
        let client = PairClient::start(
            &target.ws_target().base_url,
            link.invite.as_deref().unwrap_or_default(),
            link.fingerprint.as_deref().unwrap_or_default(),
            move || repaint.request_repaint(),
        )?;
        Ok(Self { client, target: link, code: None, confirmed: false })
    }

    /// Takes the host's answers. `Some` ends the request: the linked device with its token, or why not.
    pub fn poll(&mut self) -> Option<Result<settings::Pairing, String>> {
        let mut outcome = None;
        for event in self.client.poll() {
            match event {
                PairEvent::Code(code) => self.code = Some(code),
                PairEvent::Linked(token) => {
                    outcome = Some(Ok(settings::Pairing { token: Some(token), invite: None, ..self.target.clone() }));
                }
                PairEvent::Error(error) => outcome = Some(Err(error)),
            }
        }
        outcome
    }

    /// Whether the code is there and waits for the user.
    pub fn can_confirm(&self) -> bool {
        self.code.is_some() && !self.confirmed
    }

    pub fn confirm(&mut self) {
        if self.can_confirm() {
            self.client.confirm();
            self.confirmed = true;
        }
    }
}
