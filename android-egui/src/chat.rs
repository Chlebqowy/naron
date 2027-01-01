//! Selected session history, live updates and transcript rendering (Z4 U3).
//! Styled 1:1 against `web/src/components/ChatView.tsx` and `web/src/styles.css`.

#[path = "chat_files.rs"]
pub(crate) mod files;

use crate::chat_fold::{self, FoldBadge, FoldDefaults, FoldPill};
use crate::chat_select::{ChatSelection, MessageKey, SelectableOptions};
use crate::chat_subagents::{self, SubagentVisibility, ToolPartition};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, BoxShadow, Corners, Fill, Fx};
use crate::look::{BubbleAlign, BubbleShape, BubbleStyle};
use crate::icons::{Icon, paint_icon};
use crate::style::{self, Palette};
use crate::text_field::{TextFieldOptions, text_field};
use crate::theme::{self, TEXT_SM, TEXT_XS, Tone};
use crate::{connection::{Connection, Status}, markdown, platform};
use egui::{Color32, CornerRadius, Id, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use naron_proto::{Backend, ChatMessage, ChatModel, ClientEvent, ConnState, Role, ServerEvent, SessionMeta, ToolCallItem, ToolStatus, request, types::Usage};
use std::time::{Duration, Instant};

const HISTORY_TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Default)]
enum HistoryState {
    #[default]
    Needed,
    Requested {
        id: u64,
        started: Instant,
    },
    Failed(String),
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileOpenMode {
    Default,
    Visual,
}

#[derive(Debug, Clone)]
pub struct FileOpenRequest {
    pub path: String,
    pub mode: FileOpenMode,
}

#[derive(Debug, Default)]
pub(crate) struct ChatOutput {
    pub open_file: Option<FileOpenRequest>,
    pub copied: bool,
    pub queue_change: Option<serde_json::Value>,
    pub queue_edit_expired: bool,
}

struct QueueEdit {
    id: String,
    text: String,
    focus: bool,
}

#[derive(Default)]
pub(crate) struct Chat {
    /// Conversation mode's message, and whether to scroll to it.
    pub(crate) cursor: Option<usize>,
    pub(crate) reveal_cursor: bool,
    /// A keyboard fold of one message: (index, `Some(open)` or toggle).
    pub(crate) fold: Option<(usize, Option<bool>)>,
    /// Limits `fold` to one header (see [`THINKING_FOLD`]); every header otherwise.
    pub(crate) fold_only: Option<&'static str>,
    origin: u64,
    model: Option<ChatModel>,
    history: HistoryState,
    markdown: Vec<Option<RenderedMessage>>,
    selection: ChatSelection,
    queue_edit: Option<QueueEdit>,
}

/// Id salt of a message's thinking pill.
pub(crate) const THINKING_FOLD: &str = "thinking-open";

struct RenderedMessage {
    source: String,
    highlight: bool,
    theme_key: (Color32, Color32, bool, u32),
    blocks: Vec<markdown::Block>,
}

impl RenderedMessage {
    fn blocks_for<'a>(
        slot: &'a mut Option<Self>,
        source: &str,
        highlight: bool,
        pal: &Palette,
    ) -> &'a [markdown::Block] {
        let theme_key = (pal.text, pal.ink, pal.light, platform::font_scale().to_bits());
        if slot.as_ref().is_some_and(|cached| {
            cached.source != source || cached.highlight != highlight || cached.theme_key != theme_key
        }) {
            *slot = None;
        }
        let cached = slot.get_or_insert_with(|| Self {
            source: source.to_owned(),
            highlight,
            theme_key,
            blocks: markdown::parse(source, highlight, pal),
        });
        &cached.blocks
    }
}

