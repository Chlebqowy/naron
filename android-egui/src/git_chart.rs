//! Git commit graph tab (`ViewTab::Git`): visualizes commit history using `naron_core::git_graph`
//! (adapted from `lusingander/serie`, MIT), displays the files changed in the last tapped commit
//! in a dedicated card at the top, and opens any changed file in the Editor's Diff viewer.

pub(crate) mod paint;

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use naron_core::git_graph::{FileChange, Graph, RefKind};
use naron_proto::{ClientEvent, ServerEvent, request};

use crate::connection::Status;
use crate::editor::{file_manager::ls_colors, leaf_name};
use crate::fonts::{Family, TextStyle, Weight};
use crate::forge::{View, view};
use crate::fx::{self, Fx};
use crate::layout;
use crate::platform;
use crate::style::{Icon, Palette, paint_icon};
use crate::terminal::{self, KeyLook, TuiKey};
use crate::theme::{self, Tone, fade};
use crate::NaronApp;

const MAX_COMMITS: usize = 250;
const ROW_H: f32 = 30.0;
const FILE_ROW_H: f32 = 28.0;
const TEXT_2XS: f32 = 10.5;

/// Payload ready to hand straight to the Editor's Diff viewer (`EditorMode::Diff`).
pub(crate) struct CommitDiffReady {
    pub full_path: String,
    pub old_label: String,
    pub new_label: String,
    pub old_content: String,
    pub new_content: String,
}

/// Which part of the Git tab holds the active row selection (selected, not widget-focused).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GitPane {
    #[default]
    Graph,
    Files,
}

#[derive(Default)]
pub struct GitChartState {
    pub graph: Option<Graph>,
    loaded_cwd: String,
    loading: bool,
    error: String,
    log_req: Option<u64>,
    pub pane: GitPane,
    pub selected_hash: Option<String>,
    pub selected_file: usize,
    reveal_commit: bool,
    reveal_file: bool,
    files_by_hash: HashMap<String, Vec<FileChange>>,
    files_loading: bool,
    files_error: String,
    files_req: Option<u64>,
    diff_req: Option<u64>,
    diff_loading_path: Option<String>,
    action_req: Option<u64>,
    git_busy: bool,
    syncing: bool,
    sync_error: Option<String>,
    demo: bool,
}

/// Events produced while ingesting bridge replies for the Git chart.
#[derive(Default)]
pub(crate) struct GitIngestOut {
    pub diff: Option<CommitDiffReady>,
    pub toast: Option<String>,
    pub refresh: bool,
}

impl GitChartState {
    fn can_sync(&self) -> bool {
        !self.demo && !self.loading && !self.git_busy && self.graph.is_some()
    }

    pub fn load_demo(&mut self) {
        let (graph, demo_files) = Graph::demo();
        let first = graph.commits.first().map(|c| c.hash.clone());
        self.loaded_cwd = graph.root.clone();
        self.graph = Some(graph);
        self.selected_hash = first;
        self.files_by_hash = demo_files.into_iter().collect();
        self.loading = false;
        self.error.clear();
        self.files_loading = false;
        self.files_error.clear();
        self.demo = true;
    }

    pub fn reset_for_connection(&mut self) {
        if self.demo {
            return;
        }
        *self = Self::default();
    }

