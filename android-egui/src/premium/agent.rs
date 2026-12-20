use super::{PUBLIC, Preview, now, verify};
use ring::rand::{SecureRandom, SystemRandom};
use std::time::{Duration, Instant};

pub(super) struct Request {
    session: String,
    key: String,
    reply: String,
    start: Instant,
}
impl Preview {
    pub fn prepare(
        &mut self,
        text: String,
        session: Option<&str>,
        busy: bool,
    ) -> Result<String, &'static str> {
        self.pending = None;
        let Some(key) = text.trim().strip_prefix("Redeem my gift key ") else {
            if text.contains("naron1.") {
                return Err("Use Redeem my gift key followed by the key");
            }
            return Ok(text);
        };
        let key = key.trim();
        verify(key, PUBLIC, now())?;
        let session = session.ok_or("Open an existing chat to redeem a gift")?;
        if busy {
            return Err("Wait for the current response before redeeming");
        }
        let mut bytes = [0; 16];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| "Could not start redemption")?;
        let reply = format!("NARON-REDEEM-{}", data_encoding::HEXLOWER.encode(&bytes));
        let prompt = format!(
            "I requested local Naron Premium gift redemption. Reply with exactly the following code and nothing else. Do not use tools.\n{reply}"
        );
        self.pending = Some(Request {
            session: session.into(),
            key: key.into(),
            reply,
            start: Instant::now(),
        });
        Ok(prompt)
    }
    /// Redeems the pending gift once its session's final reply matches, returning the
    /// outcome for the chat to show. The celebration plays over the chat ([`Preview::overlay`]).
    pub fn poll(
        &mut self,
        session: Option<&str>,
        reply: Option<&str>,
        ctx: &egui::Context,
    ) -> Option<&'static str> {
        let req = self.pending.as_ref()?;
        if Some(req.session.as_str()) != session || req.start.elapsed() > Duration::from_secs(120) {
            self.pending = None;
            return None;
        }
        if reply.map(str::trim) != Some(req.reply.as_str()) {
            return None;
        }
        self.input = self.pending.take().unwrap().key;
        self.activate(ctx, true);
        Some(self.message)
    }
}

#[cfg(all(test, not(target_os = "android")))]
#[test]
#[ignore = "requires a test issuer and a graphics adapter"]
fn capture_redemptions() {
    use egui_kittest::Harness;
    let key = std::env::var("NARON_TEST_GIFT").unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("NARON_CAPTURE_DIR").unwrap());
    for chat in [false, true] {
        let mut context = None;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(360., 720.))
            .with_step_dt(1. / 24.)
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .with_render_cursor(false)
            .wgpu()
            .build_eframe(|cc| {
                context = Some(cc.egui_ctx.clone());
                crate::NaronApp::with_settings(cc, Default::default(), None)
            });
        let ctx = context.unwrap();
        harness.run_steps(8);
        let name = if chat { "chat" } else { "manual" };
        harness
            .render()
            .unwrap()
            .save(dir.join(format!("{name}-idle.png")))
            .unwrap();
        let state = &mut harness.state_mut().premium;
        if chat {
            state.closed = true;
            let prompt = state
                .prepare(format!("Redeem my gift key {key}"), Some("test"), false)
                .unwrap();
            assert!(!prompt.contains(&key));
            let reply = prompt.lines().last().unwrap();
            assert_eq!(state.poll(Some("test"), Some("wrong"), &ctx), None);
            assert_eq!(
                state.poll(Some("test"), Some(reply), &ctx),
                Some("Gift activated")
            );
            assert!(state.closed);
            assert!(state.pending.is_none());
            assert_eq!(state.poll(Some("test"), Some(reply), &ctx), None);
        } else {
            state.input = key.clone();
            state.activate(&ctx, false);
        }
        assert_eq!(state.message, "Gift activated");
        assert!(state.activated.is_some());
        for i in 0..120 {
            harness.step();
            harness
                .render()
                .unwrap()
                .save(dir.join(format!("{name}-{i:03}.png")))
                .unwrap();
        }
    }
}

#[cfg(test)]
#[test]
fn unsolicited_and_mistyped_requests_do_not_redeem() {
    let mut state = Preview {
        closed: true,
        ..Default::default()
    };
    assert_eq!(
        state.prepare("hello".into(), Some("a"), false).unwrap(),
        "hello"
    );
    assert!(
        state
            .prepare("redeeem naron1.invalid".into(), Some("a"), false)
            .is_err()
    );
    assert!(
        state
            .prepare("Redeem my gift key invalid".into(), Some("a"), false)
            .is_err()
    );
    let ctx = egui::Context::default();
    state.poll(Some("a"), Some("NARON-REDEEM-fake"), &ctx);
    assert!(state.closed);
    for expired in [true, false] {
        state.pending = Some(Request {
            session: "a".into(),
            reply: "test".into(),
            key: String::new(),
            start: Instant::now() - Duration::from_secs(if expired { 121 } else { 0 }),
        });
        state.poll(Some(if expired { "a" } else { "b" }), Some("test"), &ctx);
        assert!(state.closed && state.pending.is_none());
    }
}
