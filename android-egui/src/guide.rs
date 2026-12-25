//! Numbered setup steps (the Termux card, the PC bridge guide) in one shared style.

use crate::fonts::{Family, TextStyle, Weight};
use crate::style::{ButtonKind, Icon, Palette, button};
use crate::theme;

/// One run of text in a step.
#[derive(Clone, Copy)]
pub(crate) enum Span<'a> {
    Text(&'a str),
    Strong(&'a str),
    Code(&'a str),
}

/// Where Naron Testing offers to set up Termux.
pub(crate) const TESTING_BRIDGE: &str = "This is the Naron Testing bridge, not Naron's. It has its own folders and port, and Naron's bridge stays as it is.";

/// Optional Android settings for phones that still close Termux (it already holds a wake lock).
pub(crate) const KEEP_RUNNING_TIP: &str = "Optional, if the bridge stops while the phone is locked: set Termux's battery usage to Unrestricted, allow its background activity, and on Android 14+ turn on \"Disable child process restrictions\" in Developer options. Uses more battery.";

/// A numbered step list `width` wide, first number `first`.
pub(crate) fn step_list(ui: &mut egui::Ui, pal: &Palette, width: f32, first: u32, steps: &[&[Span]]) {
    let body = TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS).line_height(1.5);
    let strong = TextStyle::web(Family::Sans, Weight::W600, theme::TEXT_XS).line_height(1.5);
    let code = TextStyle::web(Family::Mono, Weight::W400, 11.0).line_height(1.45);
    let text_w = (width - 22.0).max(80.0);
    for (i, spans) in steps.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(strong.rich(format!("{}.", first + i as u32)).color(pal.text_muted));
            let mut job = egui::text::LayoutJob::default();
            job.wrap.max_width = text_w;
            for span in *spans {
                let (text, fmt) = match *span {
                    Span::Text(t) => (t, body.format(pal.text_secondary)),
                    Span::Strong(t) => (t, strong.format(pal.text)),
                    Span::Code(t) => (t, code.format(pal.ink)),
                };
                job.append(text, 0.0, fmt);
            }
            let g = ui.fonts_mut(|f| f.layout_job(job));
            let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
            ui.painter().galley(r.min, g, pal.text_secondary);
        });
    }
}

/// How to run Naron's bridge on a PC and connect to it. `in_settings`: shown above the PC's
/// fields in Settings > Bridges (else on the connection card, which points there).
pub(crate) fn pc_bridge_steps(ui: &mut egui::Ui, pal: &Palette, width: f32, in_settings: bool) {
    use Span::*;
    let where_: &[Span] = if in_settings {
        &[Text("It prints a QR code and a pairing link. Paste the link into "), Strong("Quick pair"), Text(" below and tap "), Strong("Apply"), Text(", confirm the code on both devices, or use Guided setup to scan the QR code.")]
    } else {
        &[Text("It prints a QR code and a pairing link. Paste the link into "), Strong("Quick pair"), Text(" in "), Strong("Bridge settings"), Text(" and tap "), Strong("Apply"), Text(", then confirm the code on both devices.")]
    };
    step_list(
        ui,
        pal,
        width,
        1,
        &[
            &[
                Text("On the PC, install "),
                Strong("Node.js 20 or newer"),
                Text(" and the agent CLIs you want (Claude Code, Codex, Antigravity), and sign in to them there."),
            ],
            &[Text("Get Naron's "), Code("bridge"), Text(" folder (from the Naron release or the source) and open a terminal in it.")],
            &[
                Text("Windows: run "),
                Code("powershell -ExecutionPolicy Bypass -File start-pc.ps1"),
                Text(". Linux or macOS: run "),
                Code("npm install"),
                Text(", then "),
                Code("node server.mjs --lan --print-pairing --token <a long random token>"),
                Text("."),
            ],
            where_,
            &[
                Text("Phone and PC must reach each other: the same Wi-Fi, or a private network such as Tailscale. "),
                Text("Don't expose the bridge to the internet; the token is its only lock."),
            ],
        ],
    );
}

/// The manual Termux steps with the command to paste, in a box `width` wide. `this_phone`: Naron
/// can run the setup itself. Returns whether Copy was tapped.
pub(crate) fn termux_setup_steps(ui: &mut egui::Ui, pal: &Palette, width: f32, this_phone: bool) -> bool {
    use Span::*;
    let tone = pal.tone(theme::Tone::Edit);
    let inner_w = (width - 24.0).max(120.0);
    let mut copy = false;
    egui::Frame::new()
        .fill(theme::mix(tone, 0.08, pal.surface))
        .stroke(egui::Stroke::new(1.0, theme::mix(tone, 0.35, pal.border)))
        .corner_radius(pal.corners.control as u8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(TextStyle::web(Family::Sans, Weight::W600, theme::TEXT_XS).rich("First time on this phone? Set up Termux once:").color(pal.text));
            step_list(ui, pal, inner_w, 1, &[
                &[Text("Install "), Strong("Termux from F-Droid"), Text(" or its GitHub releases (not Google Play) and open it once.")],
                &[Text("In Termux, paste this to let Naron run its setup there:")],
            ]);
            // Indented code block + compact Copy button
            let code_box_w = (inner_w - 16.0).max(80.0);
            let code_text_w = (code_box_w - 16.0).max(60.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(code_box_w);
                    ui.set_max_width(code_box_w);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    egui::Frame::new()
                        .fill(pal.code_bg)
                        .stroke(egui::Stroke::new(1.0, pal.border))
                        .corner_radius(6)
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(code_text_w);
                            ui.set_max_width(code_text_w);
                            let code = TextStyle::web(Family::Mono, Weight::W400, 11.0).line_height(1.45).format(pal.text);
                            let mut job = egui::text::LayoutJob::single_section(crate::TERMUX_ALLOW_CMD.to_owned(), code);
                            job.wrap.max_width = code_text_w;
                            job.wrap.break_anywhere = true;
                            ui.label(job);
                        });
                    copy = button(ui, ButtonKind::Secondary, Some(Icon::Copy), "Copy", pal, true).clicked();
                });
            });
            let step3: &[Span] = if this_phone {
                &[Text("Tap "), Strong("Set up Termux"), Text(". Termux opens and installs the bridge (a few minutes), then come back. Later Naron updates sync it automatically.")]
            } else {
                &[Text("Copy Naron's "), Code("bridge/"), Text(" folder to the phone and run "), Code("bash termux-setup.sh"), Text(" from it in Termux.")]
            };
            step_list(ui, pal, inner_w, 3, &[
                step3,
                &[Text("The setup also asks once for access to your files, so agents can reach them (you can deny).")],
                &[Text(KEEP_RUNNING_TIP)],
            ]);
            if this_phone && crate::platform::is_testing() {
                ui.label(TextStyle::web(Family::Sans, Weight::W600, theme::TEXT_XS).rich(TESTING_BRIDGE).color(pal.text));
            }
        });
    copy
}