impl Chat {
    pub(crate) fn sync(
        &mut self,
        conn: &Connection,
        selected: Option<&SessionMeta>,
        direct_history: Option<ServerEvent>,
        events: &[ClientEvent],
        ctx: &egui::Context,
    ) {
        let id = selected.map(|session| session.id.as_str());
        let is_direct = id.is_some_and(crate::direct_chat::is_direct_session);
        let scratch = id.is_none() && self.origin == conn.origin && self.model.as_ref().is_some_and(|m| m.session_id.is_empty());
        if !scratch && (self.origin != conn.origin || self.model.as_ref().map(|model| model.session_id.as_str()) != id) {
            self.origin = conn.origin;
            self.model = selected.map(|session| {
                let mut model = ChatModel::new(&session.id);
                model.backend = session.backend();
                model.usage = session.usage.clone();
                if let Some(hello) = &conn.hello {
                    model.permissions = hello.pending_permissions.iter().filter(|p| p.session_id == session.id).cloned().collect();
                }
                if is_direct
                    && let Some(hist) = direct_history.as_ref()
                {
                    model.apply(hist);
                }
                model
            });
            self.history = if is_direct { HistoryState::Ready } else { HistoryState::Needed };
            self.markdown.clear();
            self.selection.clear();
            self.queue_edit = None;
        }

        let Some(model) = self.model.as_mut() else { return };
        // A single ordered drain per frame. The bridge appends updates before broadcasting;
        // a snapshot replaces preceding updates and the events after it extend that snapshot.
        for event in events {
            match event {
                ClientEvent::State(ConnState::Connecting | ConnState::Disconnected { .. }) => {
                    if !is_direct {
                        self.history = HistoryState::Needed;
                        model.finish_stream();
                    }
                }
                ClientEvent::Event { event: history @ ServerEvent::History { session_id, .. }, req_id }
                    if self.history.matches(*req_id) && session_id == &model.session_id =>
                {
                    model.apply(history);
                    self.history = HistoryState::Ready;
                    self.markdown.clear();
                }
                ClientEvent::Event { event: ServerEvent::History { .. }, .. } => {}
                ClientEvent::Event { event: ServerEvent::Error { message }, req_id } if self.history.matches(*req_id) => {
                    self.history =
                        HistoryState::Failed(if message.is_empty() { "The bridge couldn’t load chat history".into() } else { message.clone() });
                }
                ClientEvent::SendFailed { req_id } if self.history.matches(Some(*req_id)) => {
                    self.history = HistoryState::Failed("Couldn’t request chat history".into());
                }
                ClientEvent::Event { event, .. } => {
                    if let ServerEvent::Hello(hello) = event {
                        self.history = HistoryState::Needed;
                        if let Some(session) = hello.sessions.iter().find(|s| s.id == model.session_id) {
                            model.usage = session.usage.clone();
                        }
                    }
                    model.apply(event);
                }
                _ => {}
            }
        }

        if let HistoryState::Requested { started, .. } = self.history {
            let remaining = HISTORY_TIMEOUT.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                self.history = HistoryState::Failed("The bridge didn’t respond with chat history".into());
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
        if !is_direct
            && matches!(self.history, HistoryState::Needed)
            && conn.status() == Status::Connected
            && conn.hello.is_some()
            && let Some(id) = conn.send(request::history(&model.session_id))
        {
            self.history = HistoryState::Requested { id, started: Instant::now() };
            ctx.request_repaint_after(HISTORY_TIMEOUT);
        }
    }

    /// demo: the chat of `session_id` as if these events had come from a bridge.
    pub(crate) fn demo_load(&mut self, origin: u64, session_id: &str, backend: Backend, usage: Option<Usage>, events: &[ServerEvent]) {
        let mut model = ChatModel::new(session_id);
        model.backend = backend;
        model.usage = usage;
        for ev in events {
            model.apply(ev);
        }
        self.origin = origin;
        self.model = Some(model);
        self.history = HistoryState::Ready;
        self.markdown.clear();
        self.selection.clear();
    }

    pub(crate) fn showing_session(&self, origin: u64, id: &str) -> bool {
        self.origin == origin && self.model.as_ref().is_some_and(|m| m.session_id == id)
    }

    pub(crate) fn messages(&self) -> &[ChatMessage] {
        self.model.as_ref().map_or(&[], |model| model.messages.as_slice())
    }

    pub(crate) fn message_count(&self) -> usize {
        self.model.as_ref().map_or(0, |m| m.messages.len())
    }

    pub(crate) fn message_text(&self, index: usize) -> Option<&str> {
        self.model.as_ref()?.messages.get(index).map(|m| m.text.as_str())
    }

    pub(crate) fn last_reply(&self) -> Option<&str> {
        let messages = &self.model.as_ref()?.messages;
        messages.iter().rev().find(|m| m.role == Role::Assistant && !m.text.is_empty()).map(|m| m.text.as_str())
    }

    /// The prompts of this conversation, oldest first.
    pub(crate) fn sent_texts(&self) -> Vec<&str> {
        let messages = self.model.iter().flat_map(|m| &m.messages);
        messages.filter(|m| m.role == Role::User).map(|m| m.text.as_str()).collect()
    }

    pub(crate) fn has_messages(&self) -> bool {
        self.model.as_ref().is_some_and(|model| !model.messages.is_empty() || !model.queued.is_empty())
    }

    pub(crate) fn needs_feedback(&self) -> bool {
        self.model.is_some() && !matches!(self.history, HistoryState::Ready)
    }

    pub(crate) fn is_streaming(&self) -> bool {
        self.model.as_ref().is_some_and(|m| m.streaming)
    }

    /// Whether `session_id` is the chat shown here and its turn is running.
    pub(crate) fn is_streaming_session(&self, session_id: &str) -> bool {
        self.model.as_ref().is_some_and(|m| m.streaming && m.session_id == session_id)
    }

    /// Texts still waiting in the queue, oldest first (Stop hands them back to the composer).
    pub(crate) fn queued_texts(&self) -> Vec<String> {
        self.model.as_ref().map(|m| m.queued.iter().map(|q| q.text.clone()).collect()).unwrap_or_default()
    }

    pub(crate) fn usage(&self) -> Option<&Usage> {
        self.model.as_ref().and_then(|m| m.usage.as_ref())
    }

    pub(crate) fn active_permission(&self) -> Option<&naron_proto::Permission> {
        self.model.as_ref().and_then(|m| m.permissions.first())
    }

    pub(crate) fn resolve_permission(&mut self, rpc_id: &serde_json::Value) {
        if let Some(model) = self.model.as_mut() {
            model.permissions.retain(|p| &p.rpc_id != rpc_id);
        }
    }

    pub(crate) fn attach_new_session(&mut self, origin: u64, session_id: &str, backend: Backend) {
        self.origin = origin;
        let mut model = ChatModel::new(session_id);
        model.backend = backend;
        self.model = Some(model);
        self.history = HistoryState::Ready;
        self.markdown.clear();
        self.selection.clear();
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection.clear();
    }

    pub(crate) fn send_optimistic(&mut self, origin: u64, session_id: &str, backend: Backend, text: &str) {
        if self.origin != origin || self.model.as_ref().map(|m| m.session_id.as_str()) != Some(session_id) {
            self.attach_new_session(origin, session_id, backend);
        }
        if let Some(model) = self.model.as_mut() {
            model.send(text);
        }
    }

    pub(crate) fn fail_prompt(&mut self, message: &str) {
        if let Some(model) = self.model.as_mut() {
            model.fail(message);
        }
    }

    pub(crate) fn finish_stream(&mut self) {
        if let Some(model) = self.model.as_mut() {
            model.finish_stream();
        }
    }

    pub(crate) fn clear(&mut self) {
        if let Some(model) = self.model.as_mut() {
            model.clear();
        }
        self.markdown.clear();
        self.selection.clear();
    }

    pub(crate) fn push_local_command(&mut self, origin: u64, backend: Backend, label: &str) -> usize {
        if self.model.is_none() {
            self.origin = origin;
            let mut model = ChatModel::new("");
            model.backend = backend;
            self.model = Some(model);
            self.history = HistoryState::Ready;
        }
        self.model.as_mut().expect("ensured").push_local_command(label)
    }

    pub(crate) fn finish_local_command(&mut self, index: usize, text: String, error: Option<String>) {
        if let Some(model) = self.model.as_mut() {
            model.finish_local_command(index, text, error);
            if let Some(slot) = self.markdown.get_mut(index) {
                *slot = None;
            }
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        connected: bool,
        allow_selection_overlay: bool,
        fold: FoldDefaults,
    ) -> ChatOutput {
        let Some(model) = &self.model else {
            self.selection.clear();
            return ChatOutput::default();
        };
        let mut open_file = None;
        let mut queue_change = None;
        let queue_edit_expired = self.queue_edit.as_ref().is_some_and(|edit| {
            connected && !model.queue_edit_ids.iter().flatten().any(|id| id == &edit.id)
        });
        if queue_edit_expired {
            self.queue_edit = None;
        }
        let fx_clock = Fx::of(ui.ctx());
        let viewport_rect = ui.available_rect_before_wrap();
        self.selection.begin_frame(viewport_rect);

        // Center column up to 820px like `.chat-shell` on wide/landscape viewports
        let avail_w = ui.available_width();
        let col_w = avail_w.min(820.0);
        let side_pad = ((avail_w - col_w) * 0.5).max(0.0);

        let mut retry_history = false;
        let id = ("transcript", self.origin, &model.session_id);
        let scroll_position = ui.make_persistent_id(id);
        let near_end = ui.ctx().data(|data| data.get_temp::<bool>(scroll_position)).unwrap_or(true);
        let mut jump = false;

        let compact = crate::layout::is_compact(ui.ctx());
        let output = egui::ScrollArea::vertical()
            .id_salt(id)
            .stick_to_bottom(true)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: (side_pad + 16.0).round() as i8,
                        right: (side_pad + 16.0).round() as i8,
                        top: if compact { 6 } else { 12 },
                        bottom: if compact { 8 } else { 16 },
                    })
                    .show(ui, |ui| {
                        ui.set_width((col_w - 32.0).max(120.0));
                        ui.spacing_mut().item_spacing = vec2(8.0, if compact { 10.0 } else { 16.0 });

                        if connected {
                            match &self.history {
                                HistoryState::Needed | HistoryState::Requested { .. } => {
                                    ui.horizontal(|ui| {
                                        let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                        fx::spinner(ui.painter(), r.center(), 14.0, pal.border_strong, pal.agent[0], fx_clock);
                                        let g = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS)
                                            .galley(ui, "Loading conversation…", pal.text_muted);
                                        let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                        ui.painter().galley(tr.min, g, pal.text_muted);
                                    });
                                }
                                HistoryState::Failed(error) => {
                                    style::card(ui, pal, Some(pal.danger), |ui| {
                                        let g = TextStyle::web(Family::Sans, Weight::W500, TEXT_XS)
                                            .galley_wrapped(ui, error, pal.danger, ui.available_width());
                                        let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                                        ui.painter().galley(tr.min, g, pal.danger);
                                        ui.add_space(6.0);
                                        if style::button(ui, style::ButtonKind::Secondary, Some(Icon::Refresh), "Retry history", pal, true).clicked() {
                                            retry_history = true;
                                        }
                                    });
                                }
                                HistoryState::Ready => {}
                            }
                        }

                        // Compact native usage pill + Jump to latest row
                        if model.usage.is_some() || !near_end {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                                if let Some(usage) = &model.usage {
                                    usage_pill(ui, pal, usage);
                                }
                                if !near_end
                                    && (style::Chip {
                                        icon: Some(Icon::ChevronDown),
                                        dot: None,
                                        text: "Jump to latest",
                                        fg: pal.ink,
                                        bg: pal.soft(),
                                        border: pal.line(),
                                        max_width: 180.0,
                                    })
                                    .show(ui)
                                    .clicked()
                                {
                                    jump = true;
                                }
                            });
                        }

                        // .steps-card
                        if !model.steps.is_empty() {
                            step_checklist(ui, pal, &model.steps, fx_clock);
                        }

