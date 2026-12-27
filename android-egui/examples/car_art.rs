//! Draws each agent's nebula, planet and glass panels for Android Auto (Kotlin `CarArt.kt`), whose screens can
//! show pictures but not run egui:
//!
//! cargo run --example car_art -- /tmp/car
//! cd /tmp/car; R=<repo>/android/app/src/native/res/drawable-nodpi
//! for f in sky_*.png; do magick $f -quality 88 $R/car_${f%.png}.webp; done
//! for f in planet_*.png; do magick $f -gravity center -crop 392x392+0+0 +repage -quality 88 $R/car_${f%.png}.webp; done
//! for f in panel_*.png side_*.png; do magick $f -resize 60% -quality 90 $R/car_${f%.png}.webp; done
//!
//! Run it again when the planets, the backdrop or an agent's colours change.

use egui_kittest::Harness;
use naron_egui::backdrop::{Agent, Backdrop, Link};
use naron_egui::fx;
use naron_egui::planet;
use naron_egui::settings::{CustomPalette, ThemeMode};
use naron_egui::style::Palette;
use naron_proto::Backend;

/// The panels without their edges, which stretch differently.
const PANEL: egui::Vec2 = egui::vec2(461.0, 124.0);
const SIDE: egui::Vec2 = egui::vec2(330.0, 437.0);
const SKY: egui::Vec2 = egui::vec2(640.0, 400.0);
const PLANET: egui::Vec2 = egui::Vec2::splat(240.0);

fn main() -> Result<(), String> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).ok_or("where to?")?);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let agents = [
        (Agent::Claude, Backend::Claude),
        (Agent::Codex, Backend::Codex),
        (Agent::Agy, Backend::Agy),
        (Agent::Kimi, Backend::Kimi),
        (Agent::Local, Backend::Local),
    ];
    for (agent, backend) in agents {
        for (name, size) in [("sky", SKY), ("planet", PLANET), ("panel", PANEL), ("side", SIDE)] {
            let mut backdrop = Backdrop::new(agent, Link::Phone);
            backdrop.set_theme(ThemeMode::Dark, &CustomPalette::default(), true);
            let mut harness = Harness::builder().with_size(size).with_pixels_per_point(2.0).wgpu().build_ui(move |ui| {
                let pal = Palette::from_tokens(|i| backdrop.token(i));
                // Over the panel's own fill, so that the planet's picture stays see-through.
                let painter = ui.ctx().layer_painter(egui::LayerId::background());
                let screen = ui.ctx().content_rect();
                if name == "sky" {
                    backdrop.paint(ui.ctx(), &painter, screen);
                } else if name != "planet" {
                    let t = fx::Tokens::resolve(ThemeMode::Dark, &pal, None);
                    let fx = fx::Fx { time: 3.0, effects: naron_egui::Effects::Full, still: true };
                    let stops = [(0.0, t.glass_strong_grad[0]), (1.0, t.glass_strong_grad[1])];
                    fx::fill_rrect(&painter, screen, 0.0, fx::Fill::Linear(150.0, &stops));
                    if name == "side" {
                        fx::decor_blobs(&painter, screen, 0.0, fx::blob_colours(t.agent, t.fx.blob), fx);
                    }
                    fx::ribbons(&painter, screen, 0.0, t.agent, t.fx.ribbon, false, fx);
                    fx::sheen(&painter, screen, 0.0, t.agent, &t.fx, name == "side");
                } else {
                    planet::paint_at(&painter, screen.center(), 200.0, false, backend, &pal, [40.0, 200.0]);
                }
            });
            harness.run_steps(3);
            let image = harness.render()?;
            image.save(dir.join(format!("{name}_{}.png", backend.as_str()))).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
