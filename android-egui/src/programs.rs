//! Linux programs and scripts from Files or another app, in the Shell tab. The host marks what it
//! can run (`fileEntry` in `bridge/server.mjs`); on Termux its `naron-run` shell function starts
//! them, including regular glibc builds.

use crate::terminal::shell_tabs::Started;
use crate::editor::leaf_name;
use crate::{NaronApp, ViewTab};

/// What starts `path` in the host's shell, or `None` when it can't be typed on one line.
fn command(platform: &str, path: &str) -> Option<String> {
    if path.chars().any(char::is_control) {
        return None;
    }
    let quoted = format!("'{}'", path.replace('\'', r"'\''"));
    Some(if platform == "android" { format!("naron-run {quoted}") } else { quoted })
}

impl NaronApp {
    /// Runs the program in a shell tab of its own, or with `start` off only types the command
    /// there, for the user to add arguments and send.
    pub(crate) fn run_program(&mut self, path: &str, start: bool) {
        if !self.conn.has_feature("programs") {
            self.toast("Update the bridge to run programs from here");
            return;
        }
        let platform = self.conn.hello.as_ref().map_or("", |hello| hello.platform.as_str());
        let Some(command) = command(platform, path) else {
            self.toast("This program's name has characters Naron can't type");
            return;
        };
        let name = leaf_name(path);
        let dir = path.rfind('/').map_or(".", |cut| &path[..cut.max(1)]);
        let supports_extra = self.conn.hello.as_ref().is_some_and(|hello| hello.multiple_shells);
        self.show_agent_tui = false;
        self.active_tab = ViewTab::Shell;
        if !start {
            self.shells.type_command(dir, &command, supports_extra);
        } else if self.shells.run_task(name, dir, &command, supports_extra) == Started::Busy {
            self.toast(format!("{name} is still running"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_quoted_for_the_shell() {
        assert_eq!(command("android", "/sdcard/My App").as_deref(), Some("naron-run '/sdcard/My App'"));
        assert_eq!(command("linux", "/opt/it's; rm").as_deref(), Some(r"'/opt/it'\''s; rm'"));
        assert_eq!(command("android", "/a\nreboot"), None);
        assert_eq!(command("android", "/a\u{1b}[A"), None);
    }

    #[test]
    fn another_apps_program_is_typed_but_not_started() {
        let mut app = NaronApp::for_tests();
        app.conn.hello = Some(naron_proto::event::Hello {
            platform: "android".into(),
            multiple_shells: true,
            features: vec!["programs".into()],
            ..Default::default()
        });
        app.run_program("/sdcard/Download/tool", false);
        assert!(app.active_tab == ViewTab::Shell);
        let (terminal, ..) = app.shells.active(true);
        assert_eq!(terminal.typed(), ("naron-run '/sdcard/Download/tool'", None));
    }
}