                        // .message-list (gap 24pt in portrait, 14pt in landscape)
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = if compact { 14.0 } else { 24.0 };
                            self.markdown.resize_with(model.messages.len(), || None);
                            for (index, message) in model.messages.iter().enumerate() {
                                ui.push_id(index, |ui| {
                                    let fold_key = self.fold.filter(|f| f.0 == index).map(|f| f.1);
                                    crate::keyboard::set_fold_request(ui.ctx(), fold_key, self.fold_only);
                                    let on = self.cursor == Some(index);
                                    let reveal = on && std::mem::take(&mut self.reveal_cursor);
                                    let req = crate::keyboard::cursor_row(ui, pal, "chat", on, reveal, |ui| message_view(
                                        ui,
                                        pal,
                                        message,
                                        model,
                                        connected,
                                        fx_clock,
                                        MessageKey::Sent(index),
                                        &mut self.markdown[index],
                                        &mut self.selection,
                                        fold,
                                    ));
                                    if let Some(req) = req {
                                        open_file = Some(req);
                                    }
                                    if fold_key.is_some() {
                                        self.fold = None;
                                        self.fold_only = None;
                                        crate::keyboard::set_fold_request(ui.ctx(), None, None);
                                        ui.ctx().request_repaint();
                                    }
                                });
                            }
                            for (q_idx, message) in model.queued.iter().enumerate() {
                                let edit_id = model.queue_edit_ids.get(q_idx).and_then(Option::as_deref);
                                ui.push_id(("queued", edit_id, edit_id.is_none().then_some(q_idx)), |ui| {
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 4.0;
                                        if connected && allow_selection_overlay
                                            && let Some(edit) = self.queue_edit.as_mut().filter(|edit| Some(edit.id.as_str()) == edit_id)
                                        {
                                            let options = TextFieldOptions {
                                                hint: "Queued message",
                                                multiline: true,
                                                request_focus: std::mem::take(&mut edit.focus),
                                                min_rows: 2,
                                                max_rows: 6,
                                                text_colour: pal.text,
                                                hint_colour: pal.text_muted,
                                                accent: pal.accent,
                                                ..Default::default()
                                            };
                                            style::field_box(ui, true, pal, |ui| {
                                                text_field(ui, "queue-editor", &mut edit.text, &options);
                                            });
                                            let (save, cancel) = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                let save = ui.add_enabled(!edit.text.trim().is_empty(), egui::Button::new("Save").min_size(vec2(44.0, 44.0))).clicked();
                                                let cancel = ui.add(egui::Button::new("Cancel").min_size(vec2(44.0, 44.0))).clicked();
                                                (save, cancel)
                                            }).inner;
                                            if save {
                                                queue_change = Some(request::edit_queued(&model.session_id, &edit.id, &edit.text));
                                            }
                                            if save || cancel {
                                                self.queue_edit = None;
                                            }
                                        } else {
                                            show_user_message(ui, pal, message, MessageKey::Queued(q_idx), &mut self.selection);
                                            let q_layout = if pal.surface_style.bubble_align == BubbleAlign::Left {
                                                egui::Layout::left_to_right(egui::Align::Center)
                                            } else {
                                                egui::Layout::right_to_left(egui::Align::Center)
                                            };
                                            ui.with_layout(q_layout, |ui| {
                                                if let Some(id) = edit_id.filter(|_| connected && allow_selection_overlay)
                                                    && ui.add_enabled(self.queue_edit.is_none(), egui::Button::new("Edit").min_size(vec2(44.0, 44.0))).clicked()
                                                {
                                                    self.queue_edit = Some(QueueEdit { id: id.into(), text: message.text.clone(), focus: true });
                                                    self.selection.clear();
                                                    ui.ctx().request_repaint();
                                                }
                                                ui.label(egui::RichText::new("Queued").size(11.0).color(pal.text_muted));
                                            });
                                        }
                                    });
                                });
                            }
                        });

                        crate::keyboard::scroll_here(ui);
                        if jump {
                            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                        }
                    });
            });

        if retry_history {
            self.history = HistoryState::Needed;
            ui.ctx().request_repaint();
        }
        let near_end = output.content_size.y - output.state.clamped_offset().y - output.inner_rect.height() <= 24.0;
        ui.ctx().data_mut(|data| data.insert_temp(scroll_position, near_end));
        let sel_out = self.selection.finish_frame(ui.ctx(), pal, allow_selection_overlay);
        ChatOutput { open_file, copied: sel_out.copied, queue_change, queue_edit_expired }
    }
}

impl HistoryState {
    fn matches(&self, request: Option<u64>) -> bool {
        matches!(self, Self::Requested { id, .. } if request == Some(*id))
    }
}

/// Full display author name matching `AGENTS[who].author` in `web/src/agents.tsx`.
pub(crate) fn agent_author(backend: Backend) -> &'static str {
    match backend {
        Backend::Agy => "Antigravity",
        Backend::Claude => "Claude Code",
        Backend::Codex => "Codex",
        Backend::Kimi => "Kimi Code",
        Backend::Local => "Local LLM",
    }
}