    /// Processes bridge replies for `git:log`, `git:commit_files`, `git:file_diff`, and `git:checkout`.
    pub(crate) fn ingest(&mut self, events: &[ClientEvent]) -> GitIngestOut {
        let mut out = GitIngestOut::default();
        for ev in events {
            match ev {
                ClientEvent::Event { event: ServerEvent::Other { kind, value }, req_id } => {
                    if kind == "git:log" && self.log_req.is_some() && *req_id == self.log_req {
                        self.log_req = None;
                        self.loading = false;
                        match Graph::from_json(value) {
                            Ok(graph) => {
                                self.error.clear();
                                self.files_by_hash.clear();
                                self.files_error.clear();
                                self.files_loading = false;
                                self.files_req = None;
                                let keep = self
                                    .selected_hash
                                    .as_deref()
                                    .filter(|h| graph.row_of(h).is_some())
                                    .map(str::to_owned);
                                self.selected_hash =
                                    keep.or_else(|| graph.commits.first().map(|c| c.hash.clone()));
                                self.selected_file = 0;
                                self.graph = Some(graph);
                            }
                            Err(err) => {
                                self.graph = None;
                                self.selected_hash = None;
                                self.selected_file = 0;
                                self.pane = GitPane::Graph;
                                self.error = err;
                            }
                        }
                    } else if kind == "git:commit_files"
                        && self.files_req.is_some()
                        && *req_id == self.files_req
                    {
                        self.files_req = None;
                        self.files_loading = false;
                        if let Some(err) = value["error"].as_str().filter(|s| !s.is_empty()) {
                            self.files_error = err.to_owned();
                        } else if let Some(hash) = value["hash"].as_str() {
                            let files: Vec<FileChange> = value["files"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(FileChange::from_json)
                                .collect();
                            self.files_error.clear();
                            if self.selected_hash.as_deref() == Some(hash) {
                                self.selected_file =
                                    self.selected_file.min(files.len().saturating_sub(1));
                                if files.is_empty() {
                                    self.pane = GitPane::Graph;
                                }
                            }
                            self.files_by_hash.insert(hash.to_owned(), files);
                        }
                    } else if kind == "git:file_diff"
                        && self.diff_req.is_some()
                        && *req_id == self.diff_req
                    {
                        self.diff_req = None;
                        self.diff_loading_path = None;
                        if let Some(err) = value["error"].as_str().filter(|s| !s.is_empty()) {
                            out.toast = Some(err.to_owned());
                        } else {
                            out.diff = Some(CommitDiffReady {
                                full_path: value["fullPath"]
                                    .as_str()
                                    .or_else(|| value["path"].as_str())
                                    .unwrap_or_default()
                                    .to_owned(),
                                old_label: value["oldLabel"].as_str().unwrap_or("parent").to_owned(),
                                new_label: value["newLabel"].as_str().unwrap_or("commit").to_owned(),
                                old_content: value["oldContent"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .replace("\r\n", "\n"),
                                new_content: value["newContent"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .replace("\r\n", "\n"),
                            });
                        }
                    } else if (kind == "git:checkout" || kind == "git:sync")
                        && self.action_req.is_some()
                        && *req_id == self.action_req
                    {
                        self.action_req = None;
                        self.git_busy = false;
                        if value["ok"].as_bool().unwrap_or(false) {
                            let target = value["target"].as_str().unwrap_or("commit");
                            let shown = if target.len() > 12 && target.bytes().all(|b| b.is_ascii_hexdigit()) {
                                &target[..7]
                            } else {
                                target
                            };
                            out.toast = Some(if kind == "git:sync" { "Synced with origin".into() } else { format!("Checked out {shown}") });
                            out.refresh = true;
                        } else {
                            let err = value["error"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("Checkout failed");
                            if kind == "git:sync" {
                                self.sync_error = Some(err.to_owned());
                            } else {
                                out.toast = Some(err.to_owned());
                            }
                        }
                    }
                }
                ClientEvent::Event { event: ServerEvent::Error { message }, req_id } => {
                    if self.log_req.is_some() && *req_id == self.log_req {
                        self.log_req = None;
                        self.loading = false;
                        self.error = message.clone();
                    } else if self.files_req.is_some() && *req_id == self.files_req {
                        self.files_req = None;
                        self.files_loading = false;
                        self.files_error = message.clone();
                    } else if self.diff_req.is_some() && *req_id == self.diff_req {
                        self.diff_req = None;
                        self.diff_loading_path = None;
                        out.toast = Some(message.clone());
                    } else if self.action_req.is_some() && *req_id == self.action_req {
                        self.action_req = None;
                        self.git_busy = false;
                        if self.syncing {
                            self.sync_error = Some(message.clone());
                        } else {
                            out.toast = Some(message.clone());
                        }
                    }
                }
                ClientEvent::SendFailed { req_id } => {
                    if self.log_req == Some(*req_id) {
                        self.log_req = None;
                        self.loading = false;
                        self.error = "Could not reach bridge.".into();
                    } else if self.files_req == Some(*req_id) {
                        self.files_req = None;
                        self.files_loading = false;
                        self.files_error = "Could not reach bridge.".into();
                    } else if self.diff_req == Some(*req_id) {
                        self.diff_req = None;
                        self.diff_loading_path = None;
                        out.toast = Some("Could not reach bridge.".into());
                    } else if self.action_req == Some(*req_id) {
                        self.action_req = None;
                        self.git_busy = false;
                        out.toast = Some("Could not reach bridge.".into());
                    }
                }
                ClientEvent::State(naron_proto::ConnState::Disconnected { .. }) => {
                    self.log_req = None;
                    self.files_req = None;
                    self.diff_req = None;
                    self.action_req = None;
                    self.loading = false;
                    self.files_loading = false;
                    self.diff_loading_path = None;
                    self.git_busy = false;
                }
                _ => {}
            }
        }
        out
    }

    /// Toggles selection between the top changed-files card and the commit graph.
    pub fn toggle_pane(&mut self) {
        match self.pane {
            GitPane::Graph => {
                if self.selected_files_len() > 0 {
                    self.pane = GitPane::Files;
                    self.selected_file =
                        self.selected_file.min(self.selected_files_len().saturating_sub(1));
                    self.reveal_file = true;
                }
            }
            GitPane::Files => {
                self.pane = GitPane::Graph;
                self.reveal_commit = true;
            }
        }
    }

    pub fn selected_files_len(&self) -> usize {
        self.selected_hash
            .as_deref()
            .and_then(|h| self.files_by_hash.get(h))
            .map_or(0, Vec::len)
    }

    /// Moves selection in the commit graph by `delta` rows. Returns newly selected hash.
    pub fn move_selection(&mut self, delta: isize) -> Option<String> {
        let graph = self.graph.as_ref()?;
        if graph.commits.is_empty() {
            return None;
        }
        let cur = self
            .selected_hash
            .as_deref()
            .and_then(|h| graph.row_of(h))
            .unwrap_or(0);
        let next = (cur as isize + delta).clamp(0, graph.commits.len() as isize - 1) as usize;
        let hash = graph.commits[next].hash.clone();
        self.selected_hash = Some(hash.clone());
        self.selected_file = 0;
        self.reveal_commit = true;
        Some(hash)
    }

    /// Moves selection inside the top changed-files card by `delta` rows.
    pub fn move_file_selection(&mut self, delta: isize) {
        let len = self.selected_files_len();
        if len == 0 {
            return;
        }
        self.selected_file = (self.selected_file as isize + delta).clamp(0, len as isize - 1) as usize;
        self.reveal_file = true;
    }

    pub fn selected_file_entry(&self) -> Option<(String, FileChange)> {
        let hash = self.selected_hash.as_deref()?;
        let files = self.files_by_hash.get(hash)?;
        let file = files.get(self.selected_file.min(files.len().saturating_sub(1)))?;
        Some((hash.to_owned(), file.clone()))
    }

    /// Returns `(hash, local_branch_if_unique)` for checking out the selected commit.
    pub fn selected_checkout_target(&self) -> Option<(String, Option<String>)> {
        let graph = self.graph.as_ref()?;
        let hash = self.selected_hash.as_deref()?;
        let row = graph.row_of(hash)?;
        let local_branches: Vec<&str> = graph.refs[row]
            .iter()
            .filter(|r| r.kind == RefKind::Branch)
            .map(|r| r.name.as_str())
            .collect();
        let branch = (local_branches.len() == 1).then(|| local_branches[0].to_owned());
        Some((hash.to_owned(), branch))
    }
}

impl NaronApp {
    pub(crate) fn refresh_git_chart(&mut self) {
        if self.conn.is_demo() {
            if self.git_chart.graph.is_none() {
                self.git_chart.load_demo();
            }
            return;
        }
        if self.conn.status() != Status::Connected {
            return;
        }
        let Ok(cwd) = self.chart_cwd() else { return };
        self.git_chart.sync_error = None;
        self.git_chart.loaded_cwd = cwd.clone();
        self.git_chart.loading = true;
        self.git_chart.error.clear();
        let cwd_opt = (!cwd.is_empty()).then_some(cwd.as_str());
        self.git_chart.log_req = self.conn.send(request::git_log(cwd_opt, MAX_COMMITS));
        if self.git_chart.log_req.is_none() {
            self.git_chart.loading = false;
            self.git_chart.error = "Could not reach bridge.".into();
        }
    }

    pub(crate) fn request_commit_files(&mut self, hash: &str) {
        if self.git_chart.demo || self.git_chart.files_by_hash.contains_key(hash) {
            return;
        }
        if self.conn.status() != Status::Connected {
            return;
        }
        let cwd = self
            .git_chart
            .graph
            .as_ref()
            .map(|g| g.root.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(self.git_chart.loaded_cwd.as_str());
        let cwd_opt = (!cwd.is_empty()).then_some(cwd);
        self.git_chart.files_loading = true;
        self.git_chart.files_error.clear();
        self.git_chart.files_req = self.conn.send(request::git_commit_files(cwd_opt, hash));
        if self.git_chart.files_req.is_none() {
            self.git_chart.files_loading = false;
            self.git_chart.files_error = "Could not reach bridge.".into();
        }
    }

    pub(crate) fn request_commit_file_diff(&mut self, hash: &str, file: &FileChange) {
        if self.git_chart.demo {
            let old = "// Previous revision of this module\nfn render() {\n    paint_plain();\n}\n";
            let new = "// Updated revision with curved git lanes\nfn render() {\n    paint_curved_lanes();\n    paint_ref_badges();\n}\n";
            let short = hash.get(..7).unwrap_or(hash);
            self.open_commit_diff(
                &format!("{}/{}", self.git_chart.loaded_cwd, file.path),
                &format!("{short}^ (parent)"),
                short,
                old,
                new,
            );
            return;
        }
        if self.conn.status() != Status::Connected {
            self.toast("Connect to the bridge to inspect this diff");
            return;
        }
        let cwd = self
            .git_chart
            .graph
            .as_ref()
            .map(|g| g.root.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(self.git_chart.loaded_cwd.as_str());
        let cwd_opt = (!cwd.is_empty()).then_some(cwd);
        self.git_chart.diff_loading_path = Some(file.path.clone());
        self.git_chart.diff_req = self.conn.send(request::git_file_diff(
            cwd_opt,
            hash,
            &file.path,
            file.old_path.as_deref(),
        ));
        if self.git_chart.diff_req.is_none() {
            self.git_chart.diff_loading_path = None;
            self.toast("Could not reach bridge");
        }
    }

    pub(crate) fn copy_selected_commit_hash(&mut self, ctx: &egui::Context) {
        let Some(hash) = self.git_chart.selected_hash.clone() else {
            self.toast("No commit selected");
            return;
        };
        platform::copy_to_clipboard(ctx, &hash);
        let short = hash.get(..7).unwrap_or(&hash);
        self.toast(format!("Copied {short}"));
    }

    pub(crate) fn checkout_selected_commit(&mut self) {
        let Some((hash, branch)) = self.git_chart.selected_checkout_target() else {
            self.toast("No commit selected");
            return;
        };
        if self.git_chart.demo {
            let label = branch.clone().unwrap_or_else(|| hash.get(..7).unwrap_or(&hash).to_owned());
            if let Some(graph) = self.git_chart.graph.as_mut() {
                graph.head_hash = Some(hash);
                graph.head_branch = branch;
            }
            self.toast(format!("Checked out {label}"));
            return;
        }
        self.run_git_action(Some((hash, branch)));
    }

    pub(crate) fn sync_git_branch(&mut self) {
        if self.git_chart.can_sync() {
            self.run_git_action(None);
        }
    }

    fn run_git_action(&mut self, checkout: Option<(String, Option<String>)>) {
        if self.git_chart.git_busy { return; }
        if self.conn.status() != Status::Connected {
            self.toast("Connect to the bridge first");
            return;
        }
        let cwd = self
            .git_chart
            .graph
            .as_ref()
            .map(|g| g.root.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(self.git_chart.loaded_cwd.as_str());
        let cwd_opt = (!cwd.is_empty()).then_some(cwd);
        self.git_chart.sync_error = None;
        self.git_chart.syncing = checkout.is_none();
        self.git_chart.git_busy = true;
        self.git_chart.action_req =
            self.conn.send(match checkout {
                Some((hash, branch)) => request::git_checkout(cwd_opt, &hash, branch.as_deref()),
                None => request::git_sync(cwd_opt),
            });
        if self.git_chart.action_req.is_none() {
            self.git_chart.git_busy = false;
            self.toast("Could not reach bridge");
        }
    }

    pub(crate) fn git_chart_view(&mut self, ui: &mut Ui, pal: &Palette, live: bool) {
        if self.git_forge.forge.view != View::Chart {
            return self.forge_view(ui, pal, live);
        }
        let place = self.chart_cwd();
        let cwd = place.clone().unwrap_or_default();
        let needs_load = !self.git_chart.demo
            && place.is_ok()
            && self.conn.status() == Status::Connected
            && !self.git_chart.loading
            && (self.git_chart.graph.is_none() && self.git_chart.error.is_empty()
                || (!cwd.is_empty() && cwd != self.git_chart.loaded_cwd));
        if needs_load {
            self.refresh_git_chart();
        }
        if let Some(hash) = self.git_chart.selected_hash.clone()
            && !self.git_chart.files_by_hash.contains_key(&hash)
            && !self.git_chart.files_loading
            && self.git_chart.files_error.is_empty()
            && self.git_chart.graph.is_some()
        {
            self.request_commit_files(&hash);
        }

        let mut do_refresh = false;
        let mut do_copy_hash = false;
        let mut sync = false;
        let mut do_checkout = false;
        let mut clicked_commit: Option<String> = None;
        let mut clicked_file: Option<(usize, String, FileChange)> = None;

        let has_selected = self.git_chart.selected_hash.is_some();
        let branch_label = self
            .git_chart
            .graph
            .as_ref()
            .and_then(|g| g.head_branch.clone())
            .unwrap_or_else(|| "Git".into());
        let count_label = self
            .git_chart
            .graph
            .as_ref()
            .map(|g| format!("{} commits", g.commits.len()))
            .unwrap_or_default();

        self.with_forge(ui, pal, live, |app, ui, forge, kit| {
            terminal::toolbar(ui, "git-chart", terminal::KEY_H, 0.0, |ui| {
                view::mode_switch(ui, forge, kit);
                view::repo_key(ui, forge, kit);
                let _ = TuiKey::new(&branch_label, KeyLook::Agent)
                    .icon(Icon::Branch, 13.0)
                    .show(ui, pal);
                if TuiKey::new(
                    if app.git_chart.loading { "Loading…" } else { "Refresh" },
                    KeyLook::Tone(Tone::Read),
                )
                .icon(Icon::Refresh, 13.0)
                .enabled(!app.git_chart.loading)
                .show(ui, pal)
                .clicked()
                {
                    do_refresh = true;
                }
                let syncing = app.git_chart.git_busy && app.git_chart.syncing;
                sync = TuiKey::new(if syncing { "Syncing…" } else { "Sync" }, KeyLook::Tone(Tone::Read))
                    .enabled(app.git_chart.can_sync())
                    .show(ui, pal)
                    .on_hover_text("Pull then push the current branch to origin (fast-forward only, S)")
                    .clicked();
                if TuiKey::new(
                    if app.git_chart.git_busy && !syncing { "Checking out…" } else { "Checkout" },
                    KeyLook::Tone(Tone::Edit),
                )
                .icon(Icon::Check, 13.0)
                .enabled(has_selected && !app.git_chart.git_busy)
                .show(ui, pal)
                .on_hover_text("Checkout selected commit or branch (C)")
                .clicked()
                {
                    do_checkout = true;
                }
                if TuiKey::new("Copy hash", KeyLook::Tone(Tone::Read))
                    .icon(Icon::Copy, 13.0)
                    .enabled(has_selected)
                    .show(ui, pal)
                    .on_hover_text("Copy selected commit hash (Y)")
                    .clicked()
                {
                    do_copy_hash = true;
                }
                if !count_label.is_empty() {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(
                        TextStyle::web(Family::Mono, Weight::W500, theme::TEXT_XS)
                            .rich(&count_label)
                            .color(pal.text_muted),
                    ).extend());
                }
            }, |_| {});
            if forge.picker.is_some() {
                kit.gap(ui);
                view::repo_bar(ui, forge, kit);
            }
        });
        if let Some(error) = self.git_chart.sync_error.clone() {
            ui.label(&error);
            let backend = self.settings.agent;
            if TuiKey::new("Ask agent to rebase and sync", KeyLook::Agent)
                .enabled(self.conn.can_change_session() && self.pending_prompt.is_none()
                    && !self.settings.direct_api.is_ready(backend))
                .show(ui, pal)
                .on_hover_text("Start a new chat with a connected CLI agent")
                .clicked()
                && let Some(graph) = self.git_chart.graph.as_ref()
            {
                let root = graph.root.clone();
                let branch = graph.head_branch.as_deref().unwrap_or("(detached)");
                self.pending_prompt = Some((backend, format!("Git sync failed in {root:?} on branch {branch:?} ({error}). Verify the repository and current branch first. Preserve uncommitted work. Fetch origin, rebase local commits onto the matching origin branch if needed, then retry fast-forward pull and push to that branch. Never force push. Stop and ask if the branch changed, conflicts are ambiguous, or credentials are needed.")));
                self.new_session_at(backend, &root);
                self.composer_mode(ui.ctx());
                self.git_chart.sync_error = None;
            }
        }
        let compact = layout::is_compact(ui.ctx());
        let fx_clock = Fx::of(ui.ctx());
        let frost = self.backdrop.frost();
        ui.add_space(terminal::toolbar_gap(ui.ctx()));

        if self.conn.status() != Status::Connected && !self.git_chart.demo {
            self.git_empty_card(ui, pal, fx_clock, "Connect to a bridge to view Git history.");
            return;
        }
        if let Err(why) = place {
            self.git_empty_card(ui, pal, fx_clock, why);
            return;
        }
        if self.git_chart.loading && self.git_chart.graph.is_none() {
            self.git_empty_card(ui, pal, fx_clock, "Loading Git commit graph…");
            return;
        }
        if !self.git_chart.error.is_empty() && self.git_chart.graph.is_none() {
            let msg = self.git_chart.error.clone();
            self.git_empty_card(ui, pal, fx_clock, &msg);
            if do_refresh {
                self.refresh_git_chart();
            }
            return;
        }
        let Some(graph) = self.git_chart.graph.as_ref() else {
            self.git_empty_card(ui, pal, fx_clock, "No commits in this repository.");
            return;
        };

        let avail = ui.available_size();
        let gap = if compact { 6.0 } else { 10.0 };
        let pane = self.git_chart.pane;
        let selected_file = self.git_chart.selected_file;
        let reveal_file = std::mem::take(&mut self.git_chart.reveal_file);
        let reveal_commit = std::mem::take(&mut self.git_chart.reveal_commit);

        // 1. Separate top card: files changed in the last tapped/clicked commit.
        if let Some(sel_hash) = self.git_chart.selected_hash.as_deref()
            && let Some(row) = graph.row_of(sel_hash)
        {
            let commit = &graph.commits[row];
            let files = self.git_chart.files_by_hash.get(sel_hash);
            let max_panel_h = (avail.y * 0.34).clamp(96.0, 210.0);
            let files_count = files.map_or(0, Vec::len);
            let body_h = if self.git_chart.files_loading || !self.git_chart.files_error.is_empty() || files_count == 0 {
                34.0
            } else {
                (files_count as f32 * FILE_ROW_H + 6.0).min(max_panel_h - 38.0)
            };
            let card_h = (44.0 + body_h).min(max_panel_h);
            let (card_rect, _) = ui.allocate_exact_size(vec2(avail.x, card_h), Sense::hover());
            fx::work_surface(ui.painter(), card_rect, pal, frost, fx_clock);
            ui.scope_builder(egui::UiBuilder::new().max_rect(card_rect.shrink2(vec2(10.0, 6.0))), |ui| {
                // Header: short hash + subject + file count
                ui.horizontal(|ui| {
                    let hash_g = TextStyle::web(Family::Mono, Weight::W600, theme::TEXT_XS)
                        .galley(ui, commit.short_hash(), pal.ink);
                    let badge_w = hash_g.size().x + 10.0;
                    let (br, _) = ui.allocate_exact_size(vec2(badge_w, 20.0), Sense::hover());
                    ui.painter().rect(
                        br,
                        CornerRadius::same(6),
                        pal.soft(),
                        Stroke::new(1.0, fade(pal.agent[0], 0.42)),
                        StrokeKind::Inside,
                    );
                    ui.painter().galley(
                        pos2(br.left() + 5.0, br.center().y - hash_g.size().y * 0.5),
                        hash_g,
                        pal.ink,
                    );
                    ui.add_space(4.0);
                    let meta = if files.is_some() {
                        format!("{files_count} {}", if files_count == 1 { "file" } else { "files" })
                    } else if self.git_chart.files_loading {
                        "Loading…".into()
                    } else {
                        String::new()
                    };
                    let meta_g = TextStyle::web(Family::Mono, Weight::W500, TEXT_2XS)
                        .galley(ui, &meta, pal.text_muted);
                    let subj_w = (ui.available_width() - meta_g.size().x - 8.0).max(40.0);
                    let (sr, _) = ui.allocate_exact_size(vec2(subj_w, 20.0), Sense::hover());
                    let subj_g = TextStyle::web(Family::Sans, Weight::W600, theme::TEXT_XS)
                        .galley(ui, &commit.subject, pal.text);
                    ui.painter().with_clip_rect(sr).galley(
                        pos2(sr.left(), sr.center().y - subj_g.size().y * 0.5),
                        subj_g,
                        pal.text,
                    );
                    if !meta.is_empty() {
                        let (mr, _) = ui.allocate_exact_size(vec2(meta_g.size().x + 4.0, 20.0), Sense::hover());
                        ui.painter().galley(
                            pos2(mr.right() - meta_g.size().x, mr.center().y - meta_g.size().y * 0.5),
                            meta_g,
                            pal.text_muted,
                        );
                    }
                });
                ui.add_space(4.0);
                if self.git_chart.files_loading && files.is_none() {
                    ui.label(
                        TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS)
                            .rich("Loading changed files…")
                            .color(pal.text_muted),
                    );
                } else if !self.git_chart.files_error.is_empty() {
                    ui.label(
                        TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS)
                            .rich(&self.git_chart.files_error)
                            .color(pal.danger),
                    );
                } else if let Some(list) = files {
                    if list.is_empty() {
                        ui.label(
                            TextStyle::web(Family::Sans, Weight::W400, theme::TEXT_XS)
                                .rich("No file changes recorded for this commit.")
                                .color(pal.text_muted),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("git-commit-files")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (idx, file) in list.iter().enumerate() {
                                    let row_w = ui.available_width();
                                    let is_file_selected = pane == GitPane::Files && idx == selected_file;
                                    let (r, resp) =
                                        ui.allocate_exact_size(vec2(row_w, FILE_ROW_H), Sense::click());
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            is_file_selected,
                                            leaf_name(&file.path),
                                        )
                                    });
                                    if is_file_selected && reveal_file {
                                        ui.scroll_to_rect(r, None);
                                    }
                                    let loading_this = self
                                        .git_chart
                                        .diff_loading_path
                                        .as_deref()
                                        == Some(file.path.as_str());
                                    if is_file_selected {
                                        fx::selected_line::paint_selected_line(ui.painter(), r, pal, fx_clock, None);
                                    } else if resp.hovered() || loading_this {
                                        ui.painter().rect_filled(r, CornerRadius::same(7), pal.surface_hover);
                                    }
                                    paint_file_row(ui, r, file, loading_this, pal);
                                    if resp.on_hover_text("Open commit diff in Diff viewer").clicked() {
                                        clicked_file = Some((idx, sel_hash.to_owned(), file.clone()));
                                    }
                                }
                            });
                    }
                }
            });
            ui.add_space(gap);
        }

        // 2. Bottom work surface: virtualized Git commit graph.
        let graph_avail = ui.available_size();
        let (surf_rect, _) =
            ui.allocate_exact_size(vec2(graph_avail.x, graph_avail.y.max(80.0)), Sense::hover());
        fx::work_surface(ui.painter(), surf_rect, pal, frost, fx_clock);

        let lane_cols = (graph.max_pos_x + 1).clamp(1, 10);
        let graph_col_w = (lane_cols as f32 * paint::LANE_W + 8.0).min(surf_rect.width() * 0.42);
        let wide = surf_rect.width() >= 520.0;
        let selected_hash = self.git_chart.selected_hash.as_deref();
        let head_hash = graph.head_hash.as_deref();
        let head_branch = graph.head_branch.as_deref();

        ui.scope_builder(egui::UiBuilder::new().max_rect(surf_rect.shrink2(vec2(4.0, 4.0))), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("git-commit-graph")
                .auto_shrink([false, false])
                .show_rows(ui, ROW_H, graph.commits.len(), |ui, range| {
                    for row in range {
                        let commit = &graph.commits[row];
                        let is_selected = selected_hash == Some(commit.hash.as_str());
                        let is_head = head_hash == Some(commit.hash.as_str());
                        let (r, resp) = ui.allocate_exact_size(
                            vec2(ui.available_width(), ROW_H),
                            Sense::click(),
                        );
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                true,
                                is_selected,
                                commit.short_hash(),
                            )
                        });
                        if is_selected {
                            if pane == GitPane::Graph {
                                fx::selected_line::paint_selected_line(ui.painter(), r, pal, fx_clock, None);
                            } else {
                                ui.painter().rect_filled(r, CornerRadius::same(6), fade(pal.agent[0], 0.10));
                                let rail = Rect::from_min_size(r.min, vec2(2.0, r.height()));
                                ui.painter().rect_filled(rail, CornerRadius::same(1), fade(pal.agent[0], 0.45));
                            }
                            if reveal_commit {
                                ui.scroll_to_rect(r, None);
                            }
                        } else if resp.hovered() {
                            ui.painter().rect_filled(r, CornerRadius::same(6), pal.surface_hover);
                        }

                        let graph_rect = Rect::from_min_size(
                            pos2(r.left() + 6.0, r.top()),
                            vec2(graph_col_w, r.height()),
                        );
                        paint::paint_graph_cell(
                            ui.painter(),
                            graph_rect,
                            graph.pos_x[row],
                            &graph.edges[row],
                            commit,
                            is_head,
                            pal,
                        );

                        // Right of graph: refs, subject, short hash (+ author/date on wide screens)
                        let mut x = graph_rect.right() + 4.0;
                        let cy = r.center().y;
                        let right_meta = if wide {
                            format!("{}  {}  {}", commit.short_hash(), commit.author, commit.date)
                        } else {
                            commit.short_hash().to_owned()
                        };
                        let meta_g = TextStyle::web(Family::Mono, Weight::W400, TEXT_2XS)
                            .galley(ui, &right_meta, pal.text_muted);
                        let meta_w = meta_g.size().x + 14.0;
                        let content_right = (r.right() - meta_w).max(x + 24.0);

                        for git_ref in &graph.refs[row] {
                            let is_head_branch = head_branch == Some(git_ref.name.as_str());
                            let used = paint::paint_ref_badge(
                                ui,
                                x,
                                cy,
                                content_right,
                                git_ref,
                                is_head_branch,
                                pal,
                            );
                            if used == 0.0 {
                                break;
                            }
                            x += used;
                        }

                        if content_right > x + 12.0 {
                            let subj_rect = Rect::from_min_max(
                                pos2(x, r.top()),
                                pos2(content_right, r.bottom()),
                            );
                            let subj_g = TextStyle::web(
                                Family::Sans,
                                if is_selected { Weight::W600 } else { Weight::W400 },
                                theme::TEXT_SM,
                            )
                            .galley(ui, &commit.subject, if is_selected { pal.text } else { pal.text_secondary });
                            ui.painter().with_clip_rect(subj_rect).galley(
                                pos2(subj_rect.left(), cy - subj_g.size().y * 0.5),
                                subj_g,
                                pal.text,
                            );
                        }

                        ui.painter().galley(
                            pos2(r.right() - meta_g.size().x - 6.0, cy - meta_g.size().y * 0.5),
                            meta_g,
                            pal.text_muted,
                        );

                        if resp.clicked() {
                            clicked_commit = Some(commit.hash.clone());
                        }
                    }
                });
        });

        if do_refresh {
            self.refresh_git_chart();
        }
        if sync {
            self.sync_git_branch();
        }
        if do_checkout {
            self.checkout_selected_commit();
        }
        if do_copy_hash {
            self.copy_selected_commit_hash(ui.ctx());
        }
        if let Some(hash) = clicked_commit {
            self.git_chart.pane = GitPane::Graph;
            self.git_chart.selected_hash = Some(hash.clone());
            self.git_chart.selected_file = 0;
            self.git_chart.files_error.clear();
            self.request_commit_files(&hash);
        }
        if let Some((idx, hash, file)) = clicked_file {
            self.git_chart.pane = GitPane::Files;
            self.git_chart.selected_file = idx;
            self.request_commit_file_diff(&hash, &file);
        }
    }

    fn git_empty_card(&self, ui: &mut Ui, pal: &Palette, fx_clock: Fx, message: &str) {
        let avail = ui.available_size();
        let (r, _) = ui.allocate_exact_size(vec2(avail.x, avail.y.max(120.0)), Sense::hover());
        fx::work_surface(ui.painter(), r, pal, self.backdrop.frost(), fx_clock);
        let g = TextStyle::web(Family::Sans, Weight::W500, theme::TEXT_SM)
            .galley(ui, message, pal.text_muted);
        ui.painter().galley(r.center() - g.size() * 0.5, g, pal.text_muted);
    }
}

