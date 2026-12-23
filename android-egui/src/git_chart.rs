//! Git commit graph tab (`ViewTab::Git`): visualizes commit history using `naron_core::git_graph`
//! (adapted from `lusingander/serie`, MIT), displays the files changed in the last tapped commit
//! in a dedicated card at the top, and opens any changed file in the Editor's Diff viewer.

pub(crate) mod paint;

use std::collections::HashMap;

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use naron_core::git_graph::{FileChange, Graph};
use naron_proto::{ClientEvent, ServerEvent, request};

use crate::connection::Status;
use crate::editor::{file_manager::ls_colors, leaf_name};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
use crate::layout;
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

#[derive(Default)]
pub struct GitChartState {
    pub graph: Option<Graph>,
    loaded_cwd: String,
    loading: bool,
    error: String,
    log_req: Option<u64>,
    pub selected_hash: Option<String>,
    files_by_hash: HashMap<String, Vec<FileChange>>,
    files_loading: bool,
    files_error: String,
    files_req: Option<u64>,
    diff_req: Option<u64>,
    diff_loading_path: Option<String>,
    demo: bool,
}

impl GitChartState {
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

    /// Processes bridge replies for `git:log`, `git:commit_files`, and `git:file_diff`.
    pub fn ingest(&mut self, events: &[ClientEvent]) -> (Option<CommitDiffReady>, Option<String>) {
        let mut ready = None;
        let mut toast = None;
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
                                // Keep prior selection if still present, else default to top commit.
                                let keep = self
                                    .selected_hash
                                    .as_deref()
                                    .filter(|h| graph.row_of(h).is_some())
                                    .map(str::to_owned);
                                self.selected_hash =
                                    keep.or_else(|| graph.commits.first().map(|c| c.hash.clone()));
                                self.graph = Some(graph);
                            }
                            Err(err) => {
                                self.graph = None;
                                self.selected_hash = None;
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
                            self.files_by_hash.insert(hash.to_owned(), files);
                        }
                    } else if kind == "git:file_diff"
                        && self.diff_req.is_some()
                        && *req_id == self.diff_req
                    {
                        self.diff_req = None;
                        self.diff_loading_path = None;
                        if let Some(err) = value["error"].as_str().filter(|s| !s.is_empty()) {
                            toast = Some(err.to_owned());
                        } else {
                            ready = Some(CommitDiffReady {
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
                        toast = Some(message.clone());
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
                        toast = Some("Could not reach bridge.".into());
                    }
                }
                ClientEvent::State(naron_proto::ConnState::Disconnected { .. }) => {
                    self.log_req = None;
                    self.files_req = None;
                    self.diff_req = None;
                    self.loading = false;
                    self.files_loading = false;
                    self.diff_loading_path = None;
                }
                _ => {}
            }
        }
        (ready, toast)
    }

    /// Moves selection by `delta` rows (-1 = up, +1 = down). Returns newly selected hash.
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
        Some(hash)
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
        let cwd = self.current_cwd();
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

    pub(crate) fn git_chart_view(&mut self, ui: &mut Ui, pal: &Palette) {
        let cwd = self.current_cwd();
        let needs_load = !self.git_chart.demo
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
        let mut clicked_commit: Option<String> = None;
        let mut clicked_file: Option<(String, FileChange)> = None;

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

        terminal::toolbar(ui, "git-chart", terminal::KEY_H, 0.0, |ui| {
            let _ = TuiKey::new(&branch_label, KeyLook::Agent)
                .icon(Icon::Branch, 13.0)
                .show(ui, pal);
            if TuiKey::new(
                if self.git_chart.loading { "Loading…" } else { "Refresh" },
                KeyLook::Tone(Tone::Read),
            )
            .icon(Icon::Refresh, 13.0)
            .enabled(!self.git_chart.loading)
            .show(ui, pal)
            .clicked()
            {
                do_refresh = true;
            }
            if !count_label.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    TextStyle::web(Family::Mono, Weight::W500, theme::TEXT_XS)
                        .rich(&count_label)
                        .color(pal.text_muted),
                );
            }
        }, |_| {});
        let compact = layout::is_compact(ui.ctx());
        let fx_clock = Fx::of(ui.ctx());
        let frost = self.backdrop.frost();
        ui.add_space(terminal::toolbar_gap(ui.ctx()));

        if self.conn.status() != Status::Connected && !self.git_chart.demo {
            self.git_empty_card(ui, pal, fx_clock, "Connect to a bridge to view Git history.");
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
                                for file in list {
                                    let row_w = ui.available_width();
                                    let (r, resp) =
                                        ui.allocate_exact_size(vec2(row_w, FILE_ROW_H), Sense::click());
                                    resp.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            leaf_name(&file.path),
                                        )
                                    });
                                    let loading_this = self
                                        .git_chart
                                        .diff_loading_path
                                        .as_deref()
                                        == Some(file.path.as_str());
                                    if resp.hovered() || loading_this {
                                        ui.painter().rect_filled(r, CornerRadius::same(7), pal.surface_hover);
                                    }
                                    paint_file_row(ui, r, file, loading_this, pal);
                                    if resp.on_hover_text("Open commit diff in Diff viewer").clicked() {
                                        clicked_file = Some((sel_hash.to_owned(), file.clone()));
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
                            fx::selected_line::paint_selected_line(ui.painter(), r, pal, fx_clock, None);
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
        if let Some(hash) = clicked_commit {
            self.git_chart.selected_hash = Some(hash.clone());
            self.git_chart.files_error.clear();
            self.request_commit_files(&hash);
        }
        if let Some((hash, file)) = clicked_file {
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

fn paint_file_row(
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