/// `.steps-card`: glass card with bolt badge, Plan title, progress bar, `X/Y done`, and timeline.
fn step_checklist(
    ui: &mut Ui,
    pal: &Palette,
    steps: &[naron_proto::types::PlanEntry],
    fx_clock: Fx,
) {
    let open_id = ui.make_persistent_id("naron-steps-open");
    let mut open = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(open_id))
        .unwrap_or(true);
    let done_count = steps
        .iter()
        .filter(|s| ToolStatus::parse(&s.status) == ToolStatus::Completed)
        .count();
    let pct = if steps.is_empty() {
        0.0
    } else {
        done_count as f32 / steps.len() as f32
    };

    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::same(1))
        .show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // .steps-header: padding 12px, gap 12px
            let (hrect, hresp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
        if hresp.clicked() {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
        }
        let p = ui.painter();
        let cy = hrect.center().y;
        let mut x = hrect.left() + 12.0;

        // .steps-icon (24x24, radius 7, --fill-grad, BoltIcon 13)
        let icon_rect = Rect::from_min_size(pos2(x, cy - 12.0), vec2(24.0, 24.0));
        theme::gradient_rect(p, icon_rect, 7.0, &pal.fill_grad);
        paint_icon(p, Icon::Bolt, icon_rect.center(), 13.0, pal.on_fill);
        x += 24.0 + 8.0;

        // "Plan" (Display 700 14px)
        let title_g = TextStyle::web(Family::Display, Weight::W700, TEXT_SM).galley(ui, "Plan", pal.text);
        p.galley(pos2(x, cy - title_g.size().y / 2.0), title_g.clone(), pal.text);
        x += title_g.size().x + 12.0;

        // Right side: chevron (15px) + "X/Y done" (12px muted)
        let chev_x = hrect.right() - 12.0 - 7.5;
        paint_icon(p, if open { Icon::ChevronDown } else { Icon::ChevronRight }, pos2(chev_x, cy), 15.0, pal.text_muted);
        let meta_text = format!("{done_count}/{} done", steps.len());
        let meta_g = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS).galley(ui, &meta_text, pal.text_muted);
        let meta_x = chev_x - 7.5 - 10.0 - meta_g.size().x;
        p.galley(pos2(meta_x, cy - meta_g.size().y / 2.0), meta_g, pal.text_muted);

        // .steps-progress: flex 1, height 6px, pill
        let bar_right = (meta_x - 12.0).max(x + 24.0);
        if bar_right > x + 8.0 {
            let track = Rect::from_min_max(pos2(x, cy - 3.0), pos2(bar_right, cy + 3.0));
            p.rect_filled(track, 3.0, pal.surface_raised);
            if pct > 0.0 {
                let fill_w = (track.width() * pct).max(6.0).min(track.width());
                let fill_rect = Rect::from_min_size(track.min, vec2(fill_w, 6.0));
                theme::gradient_rect(p, fill_rect, 3.0, &pal.agent_grad);
            }
        }

        if open {
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 0, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;
                for (i, step) in steps.iter().enumerate() {
                    let st = ToolStatus::parse(&step.status);
                    let last = i + 1 == steps.len();
                    let now_g = (st == ToolStatus::InProgress).then(|| {
                        TextStyle::web(Family::Sans, Weight::W700, 11.0).galley(ui, "Now", pal.ink)
                    });
                    let now_w = now_g.as_ref().map_or(0.0, |g| g.size().x + 16.0 + 8.0);
                    let label_w = (ui.available_width() - 22.0 - 12.0 - now_w).max(40.0);
                    let (weight, fg) = match st {
                        ToolStatus::Completed => (Weight::W400, pal.text_muted),
                        ToolStatus::InProgress => (Weight::W600, pal.text),
                        _ => (Weight::W400, pal.text_secondary),
                    };
                    let mut fmt = TextStyle::web(Family::Sans, weight, TEXT_XS).line_height(1.45).format(fg);
                    if st == ToolStatus::Completed {
                        fmt.strikethrough = Stroke::new(1.0, pal.border_strong);
                    }
                    let mut job = egui::text::LayoutJob::single_section(step.content.clone(), fmt);
                    job.wrap.max_width = label_w;
                    let label_g = ui.fonts_mut(|f| f.layout_job(job));
                    let row_h = label_g.size().y.max(22.0) + 6.0;
                    let (rrect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
                    let p = ui.painter();
                    let badge = Rect::from_min_size(pos2(rrect.left(), rrect.center().y - 11.0), vec2(22.0, 22.0));

                    // Timeline vertical line connecting to next badge
                    if !last {
                        let line_col = if st == ToolStatus::Completed { pal.line() } else { pal.border_strong };
                        p.rect_filled(
                            Rect::from_min_max(pos2(badge.center().x - 1.0, badge.bottom()), pos2(badge.center().x + 1.0, rrect.bottom() + 8.0)),
                            0.0,
                            line_col,
                        );
                    }

                    // .step-badge
                    match st {
                        ToolStatus::Completed => {
                            p.circle_filled(badge.center(), 11.0, pal.soft());
                            p.circle_stroke(badge.center(), 11.0, Stroke::new(1.0, pal.line()));
                            paint_icon(p, Icon::Check, badge.center(), 11.0, pal.ink);
                        }
                        ToolStatus::InProgress => {
                            fx::step_glow(p, badge, 11.0, pal.soft(), pal.agent[1], fx_clock);
                            theme::gradient_circle(p, badge.center(), 11.0, &pal.fill_grad);
                            let ng = TextStyle::web(Family::Sans, Weight::W700, 11.0).galley(ui, &(i + 1).to_string(), pal.on_fill);
                            p.galley(badge.center() - ng.size() / 2.0, ng, pal.on_fill);
                        }
                        ToolStatus::Failed => {
                            p.circle_filled(badge.center(), 11.0, pal.danger_tint);
                            p.circle_stroke(badge.center(), 11.0, Stroke::new(1.0, pal.danger));
                            let xg = TextStyle::web(Family::Sans, Weight::W700, 11.0).galley(ui, "✕", pal.danger);
                            p.galley(badge.center() - xg.size() / 2.0, xg, pal.danger);
                        }
                        ToolStatus::Pending => {
                            p.circle_filled(badge.center(), 11.0, pal.surface_raised);
                            p.circle_stroke(badge.center(), 11.0, Stroke::new(1.0, pal.border_strong));
                            let ng = TextStyle::web(Family::Sans, Weight::W700, 11.0).galley(ui, &(i + 1).to_string(), pal.text_muted);
                            p.galley(badge.center() - ng.size() / 2.0, ng, pal.text_muted);
                        }
                    }

                    p.galley(pos2(badge.right() + 12.0, rrect.center().y - label_g.size().y / 2.0), label_g, fg);

                    if let Some(ng) = now_g {
                        let pw = ng.size().x + 16.0;
                        let ph = ng.size().y + 4.0;
                        let prect = Rect::from_min_size(pos2(rrect.right() - pw, rrect.center().y - ph / 2.0), vec2(pw, ph));
                        p.rect_filled(prect, ph / 2.0, pal.soft());
                        p.galley(prect.center() - ng.size() / 2.0, ng, pal.ink);
                    }
                }
            });
        }
    });

    let rect = inner.response.rect;
    let shapes = vec![
        pal.shadow_card.to_egui().as_shape(rect, CornerRadius::same(pal.corners.card as u8)).into(),
        theme::gradient_rect_shape(ui.painter(), rect, pal.corners.card, &pal.glass_grad),
        Shape::rect_stroke(rect, CornerRadius::same(pal.corners.card as u8), Stroke::new(1.0, pal.border), egui::StrokeKind::Inside),
    ];
    ui.painter().set(slot, Shape::Vec(shapes));
}

#[allow(clippy::too_many_arguments)]
fn message_view(
    ui: &mut Ui,
    pal: &Palette,
    message: &ChatMessage,
    model: &ChatModel,
    connected: bool,
    fx_clock: Fx,
    msg_key: MessageKey,
    cache: &mut Option<RenderedMessage>,
    sel: &mut ChatSelection,
    fold: FoldDefaults,
) -> Option<FileOpenRequest> {
    if message.role == Role::User {
        show_user_message(ui, pal, message, msg_key, sel);
        return None;
    }

    let mut open_file = None;
    let is_system = message.role == Role::System;
    let author = if is_system { "System" } else { agent_author(model.backend) };

    ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 8.0;

        // .msg-meta: 28x28 circular avatar + Display 700 14px author
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (av_rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            let p = ui.painter();
            if is_system {
                p.circle_filled(av_rect.center(), 14.0, pal.surface_raised);
                paint_icon(p, Icon::Wrench, av_rect.center(), 14.0, pal.text_muted);
            } else {
                fx::glow_circle(p, av_rect.center(), 14.0, 12.0, theme::fade(pal.agent[1], 0.45));
                theme::gradient_circle(p, av_rect.center(), 14.0, &pal.fill_grad);
                paint_icon(p, Icon::agent(model.backend), av_rect.center(), 15.0, pal.on_fill);
            }
            let author_col = if is_system { pal.text_muted } else { pal.ink };
            let ag = TextStyle::web(Family::Display, Weight::W700, TEXT_SM).galley(ui, author, author_col);
            let (ar, _) = ui.allocate_exact_size(ag.size(), Sense::hover());
            ui.painter().galley(ar.min, ag, author_col);
        });

        // .msg-body: margin-left 13px, padding-left 12px, border-left 2px --agent-line
        let line_slot = ui.painter().add(Shape::Noop);
        let body_inner = egui::Frame::new()
            .inner_margin(egui::Margin { left: 25, right: 0, top: 0, bottom: 0 })
            .show(ui, |ui| {
                ui.set_width((ui.available_width()).max(60.0));
                ui.spacing_mut().item_spacing.y = 8.0;

                if !message.thinking.is_empty() {
                    thinking_block(ui, pal, &message.thinking, connected && message.streaming && message.text.is_empty(), msg_key, sel);
                }

                let tool_part = (!message.tool_calls.is_empty()).then(|| ToolPartition::partition(&message.tool_calls, &model.permissions));
                if let Some(part) = &tool_part
                    && part.has_regular_tools()
                {
                    tools_block(ui, pal, &message.tool_calls, part, fx_clock, msg_key, sel, fold.tools_expanded);
                }

                if !message.text.is_empty() {
                    if message.role == Role::Assistant {
                        let blocks = RenderedMessage::blocks_for(cache, &message.text, !message.streaming, pal);
                        markdown::show(ui, pal, blocks, msg_key, sel);
                    } else {
                        let job = TextStyle::web(Family::Sans, Weight::W400, TEXT_SM)
                            .line_height(1.5)
                            .job(&message.text, pal.text_secondary, ui.available_width());
                        sel.show_job(ui, pal, msg_key, "sys-text", job, pal.text_secondary, SelectableOptions::default());
                    }
                }

                if let Some(part) = &tool_part
                    && !part.background_roots.is_empty()
                {
                    background_block(ui, pal, &message.tool_calls, part, fx_clock, msg_key, sel);
                }

                if let Some(part) = &tool_part
                    && part.has_subagents()
                {
                    subagents_block(ui, pal, &message.tool_calls, part, fx_clock, msg_key, sel, fold.subagents);
                }

                // .file-list
                if message.role == Role::Assistant {
                    let calls: Vec<naron_core::files::ToolCall<'_>> = message
                        .tool_calls
                        .iter()
                        .map(|tc| naron_core::files::ToolCall {
                            title: &tc.title,
                            input: tc.input.as_deref().unwrap_or(""),
                            output: tc.output.as_deref().unwrap_or(""),
                        })
                        .collect();
                    let touched = naron_core::files::extract(&calls, &message.text, &message.changed_files);
                    if !touched.is_empty()
                        && let Some(req) = files::files_block(ui, pal, &touched, fold.files_mode)
                    {
                        open_file = Some(req);
                    }
                }

                // .streaming-hint (.launch-ring / .typing-dots)
                if connected && message.streaming && message.text.is_empty() {
                    if message.phase.as_deref() == Some("launching") {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            fx::launch_ring(ui.painter(), r.center(), pal.agent, fx_clock);
                            let g = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS).galley(ui, "Launching model…", pal.text_muted);
                            let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(tr.min, g, pal.text_muted);
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (r, _) = ui.allocate_exact_size(vec2(30.0, 16.0), Sense::hover());
                            fx::typing_dots(ui.painter(), pos2(r.left() + 3.5, r.center().y), pal.agent, fx_clock);
                            let g = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS).galley(ui, "Thinking…", pal.text_muted);
                            let (tr, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                            ui.painter().galley(tr.min, g, pal.text_muted);
                        });
                    }
                }

                // .msg-error
                if let Some(error) = &message.error {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (ir, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                        paint_icon(ui.painter(), Icon::Alert, ir.center(), 14.0, pal.danger);
                        let job = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS)
                            .line_height(1.45)
                            .job(error, pal.danger, ui.available_width());
                        sel.show_job(ui, pal, msg_key, "msg-error", job, pal.danger, SelectableOptions::default());
                    });
                }
            });

        let brect = body_inner.response.rect;
        let line_x = brect.left() + 13.0;
        let line_col = if is_system { pal.border_strong } else { pal.line() };
        ui.painter().set(
            line_slot,
            Shape::rect_filled(Rect::from_min_max(pos2(line_x, brect.top()), pos2(line_x + 2.0, brect.bottom())), 1.0, line_col),
        );
    });

    open_file
}

