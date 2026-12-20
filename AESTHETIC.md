# Naron look and feel

Naron uses the deep-space palette established by its original interface. A low, soft nebula, sparse stars, and a faint orbit arc sit behind glass panels. The agent sets the accent ramp. The current theme sets text, surface, border, and semantic colours, including light and OLED palettes and the user’s custom palette.

- Use Inter for body text and controls, Space Grotesk for headings, and JetBrains Mono for paths, code, and the terminal. System font mode follows the device’s typography. Keep composer text at the same size and wrap it the same way during overlays.
- Start Files, Editor, and Shell with the same 30-point row of rounded pills and a 12-point gap above the bordered work surface. Selected files, source lines, and shell lines share the leading accent rail, gradient, and horizontally centred halo. Use muted text for secondary details and reserve solid accent fills for primary actions or active controls.
- Use the shared composer glass and send control for chat and terminal input. Reuse the composer edge for the editor status bar. Keep frost subtle behind files, source code, and terminal cells so text contrast stays readable.
- Full effects use smooth palette transitions, shaded glass, and a slow selected-line shimmer. Fast effects apply colour changes immediately and keep decorative loops still. Give popovers stable labels and use the same rise and fade on entry.

The native reference is `android-egui/src/theme.rs` for colours and tokens, `fonts.rs` for typography, `style.rs` for controls, and `fx.rs` for surfaces and motion.

Premium-only screens use the Premium backdrop and palette instead (`android-egui/src/premium/backdrop.rs`): light from above and aurora curtains flowing through every agent's colours, deliberately unlike the regular single-agent sky. Use `Mood::Calm` behind dense content.