pub(crate) fn paint_file_row(
    ui: &Ui,
    r: Rect,
    file: &FileChange,
    loading: bool,
    pal: &Palette,
) {
    let cy = r.center().y;
    let p = ui.painter();
    let (badge_col, badge_txt) = match file.status.as_str() {
        "A" => (pal.success, "A"),
        "D" => (pal.danger, "D"),
        "R" => (pal.tone(Tone::Read), "R"),
        "C" => (pal.tone(Tone::Read), "C"),
        _ => (pal.warning, "M"),
    };
    let badge_rect = Rect::from_min_size(pos2(r.left() + 4.0, cy - 9.0), vec2(18.0, 18.0));
    p.rect(
        badge_rect,
        CornerRadius::same(5),
        fade(badge_col, 0.16),
        Stroke::new(1.0, fade(badge_col, 0.42)),
        StrokeKind::Inside,
    );
    let bg = TextStyle::web(Family::Mono, Weight::W600, TEXT_2XS).galley(ui, badge_txt, badge_col);
    p.galley(badge_rect.center() - bg.size() * 0.5, bg, badge_col);

    // Right side: +add -del counts (or "Opening…")
    let mut right = r.right() - 6.0;
    if loading {
        let g = TextStyle::web(Family::Sans, Weight::W500, TEXT_2XS).galley(ui, "Opening…", pal.ink);
        right -= g.size().x;
        p.galley(pos2(right, cy - g.size().y * 0.5), g, pal.ink);
        right -= 8.0;
    } else {
        if let Some(del) = file.deletions
            && del > 0
        {
            let txt = format!("-{del}");
            let g = TextStyle::web(Family::Mono, Weight::W500, TEXT_2XS).galley(ui, &txt, pal.danger);
            right -= g.size().x;
            p.galley(pos2(right, cy - g.size().y * 0.5), g, pal.danger);
            right -= 6.0;
        }
        if let Some(add) = file.additions
            && add > 0
        {
            let txt = format!("+{add}");
            let g = TextStyle::web(Family::Mono, Weight::W500, TEXT_2XS).galley(ui, &txt, pal.success);
            right -= g.size().x;
            p.galley(pos2(right, cy - g.size().y * 0.5), g, pal.success);
            right -= 8.0;
        }
    }

    let name = leaf_name(&file.path);
    let dir = file.path.rsplit_once('/').map_or("", |(d, _)| d);
    let name_col: Color32 = ls_colors::filename(name, pal).unwrap_or(pal.text);
    let icon_x = badge_rect.right() + 10.0;
    paint_icon(p, Icon::File, pos2(icon_x, cy), 12.0, pal.text_muted);

    let text_left = icon_x + 10.0;
    let text_rect = Rect::from_min_max(pos2(text_left, r.top()), pos2(right.max(text_left), r.bottom()));
    let name_g = TextStyle::web(Family::Mono, Weight::W600, theme::TEXT_XS).galley(ui, name, name_col);
    let name_w = name_g.size().x;
    p.with_clip_rect(text_rect).galley(
        pos2(text_left, cy - name_g.size().y * 0.5),
        name_g,
        name_col,
    );
    if !dir.is_empty() && text_left + name_w + 8.0 < text_rect.right() {
        let dir_g = TextStyle::web(Family::Mono, Weight::W400, TEXT_2XS).galley(ui, dir, pal.text_muted);
        p.with_clip_rect(text_rect).galley(
            pos2(text_left + name_w + 8.0, cy - dir_g.size().y * 0.5),
            dir_g,
            pal.text_muted,
        );
    }
}