/// Readable ink colour (`#f6f7fb` or `#0a050f`) over `bg` using WCAG relative luminance.
fn ink_on(bg: Color32) -> Color32 {
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let lum = 0.2126 * lin(bg.r()) + 0.7152 * lin(bg.g()) + 0.0722 * lin(bg.b());
    let contrast = |l1: f32, l2: f32| (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05);
    if contrast(lum, 0.93) >= contrast(lum, 0.002) {
        Color32::from_rgb(0xf6, 0xf7, 0xfb)
    } else {
        Color32::from_rgb(0x0a, 0x05, 0x0f)
    }
}

/// Paints the user bubble container and returns `(bubble_rect, text_pos, text_color, galley, on_accent_bg)`.
fn paint_user_bubble(ui: &mut Ui, pal: &Palette, text: &str) -> (Rect, egui::Pos2, Color32, std::sync::Arc<egui::Galley>, bool) {
    let surface = pal.surface_style;
    let shape = surface.bubble_shape;
    let style = surface.bubble_style;
    let align = surface.bubble_align;
    let custom = surface.bubble_color;

    let accent = custom.unwrap_or(if surface.paper_trim { pal.border_strong } else { pal.agent[1] });
    let is_light_fill = shape == BubbleShape::Minimal || matches!(style, BubbleStyle::Soft | BubbleStyle::Outlined);
    let (stops, text_color): (Vec<(f32, Color32)>, Color32) = if is_light_fill {
        (Vec::new(), pal.text)
    } else if let Some(c) = custom {
        let c2 = theme::mix(c, 0.72, Color32::from_rgb(0x14, 0x12, 0x1c));
        let ink = ink_on(c);
        match style {
            BubbleStyle::Solid => (vec![(0.0, c), (1.0, c)], ink),
            _ => (vec![(0.0, c), (1.0, c2)], ink),
        }
    } else {
        match style {
            BubbleStyle::Agent => (vec![(0.0, pal.fill[0]), (1.0, pal.fill[1])], pal.on_fill),
            BubbleStyle::Solid => {
                let c = pal.user_grad.first();
                (vec![(0.0, c), (1.0, c)], ink_on(c))
            }
            _ => {
                let s: Vec<(f32, Color32)> = pal.user_grad.stops().iter().map(|s| (s.pos, s.color)).collect();
                let ink = if surface.paper_trim { Color32::from_rgb(0xe7, 0xe3, 0xe0) } else { Color32::WHITE };
                (s, ink)
            }
        }
    };

    let avail_w = ui.available_width().max(80.0);
    let pad_x = if shape == BubbleShape::Minimal { 14.0 } else { 16.0 };
    let pad_y = if shape == BubbleShape::Minimal { 10.0 } else { 12.0 };
    let max_bubble_w = match align {
        BubbleAlign::Full => avail_w,
        BubbleAlign::Right | BubbleAlign::Left => (avail_w * 0.88).max(120.0).min(avail_w),
    };
    let text_style = TextStyle::web(Family::Sans, Weight::W400, TEXT_SM).line_height(1.5);
    let galley = text_style.galley_wrapped(ui, text, text_color, (max_bubble_w - 2.0 * pad_x).max(40.0));
    let bubble_w = match align {
        BubbleAlign::Full => avail_w,
        BubbleAlign::Right | BubbleAlign::Left => (galley.size().x + 2.0 * pad_x).min(max_bubble_w),
    };
    let bubble_h = galley.size().y + 2.0 * pad_y;
    let (row_rect, _) = ui.allocate_exact_size(vec2(avail_w, bubble_h), Sense::hover());
    let bx = match align {
        BubbleAlign::Right => row_rect.right() - bubble_w,
        BubbleAlign::Left | BubbleAlign::Full => row_rect.left(),
    };
    let bubble = Rect::from_min_size(pos2(bx, row_rect.top()), vec2(bubble_w, bubble_h));
    let corners = match shape {
        BubbleShape::Theme | BubbleShape::Chat => match align {
            BubbleAlign::Right => Corners { nw: 18.0, ne: 18.0, se: 6.0, sw: 18.0 },
            BubbleAlign::Left => Corners { nw: 18.0, ne: 18.0, se: 18.0, sw: 6.0 },
            BubbleAlign::Full => Corners::from(14.0),
        },
        BubbleShape::Pill => Corners::from(20.0),
        BubbleShape::Card => Corners::from(10.0),
        BubbleShape::Sharp => Corners::from(4.0),
        BubbleShape::Minimal => Corners::from(surface.ctrl_radius.min(6.0)),
    };

    let p = ui.painter();
    let bw = surface.border_width.max(1.5);
    if shape == BubbleShape::Minimal {
        let wash = theme::fade(accent, if !pal.light { 0.14 } else { 0.11 });
        fx::fill_rrect(p, bubble, corners, Fill::Solid(wash));
        let bar = match align {
            BubbleAlign::Right => Rect::from_min_max(pos2(bubble.right() - 3.5, bubble.top()), bubble.max),
            BubbleAlign::Left | BubbleAlign::Full => Rect::from_min_max(bubble.min, pos2(bubble.left() + 3.5, bubble.bottom())),
        };
        p.rect_filled(bar, 1.5, accent);
    } else if style == BubbleStyle::Soft {
        fx::fill_rrect(p, bubble, corners, Fill::Solid(pal.glass));
        fx::fill_rrect(p, bubble, corners, Fill::Solid(theme::fade(accent, if !pal.light { 0.18 } else { 0.12 })));
        fx::ring(p, bubble, corners, bw, |_| theme::fade(accent, 0.55));
    } else if style == BubbleStyle::Outlined {
        fx::fill_rrect(p, bubble, corners, Fill::Solid(theme::fade(pal.glass_strong, 0.72)));
        fx::ring(p, bubble, corners, bw, |_| accent);
    } else {
        let shadow = if let Some(tint) = surface.shadow_tint {
            let [ox, oy] = surface.shadow_offset;
            BoxShadow::new(ox, oy, 14.0, 0.0, tint)
        } else {
            let glow = custom.unwrap_or_else(|| {
                if style == BubbleStyle::Agent { pal.agent[1] } else { Color32::from_rgb(70, 50, 210) }
            });
            BoxShadow::new(0.0, 6.0, 20.0, 0.0, theme::fade(glow, 0.30))
        };
        fx::box_shadows(p, bubble, corners, &[shadow]);
        if style == BubbleStyle::Solid || stops.len() < 2 {
            let fill = stops.first().map_or(accent, |s| s.1);
            fx::fill_rrect(p, bubble, corners, Fill::Solid(fill));
        } else {
            fx::fill_rrect(p, bubble, corners, Fill::Linear(pal.user_grad.angle, &stops));
        }
        if surface.paper_trim && matches!(shape, BubbleShape::Sharp | BubbleShape::Card) {
            fx::ring(p, bubble, corners, bw, |_| pal.border_strong);
        } else if surface.glass_strength > 0.05 {
            fx::inset_highlight(p, bubble, corners, 1.0, Color32::from_white_alpha(46));
        }
    }

    let text_pos = pos2(bubble.left() + pad_x, bubble.top() + pad_y);
    (bubble, text_pos, text_color, galley, !is_light_fill)
}

/// Non-interactive user bubble preview for Settings > Look.
pub(crate) fn show_user_bubble_preview(ui: &mut Ui, pal: &Palette, text: &str) {
    let (_, text_pos, text_color, galley, _) = paint_user_bubble(ui, pal, text);
    ui.painter().galley(text_pos, galley, text_color);
}

/// `.msg.msg-user` + `.bubble`: customisable via `pal.surface_style` (shape, style, alignment, colour).
// FONT PARITY: conversation text styled in this file is redrawn by the native overlay on
// selection; see `native_text_overlay.rs` before changing fonts or `TextFormat`s.
fn show_user_message(ui: &mut Ui, pal: &Palette, message: &ChatMessage, msg_key: MessageKey, sel: &mut ChatSelection) {
    let (text, images) = crate::images::split(&message.text);
    if !images.is_empty() {
        let align = if pal.surface_style.bubble_align == BubbleAlign::Right { egui::Align::Max } else { egui::Align::Min };
        ui.with_layout(egui::Layout::top_down(align), |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for (alt, path) in images {
                crate::images::show(ui, pal, alt, path);
            }
        });
        if text.is_empty() {
            return;
        }
    }
    let (bubble, text_pos, text_color, galley, on_accent_bg) = paint_user_bubble(ui, pal, &text);
    let sel_id = ui.make_persistent_id(("user-bubble-text", msg_key));
    sel.show_galley_at(
        ui,
        pal,
        msg_key,
        sel_id,
        bubble,
        text_pos,
        galley,
        text_color,
        SelectableOptions { on_accent_bg, suppress_tap_select: false },
    );
}

/// `.thinking-block` / `.thinking-toggle` / `.thinking-body`.
fn thinking_block(ui: &mut Ui, pal: &Palette, text: &str, active: bool, msg_key: MessageKey, sel: &mut ChatSelection) {
    let tone = pal.tone(Tone::Search);
    let label = if active { "Thinking…" } else { "Thinking" };
    let open = FoldPill {
        id_salt: THINKING_FOLD,
        default_open: false,
        icon: Icon::Spark,
        tone,
        label,
        badges: &[],
        pulse: None,
    }
    .show(ui);

    if open {
        egui::Frame::new()
            .fill(theme::fade(tone, 0.07))
            .corner_radius(CornerRadius::same(pal.corners.control as u8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut fmt = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS).line_height(1.5).format(pal.text_secondary);
                fmt.italics = true;
                let job = egui::text::LayoutJob::single_section(text.to_owned(), fmt);
                sel.show_job(ui, pal, msg_key, "thinking-body", job, pal.text_secondary, SelectableOptions::default());
            });
    }
}

/// Collapsible skills/tools used section for an assistant message (regular tools only; sub-agents
/// render in [`subagents_block`]).
#[allow(clippy::too_many_arguments)]
fn tools_block(
    ui: &mut Ui,
    pal: &Palette,
    calls: &[ToolCallItem],
    part: &ToolPartition,
    fx_clock: Fx,
    msg_key: MessageKey,
    sel: &mut ChatSelection,
    default_open: bool,
) {
    let summary = chat_fold::summarize_tool_indices(calls, &part.regular_all);
    let running_tag = (summary.running > 0).then(|| format!("{} running", summary.running));
    let failed_tag = (summary.failed > 0).then(|| format!("{} failed", summary.failed));
    let mut badges = Vec::with_capacity(2);
    if let Some(tag) = &running_tag {
        badges.push(FoldBadge { text: tag, color: pal.info });
    }
    if let Some(tag) = &failed_tag {
        badges.push(FoldBadge { text: tag, color: pal.danger });
    }
    let open = FoldPill {
        id_salt: "tools-open",
        default_open,
        icon: Icon::Wrench,
        tone: pal.tone(Tone::Other),
        label: &summary.label,
        badges: &badges,
        pulse: (summary.running > 0).then_some((pal.info, fx_clock)),
    }
    .show(ui);

    if open {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            for &index in &part.regular_roots {
                show_tool(ui, pal, calls, part, index, fx_clock, msg_key, sel);
            }
        });
    }
}

/// Shell commands the agent left running in the background, apart from the other tools.
fn background_block(
    ui: &mut Ui,
    pal: &Palette,
    calls: &[ToolCallItem],
    part: &ToolPartition,
    fx_clock: Fx,
    msg_key: MessageKey,
    sel: &mut ChatSelection,
) {
    let summary = chat_fold::summarize_tool_indices(calls, &part.background_roots);
    let label = if summary.total == 1 { "1 background command".to_owned() } else { format!("{} background commands", summary.total) };
    let starting_tag = (summary.running > 0).then(|| format!("{} starting", summary.running));
    let failed_tag = (summary.failed > 0).then(|| format!("{} failed", summary.failed));
    let mut badges = Vec::with_capacity(2);
    if let Some(tag) = &starting_tag {
        badges.push(FoldBadge { text: tag, color: pal.info });
    }
    if let Some(tag) = &failed_tag {
        badges.push(FoldBadge { text: tag, color: pal.danger });
    }
    let open = FoldPill {
        id_salt: "background-open",
        default_open: true,
        icon: Icon::Terminal,
        tone: pal.tone(Tone::Exec),
        label: &label,
        badges: &badges,
        pulse: (summary.running > 0).then_some((pal.info, fx_clock)),
    }
    .show(ui);

    if open {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            for &index in &part.background_roots {
                show_tool(ui, pal, calls, part, index, fx_clock, msg_key, sel);
            }
        });
    }
}

/// Sub-agents section for an assistant message.
#[allow(clippy::too_many_arguments)]
fn subagents_block(
    ui: &mut Ui,
    pal: &Palette,
    calls: &[ToolCallItem],
    part: &ToolPartition,
    fx_clock: Fx,
    msg_key: MessageKey,
    sel: &mut ChatSelection,
    mode: SubagentVisibility,
) {
    let expanded = chat_subagents::show_subagents_fold_header(ui, pal, part, mode, fx_clock);
    let mut visible = part.visible_subagents(mode, expanded).peekable();
    if visible.peek().is_some() {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            for index in visible {
                show_tool(ui, pal, calls, part, index, fx_clock, msg_key, sel);
            }
        });
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolCategory {
    Read,
    Edit,
    Exec,
    Search,
    Web,
    Agent,
    Other,
}

fn tool_category(tc: &ToolCallItem) -> ToolCategory {
    if tc.is_sub_agent() {
        return ToolCategory::Agent;
    }
    let k = format!("{} {}", tc.kind.as_deref().unwrap_or(""), tc.title).to_ascii_lowercase();
    if ["execute", "run ", "shell", "bash", "command"].iter().any(|w| k.contains(w)) {
        ToolCategory::Exec
    } else if ["edit", "write", "delete", "move", "patch", "create"].iter().any(|w| k.contains(w)) {
        ToolCategory::Edit
    } else if ["search", "grep", "glob", "find"].iter().any(|w| k.contains(w)) {
        ToolCategory::Search
    } else if ["fetch", "web", "browse", "http"].iter().any(|w| k.contains(w)) {
        ToolCategory::Web
    } else if ["read", "open", "view", "cat "].iter().any(|w| k.contains(w)) {
        ToolCategory::Read
    } else {
        ToolCategory::Other
    }
}

fn category_tone_and_icon(cat: ToolCategory, pal: &Palette) -> (Color32, Icon) {
    match cat {
        ToolCategory::Read => (pal.tone(Tone::Read), Icon::File),
        ToolCategory::Edit => (pal.tone(Tone::Edit), Icon::Pencil),
        ToolCategory::Exec => (pal.tone(Tone::Exec), Icon::Terminal),
        ToolCategory::Search => (pal.tone(Tone::Search), Icon::Search),
        ToolCategory::Web => (pal.tone(Tone::Web), Icon::Globe),
        ToolCategory::Agent => (pal.agent[1], Icon::Spark),
        ToolCategory::Other => (pal.tone(Tone::Other), Icon::Wrench),
    }
}

/// `.tool-item.tone-*`: glass + left gradient wash + 3px left tone strip, header with 28x28 tone
/// icon + mono title + status chip, optional `.subagent-body` (trimmed to 600 chars), expandable
/// `.tool-body` with Input/Output `.tool-pre`.
#[allow(clippy::too_many_arguments)]
fn show_tool(
    ui: &mut Ui,
    pal: &Palette,
    calls: &[ToolCallItem],
    part: &ToolPartition,
    index: usize,
    fx_clock: Fx,
    msg_key: MessageKey,
    sel: &mut ChatSelection,
) {
    let tool = &calls[index];
    let children = &part.tree[index];
    let sub_agent = tool.is_sub_agent();
    let effective_status = part.status(index);
    let cat = tool_category(tool);
    let (tone_col, icon) = category_tone_and_icon(cat, pal);
    let display_title = if tool.title.is_empty() { "Tool call" } else { &tool.title };
    let has_details = tool.input.is_some() || tool.output.is_some();

    let open_id = ui.make_persistent_id(("tool-open", index, &tool.id));
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);

    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin { left: 3, right: 1, top: 1, bottom: 1 }).show(ui, |ui| {
        ui.set_width((ui.available_width()).max(60.0));
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

        // .tool-header (min-height 44px)
        let (hrect, hresp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), if has_details { Sense::click() } else { Sense::hover() });
        if has_details && hresp.clicked() {
            open = !open;
            ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
        }
        let p = ui.painter();
        if has_details && hresp.hovered() {
            p.rect_filled(hrect, 0.0, pal.surface);
        }

        let cy = hrect.center().y;
        // Status chip on right. A background command "completes" when it is launched, not when it ends.
        let background = effective_status == ToolStatus::Completed && chat_subagents::is_background_shell(tool);
        let status_text = match (sub_agent, effective_status) {
            _ if background => "Background",
            (true, ToolStatus::Pending) => "Idle",
            (true, ToolStatus::InProgress) => "Active",
            (true, ToolStatus::Completed) => "Finished",
            _ => status_label(effective_status),
        };
        let (chip_fg, chip_bg, chip_border) = match effective_status {
            _ if background => (pal.info, pal.info_tint, theme::fade(pal.info, 0.30)),
            ToolStatus::Completed => (pal.success, pal.success_tint, theme::fade(pal.success, 0.30)),
            ToolStatus::Failed => (pal.danger, pal.danger_tint, theme::fade(pal.danger, 0.30)),
            ToolStatus::InProgress | ToolStatus::Pending => (pal.info, pal.info_tint, theme::fade(pal.info, 0.30)),
        };
        let status_g = TextStyle::web(Family::Sans, Weight::W600, TEXT_XS).galley(ui, status_text, chip_fg);
        let lead_w = match effective_status {
            _ if background => 0.0,
            ToolStatus::Completed | ToolStatus::Failed => 15.0,
            ToolStatus::InProgress => 12.0,
            ToolStatus::Pending => 0.0,
        };
        let chip_w = 16.0 + lead_w + status_g.size().x;
        let chip_h = 22.0;
        let chip_rect = Rect::from_min_size(pos2(hrect.right() - 8.0 - chip_w, cy - chip_h / 2.0), vec2(chip_w, chip_h));
        p.rect(chip_rect, 11.0, chip_bg, Stroke::new(1.0, chip_border), egui::StrokeKind::Inside);
        let mut cx = chip_rect.left() + 8.0;
        match effective_status {
            _ if background => {}
            ToolStatus::Completed => {
                paint_icon(p, Icon::Check, pos2(cx + 5.5, cy), 11.0, chip_fg);
                cx += lead_w;
            }
            ToolStatus::Failed => {
                paint_icon(p, Icon::Alert, pos2(cx + 5.5, cy), 11.0, chip_fg);
                cx += lead_w;
            }
            ToolStatus::InProgress => {
                fx::dot_pulse(p, pos2(cx + 3.5, cy), chip_fg, fx_clock);
                cx += lead_w;
            }
            ToolStatus::Pending => {}
        }
        p.galley(pos2(cx, cy - status_g.size().y / 2.0), status_g, chip_fg);

        // Left: 28x28 .tool-icon + truncated mono .tool-title
        let icon_rect = Rect::from_min_size(pos2(hrect.left() + 8.0, cy - 14.0), vec2(28.0, 28.0));
        p.rect_filled(icon_rect, pal.corners.control, theme::fade(tone_col, 0.18));
        paint_icon(p, icon, icon_rect.center(), 14.0, tone_col);

        let title_left = icon_rect.right() + 8.0;
        let title_right = (chip_rect.left() - 8.0).max(title_left + 12.0);
        let title_g = TextStyle::web(Family::Mono, Weight::W400, TEXT_XS).galley(ui, display_title, pal.text);
        let clip = Rect::from_min_max(pos2(title_left, hrect.top()), pos2(title_right, hrect.bottom()));
        p.with_clip_rect(p.clip_rect().intersect(clip)).galley(pos2(title_left, cy - title_g.size().y / 2.0), title_g, pal.text);

        // .subagent-body (always visible when sub-agent has children or text)
        if sub_agent && (!children.is_empty() || tool.agent_text.as_deref().is_some_and(|s| !s.is_empty())) {
            let sub_slot = ui.painter().add(Shape::Noop);
            let sub_inner = egui::Frame::new()
                .inner_margin(egui::Margin { left: 26, right: 8, top: 0, bottom: 8 })
                .show(ui, |ui| {
                    ui.set_width((ui.available_width()).max(40.0));
                    ui.spacing_mut().item_spacing.y = 6.0;
                    let split = chat_subagents::split_subagent_children(calls, children);
                    if !split.earlier_finished.is_empty() {
                        ui.push_id(("subagent-children", index, &tool.id), |ui| {
                            let earlier_summary = chat_fold::summarize_tool_indices(calls, &split.earlier_finished);
                            let label = if earlier_summary.total == 1 {
                                "1 earlier tool".to_owned()
                            } else {
                                format!("{} earlier tools", earlier_summary.total)
                            };
                            let failed_tag = (earlier_summary.failed > 0).then(|| format!("{} failed", earlier_summary.failed));
                            let mut badges = Vec::with_capacity(1);
                            if let Some(tag) = &failed_tag {
                                badges.push(FoldBadge { text: tag, color: pal.danger });
                            }
                            let show_earlier = FoldPill {
                                id_salt: "earlier-open",
                                default_open: false,
                                icon: Icon::Wrench,
                                tone: pal.tone(Tone::Other),
                                label: &label,
                                badges: &badges,
                                pulse: None,
                            }
                            .show(ui);
                            if show_earlier {
                                for &child in &split.earlier_finished {
                                    show_tool(ui, pal, calls, part, child, fx_clock, msg_key, sel);
                                }
                            }
                        });
                    }
                    for &child in &split.visible_direct {
                        show_tool(ui, pal, calls, part, child, fx_clock, msg_key, sel);
                    }
                    if let Some(text) = tool.agent_text.as_deref().filter(|s| !s.is_empty()) {
                        let trimmed = trim_tail_chars(text, 600);
                        let job = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS)
                            .line_height(1.5)
                            .job(&trimmed, pal.text_muted, ui.available_width());
                        sel.show_job(ui, pal, msg_key, ("subagent-text", index), job, pal.text_muted, SelectableOptions::default());
                    }
                });
            let sr = sub_inner.response.rect;
            let bar = Rect::from_min_max(pos2(sr.left() + 14.0, sr.top()), pos2(sr.left() + 16.0, sr.bottom() - 8.0));
            ui.painter().set(sub_slot, Shape::rect_filled(bar, 1.0, theme::fade(pal.agent[1], 0.45)));
        }

        // .tool-body (Input / Output .tool-pre)
        if open && has_details {
            let sep_y = ui.cursor().top();
            ui.painter().hline(hrect.x_range(), sep_y, Stroke::new(1.0, pal.border));
            egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 12 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 8.0;
                for (name, value) in [("INPUT", &tool.input), ("OUTPUT", &tool.output)] {
                    if let Some(val) = value.as_deref().filter(|s| !s.is_empty()) {
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 4.0;
                            let lg = TextStyle::web(Family::Sans, Weight::W700, 11.0).tracking(0.06).galley(ui, name, tone_col);
                            let (lr, _) = ui.allocate_exact_size(lg.size(), Sense::hover());
                            ui.painter().galley(lr.min, lg, tone_col);
                            egui::Frame::new()
                                .fill(pal.code_bg)
                                .stroke(Stroke::new(1.0, pal.border))
                                .corner_radius(CornerRadius::same(pal.corners.control as u8))
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    let style = TextStyle::web(Family::Mono, Weight::W400, TEXT_XS).line_height(1.5);
                                    let job = crate::diff_text::job(style, val, pal.text_secondary, pal, ui.available_width());
                                    sel.show_job(ui, pal, msg_key, ("tool-io", index, name), job, pal.text_secondary, SelectableOptions::default());
                                });
                        });
                    }
                }
            });
        }
    });

    let rect = inner.response.rect;
    let wash = theme::Gradient::new(90.0, &[(0.0, theme::fade(tone_col, 0.12)), (0.60, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]);
    let strip = Rect::from_min_max(rect.min, pos2(rect.left() + 3.0, rect.bottom()));
    let shapes = vec![
        Shape::rect_filled(rect, CornerRadius::same(pal.corners.control as u8), pal.glass),
        theme::gradient_rect_shape(ui.painter(), rect, pal.corners.control, &wash),
        Shape::rect_stroke(rect, CornerRadius::same(pal.corners.control as u8), Stroke::new(1.0, pal.border), egui::StrokeKind::Inside),
        Shape::rect_filled(strip, CornerRadius { nw: pal.corners.control as u8, sw: pal.corners.control as u8, ne: 0, se: 0 }, tone_col),
    ];
    ui.painter().set(slot, Shape::Vec(shapes));
}

fn trim_tail_chars(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_owned()
    } else {
        let tail: String = text.chars().skip(count - max_chars).collect();
        format!("…{tail}")
    }
}

/// `.file-row`: badge + name/diff + path on left, Edit button on right.
/// Scrolls horizontally inside the pill when the filename/path and action exceed available width.
fn status_label(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Pending => "Queued",
        ToolStatus::InProgress => "Running",
        ToolStatus::Completed => "Done",
        ToolStatus::Failed => "Failed",
    }
}

/// Native-only per-session usage pill styled like `.chip` with an expandable detail popover.
fn usage_pill(ui: &mut Ui, pal: &Palette, usage: &Usage) {
    let input = usage.input_tokens;
    let output = usage.output_tokens;
    let label = format!("Usage · {input} in / {output} out");
    let open_id = Id::unique("naron-chat-usage-open");
    let mut open = ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    if (style::Chip {
        icon: Some(Icon::Bolt),
        dot: None,
        text: &label,
        fg: pal.text_secondary,
        bg: pal.surface,
        border: pal.border,
        max_width: 260.0,
    })
    .show(ui)
    .clicked()
    {
        open = !open;
        ui.ctx().data_mut(|d| d.insert_temp(open_id, open));
    }
    if open {
        egui::Frame::new()
            .fill(pal.glass)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(pal.corners.control as u8))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                let mut parts = vec![format!("In: {input}"), format!("Out: {output}")];
                if let Some(cached) = usage.cache_read_tokens {
                    parts.push(format!("Cached: {cached}"));
                }
                if let Some(context) = usage.context_window {
                    parts.push(format!("Ctx: {context}"));
                }
                if let Some(speed) = usage.tokens_per_sec.filter(|v| v.is_finite()) {
                    parts.push(format!("{speed:.1} tok/s"));
                }
                if usage.turns > 0 {
                    parts.push(format!("Total: {}/{}", usage.total_input_tokens, usage.total_output_tokens));
                }
                let text = parts.join(" · ");
                let g = TextStyle::web(Family::Mono, Weight::W400, 11.0).galley_wrapped(ui, &text, pal.text_secondary, ui.available_width());
                let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(r.min, g, pal.text_secondary);
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naron_proto::AcpUpdate;

    #[test]
    fn markdown_refreshes_when_an_equal_length_reply_replaces_the_old_one() {
        use crate::backdrop::Agent;
        use crate::settings::{CustomPalette, ThemeMode};

        let pal = Palette::of(ThemeMode::Dark, Agent::Claude, &CustomPalette::default());
        let mut slot = None;
        for text in ["old", "new"] {
            let blocks = RenderedMessage::blocks_for(&mut slot, text, true, &pal);
            let [markdown::Block::Text { job, .. }] = blocks else { panic!("expected one paragraph") };
            assert_eq!(job.text, text);
        }
    }

    #[test]
    fn history_replaces_overlapping_deltas_and_resumes_the_same_reply() {
        let session = SessionMeta { id: "claude-current".into(), ..Default::default() };
        let mut chat = Chat {
            model: Some(ChatModel::new(&session.id)),
            history: HistoryState::Requested { id: 2, started: Instant::now() },
            ..Default::default()
        };
        let history = |id, text: &str| ClientEvent::Event {
            req_id: Some(id),
            event: ServerEvent::History {
                session_id: session.id.clone(),
                streaming: Some(true),
                updates: vec![AcpUpdate::UserMessage { text: "question".into() }, AcpUpdate::AgentChunk { text: text.into() }],
            },
        };
        let delta = |id: &str, text: &str| ClientEvent::Event {
            req_id: None,
            event: ServerEvent::Update { session_id: id.into(), update: AcpUpdate::AgentChunk { text: text.into() } },
        };
        let ctx = egui::Context::default();
        let connection = Connection::default();
        chat.sync(&connection, Some(&session), None, &[history(1, "stale")], &ctx);
        assert!(!chat.has_messages());
        chat.sync(
            &connection,
            Some(&session),
            None,
            &[delta(&session.id, "before "), history(2, "before "), delta("claude-other", "foreign"), delta(&session.id, "after")],
            &ctx,
        );
        let model = chat.model.as_ref().unwrap();
        assert!(model.streaming);
        assert_eq!(model.messages.len(), 2);
        assert_eq!(model.messages[1].text, "before after");
        chat.sync(&connection, None, None, &[], &ctx);
        assert!(!chat.has_messages());
    }

    #[test]
    fn subagent_text_trims_to_last_600_chars() {
        let long = "a".repeat(650);
        let trimmed = trim_tail_chars(&long, 600);
        assert!(trimmed.starts_with('…'));
        assert_eq!(trimmed.chars().count(), 601);
        assert_eq!(trim_tail_chars("short", 600), "short");
    }
}
