use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use naron_proto::{ClientEvent, ServerEvent, request};
use serde::{Deserialize, Serialize};

mod groups;

pub(crate) use groups::{AgentInfo, Group, Period};

use crate::{NaronApp, connection::Status};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Provider {
    #[default]
    Claude,
    Agy,
    Gemini,
    Codex,
    DirectApi,
}

impl Provider {
    pub const FILTERS: [Option<Self>; 6] = [None, Some(Self::Claude), Some(Self::Agy), Some(Self::Gemini), Some(Self::Codex), Some(Self::DirectApi)];

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Agy => "Antigravity",
            Self::Gemini => "Gemini CLI",
            Self::Codex => "Codex",
            Self::DirectApi => "Direct API",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Agy => "Antigravity",
            Self::Gemini => "Gemini CLI",
            Self::Codex => "Codex",
            Self::DirectApi => "Direct API",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct TelemetryCall {
    pub timestamp: i64,
    pub provider: Provider,
    pub project: String,
    pub session_id: String,
    pub title: String,
    pub model: String,
    pub input_tokens: u64,
    pub cache_write_5m_tokens: u64,
    pub cache_write_1h_tokens: u64,
    pub cache_read_tokens: u64,
    pub output_tokens: u64,
    pub thinking_tokens: u64,
    pub web_searches: u32,
    pub fast: bool,
    /// Index into the reply's `agents`; absent from older bridges and for Direct API records.
    pub agent: Option<u32>,
}

#[derive(Clone, Copy, Default)]
struct Price {
    input: f64,
    output: f64,
    write_5m: f64,
    write_1h: f64,
    read: f64,
}

/// Estimated first-party API list prices, USD per million tokens.
fn price(model: &str, prompt_tokens: u64) -> Option<Price> {
    let model = model
        .trim_start_matches("anthropic.")
        .trim_start_matches("google.")
        .trim_start_matches("models/");
    let p = |input, output, write_5m, write_1h, read| Some(Price { input, output, write_5m, write_1h, read });
    let g = |input, output, read| p(input, output, 0.0, 0.0, read);
    let has = |prefix: &str| model.starts_with(prefix);
    if has("claude-opus-5-6") || has("claude-opus-5-5") {
        p(4.0, 20.0, 5.0, 8.0, 0.20)
    } else if has("claude-fable-5-2") || has("claude-mythos-5-2") {
        p(8.0, 40.0, 10.0, 16.0, 0.20)
    } else if has("claude-fable-5-1") || has("claude-mythos-5-1") {
        p(10.0, 50.0, 12.5, 20.0, 0.25)
    } else if has("claude-fable-5") || has("claude-mythos-5") {
        p(10.0, 50.0, 12.5, 20.0, 1.0)
    } else if has("claude-sonnet-5-6") || has("claude-sonnet-5-5") {
        p(2.0, 10.0, 2.5, 4.0, 0.10)
    } else if has("claude-sonnet-5") {
        p(2.0, 10.0, 2.5, 4.0, 0.20)
    } else if has("claude-haiku-5-5") {
        if prompt_tokens > 100_000 { p(0.50, 2.50, 0.625, 1.0, 0.05) } else { p(0.10, 0.50, 0.125, 0.20, 0.01) }
    } else if has("claude-opus-5") || has("claude-opus-4-8") || has("claude-opus-4-7") || has("claude-opus-4-6") {
        p(5.0, 25.0, 6.25, 10.0, 0.50)
    } else if has("claude-sonnet-4-6") {
        p(3.0, 15.0, 3.75, 6.0, 0.30)
    } else if has("claude-haiku-4-5") {
        p(1.0, 5.0, 1.25, 2.0, 0.10)
    } else if matches!(model, "gpt-5.2" | "gpt-5.2-codex" | "gpt-5.3-codex") {
        g(1.75, 14.0, 0.175)
    } else if matches!(model, "gpt-5" | "gpt-5-codex" | "gpt-5.1" | "gpt-5.1-codex" | "gpt-5.1-codex-max") {
        g(1.25, 10.0, 0.125)
    } else if matches!(model, "gpt-5.4" | "gpt-5.4-2026-03-05") && prompt_tokens > 272_000 {
        g(5.0, 22.50, 0.50)
    } else if matches!(model, "gpt-5.4" | "gpt-5.4-2026-03-05" | "gpt-5.6-sol") {
        g(2.50, 15.0, 0.25)
    } else if has("gemini-4-carbon") || has("gemini-4-argon") {
        g(2.0, 10.0, 0.10)
    } else if has("gemini-4-neon") {
        g(3.0, 15.0, 0.15)
    } else if has("gemini-4-hydrogen") || has("gemini-helium") {
        g(1.5, 7.5, 0.075)
    } else if has("gemini-3.8-flash") || has("gemini-3-8-flash") || has("gemini-3.7-flash") || has("gemini-3-7-flash") {
        g(0.75, 3.75, 0.075)
    } else if has("gemini-3.5-flash-lite") || has("gemini-3-5-flash-lite") {
        g(0.30, 2.50, 0.03)
    } else if has("gemini-3.1-flash-lite") || has("gemini-3-1-flash-lite") {
        g(0.25, 1.50, 0.025)
    } else if has("gemini-3.1-pro") || has("gemini-3-1-pro") || has("gemini-3.0-pro") || has("gemini-3-pro") {
        if prompt_tokens > 200_000 { g(4.0, 18.0, 0.40) } else { g(2.0, 12.0, 0.20) }
    } else if has("gemini-3.0-flash") || has("gemini-3-flash") {
        g(0.50, 3.0, 0.05)
    } else if has("gemini-2.5-pro") {
        if prompt_tokens > 200_000 { g(2.50, 15.0, 0.625) } else { g(1.25, 10.0, 0.3125) }
    } else if has("gemini-2.5-flash-lite") {
        g(0.10, 0.40, 0.025)
    } else if has("gemini-2.5-flash") {
        g(0.30, 2.50, 0.075)
    } else if has("gemini-2.0-flash-lite") {
        g(0.075, 0.30, 0.01875)
    } else if has("gemini-2.0-flash") {
        g(0.10, 0.40, 0.025)
    } else {
        None
    }
}

impl TelemetryCall {
    fn prompt_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.cache_write_5m_tokens)
            .saturating_add(self.cache_write_1h_tokens)
            .saturating_add(self.cache_read_tokens)
    }

    pub fn tokens(&self) -> [u64; 4] {
        [self.input_tokens, self.cache_write_5m_tokens.saturating_add(self.cache_write_1h_tokens), self.cache_read_tokens, self.output_tokens]
    }

    pub fn cost(&self) -> Option<[f64; 4]> {
        let p = price(&self.model, self.prompt_tokens())?;
        let mult = if self.fast { 2.0 } else { 1.0 } / 1e6;
        Some([
            self.input_tokens as f64 * p.input * mult,
            (self.cache_write_5m_tokens as f64 * p.write_5m + self.cache_write_1h_tokens as f64 * p.write_1h) * mult,
            self.cache_read_tokens as f64 * p.read * mult,
            self.output_tokens as f64 * p.output * mult,
        ])
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Totals {
    pub calls: u64,
    pub tokens: [u64; 4],
    pub cost: [f64; 4],
    pub thinking: u64,
    pub web_searches: u64,
    pub unpriced_calls: u64,
}

impl Totals {
    pub fn add(&mut self, call: &TelemetryCall) {
        self.calls += 1;
        for (total, value) in self.tokens.iter_mut().zip(call.tokens()) {
            *total = total.saturating_add(value);
        }
        match call.cost() {
            Some(cost) => {
                for (total, value) in self.cost.iter_mut().zip(cost) {
                    *total += value;
                }
            }
            None => self.unpriced_calls += 1,
        }
        self.thinking = self.thinking.saturating_add(call.thinking_tokens);
        self.web_searches = self.web_searches.saturating_add(u64::from(call.web_searches));
    }

    pub fn total_tokens(&self) -> u64 {
        self.tokens.into_iter().fold(0, u64::saturating_add)
    }

    pub fn total_cost(&self) -> f64 {
        self.cost.iter().sum()
    }

    pub fn cache_hit(&self) -> Option<f64> {
        let prompt = self.tokens[..3].iter().map(|&tokens| tokens as f64).sum::<f64>();
        (prompt > 0.0).then(|| self.tokens[2] as f64 / prompt)
    }

    pub fn money(&self) -> String {
        if self.unpriced_calls == self.calls && self.calls > 0 {
            "Unavailable".into()
        } else if self.unpriced_calls > 0 {
            format!("${:.6} (partial)", self.total_cost())
        } else {
            format!("${:.6}", self.total_cost())
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GroupRow {
    pub label: String,
    pub detail: String,
    pub total: Totals,
}

#[derive(Debug)]
pub(crate) struct Analysis {
    pub total: Totals,
    pub models: Vec<GroupRow>,
    pub projects: Vec<GroupRow>,
    pub sessions: Vec<GroupRow>,
    /// Rows of Categories, Subagents or Over time, whichever is open.
    pub breakdown: Result<Vec<GroupRow>, &'static str>,
    pub unpriced: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Range {
    #[default]
    All,
    Week,
    Month,
    Custom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Screen {
    #[default]
    Summary,
    Models,
    Projects,
    Sessions,
    Categories,
    Subagents,
    OverTime,
}

#[derive(Debug, Default)]
pub(crate) struct Filters {
    pub provider: Option<Provider>,
    pub project: String,
    pub range: Range,
    pub from: String,
    pub through: String,
}

impl Filters {
    pub fn bounds(&self, now: i64) -> Result<(i64, i64), &'static str> {
        match self.range {
            Range::All => Ok((i64::MIN, i64::MAX)),
            Range::Week => Ok((now - 7 * 86_400, now + 1)),
            Range::Month => Ok((now - 30 * 86_400, now + 1)),
            Range::Custom => {
                let (Some(from), Some(through)) = (parse_date(&self.from), parse_date(&self.through)) else {
                    return Err("Enter both dates as YYYY-MM-DD.");
                };
                if from > through {
                    return Err("The start date must be on or before the end date.");
                }
                Ok((from, through.saturating_add(86_400)))
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct UsageAnalytics {
    pub open: bool,
    pub calls: Vec<TelemetryCall>,
    pub files: usize,
    pub bad_lines: usize,
    pub bad_files: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub filters: Filters,
    pub screen: Screen,
    /// Categories: the key to group by and the optional second level.
    pub group: Group,
    pub split: Option<Group>,
    /// Over time: the bucket size.
    pub period: Period,
    /// The reply's optional `agents` table (empty for an older bridge).
    pub agents: Vec<AgentInfo>,
    pub now: i64,
    request: Option<(u64, Instant)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnalyticsReply {
    #[serde(default)]
    calls: Vec<TelemetryCall>,
    #[serde(default)]
    files: usize,
    #[serde(default)]
    bad_lines: usize,
    #[serde(default)]
    bad_files: usize,
    #[serde(default)]
    agents: Vec<AgentInfo>,
}

impl UsageAnalytics {
    /// The calls (bridge scan plus Direct API) that pass the provider, project and date filters.
    pub(crate) fn selected<'a>(&'a self, direct: &'a [TelemetryCall]) -> Result<Vec<&'a TelemetryCall>, &'static str> {
        let (from, to) = self.filters.bounds(self.now)?;
        let query = self.filters.project.trim().to_lowercase();
        Ok(self
            .calls
            .iter()
            .chain(direct)
            .filter(|call| {
                call.timestamp >= from
                    && call.timestamp < to
                    && self.filters.provider.is_none_or(|provider| provider == call.provider)
                    && (query.is_empty() || call.project.to_lowercase().contains(&query))
            })
            .collect())
    }

    pub fn analysis(&self, direct: &[TelemetryCall]) -> Result<Analysis, &'static str> {
        let calls = self.selected(direct)?;
        let mut total = Totals::default();
        let mut unpriced = BTreeSet::new();
        let mut models = BTreeMap::<String, Totals>::new();
        let mut projects = BTreeMap::<String, Totals>::new();
        let mut sessions = BTreeMap::<(Provider, String), (String, String, Totals)>::new();
        for call in &calls {
            total.add(call);
            models.entry(call.model.clone()).or_default().add(call);
            projects.entry(if call.project.is_empty() { "Unknown project".into() } else { call.project.clone() }).or_default().add(call);
            let session = sessions.entry((call.provider, call.session_id.clone())).or_insert_with(|| {
                (if call.title.is_empty() { call.session_id.clone() } else { call.title.clone() }, call.project.clone(), Totals::default())
            });
            session.2.add(call);
            if call.cost().is_none() {
                unpriced.insert(call.model.clone());
            }
        }
        fn sorted(rows: BTreeMap<String, Totals>) -> Vec<GroupRow> {
            let mut rows: Vec<_> = rows.into_iter().map(|(label, total)| GroupRow { label, detail: String::new(), total }).collect();
            rows.sort_by(|a, b| b.total.total_tokens().cmp(&a.total.total_tokens()).then_with(|| b.total.total_cost().total_cmp(&a.total.total_cost())));
            rows
        }
        let mut session_rows: Vec<_> = sessions.into_iter().map(|((provider, _), (title, project, total))| GroupRow {
            label: title,
            detail: format!("{} · {}", provider.label(), if project.is_empty() { "Unknown project" } else { &project }),
            total,
        }).collect();
        session_rows.sort_by_key(|row| std::cmp::Reverse(row.total.total_tokens()));
        // Only the open view's grouping is worked out: this runs every frame.
        let breakdown = match self.screen {
            Screen::Categories => self.category_rows(&calls),
            Screen::Subagents => self.subagent_cards(&calls),
            Screen::OverTime => Ok(self.timeline_rows(&calls)),
            _ => Ok(Vec::new()),
        };
        Ok(Analysis { total, models: sorted(models), projects: sorted(projects), sessions: session_rows, breakdown, unpriced })
    }

    pub fn demo() -> Self {
        let now = 1_797_170_400_i64;
        let specs = [
            (0, Provider::Claude, "agy-pocket", "Skills and changes", "claude-sonnet-5-5"),
            (1, Provider::Agy, "agy-pocket", "Usage analytics", "gemini-4-neon"),
            (2, Provider::Codex, "acrux", "Audit token telemetry", "gpt-5.4"),
            (3, Provider::Gemini, "docs", "Release notes", "gemini-3-pro"),
            (4, Provider::DirectApi, "Direct API", "Standalone chat", "claude-haiku-5-5"),
        ];
        let calls = specs.into_iter().enumerate().flat_map(|(index, (day, provider, project, title, model))| {
            (0..2).map(move |part| TelemetryCall {
                timestamp: now - day * 86_400 - part * 7_200,
                provider,
                project: project.into(),
                session_id: format!("session-{day}"),
                title: title.into(),
                model: model.into(),
                input_tokens: 8_000 + index as u64 * 700 + part as u64 * 500,
                cache_write_5m_tokens: if provider == Provider::Claude { 12_000 } else { 0 },
                cache_write_1h_tokens: 0,
                cache_read_tokens: 45_000 + part as u64 * 3_000,
                output_tokens: 2_400 + index as u64 * 150,
                thinking_tokens: 600,
                web_searches: u32::from(provider == Provider::Agy),
                fast: false,
                // Even entries of the agent table are main threads, odd ones the subagent of
                // the same session; the second call of Claude and Antigravity is the subagent's.
                agent: (provider != Provider::DirectApi).then_some(index as u32 * 2 + u32::from(part == 1 && matches!(provider, Provider::Claude | Provider::Agy))),
            })
        }).collect();
        let agents = specs
            .iter()
            .enumerate()
            .flat_map(|(index, (day, provider, _, _, _))| {
                let main = AgentInfo {
                    id: format!("session-{day}"),
                    kind: "main".into(),
                    category: if matches!(provider, Provider::Codex | Provider::Gemini) { "main" } else { "main thread" }.into(),
                    category_source: "main thread".into(),
                    ..Default::default()
                };
                let (description, category) = [("Explore: layout borders", "explore"), ("Review: usage pricing", "review"), ("", "untagged"), ("", "untagged"), ("", "untagged")][index];
                let sub = AgentInfo {
                    id: format!("agent-{day}"),
                    sub: true,
                    kind: "general-purpose".into(),
                    description: description.into(),
                    category: category.into(),
                    category_source: "tag".into(),
                    depth: 1,
                };
                [main, sub]
            })
            .collect();
        Self { open: true, calls, agents, files: 10, now, ..Default::default() }
    }
}

impl NaronApp {
    pub(crate) fn open_usage(&mut self, ctx: &egui::Context) {
        self.dismiss_drawer();
        self.composer.close_popups();
        self.analytics.open = true;
        self.refresh_usage(ctx);
    }

    /// `usage:refresh` with the budgets of Settings > Agents attached for the bridge.
    pub(crate) fn usage_refresh_request(&self) -> serde_json::Value {
        request::usage_refresh_with_budgets(self.settings.agents.budgets())
    }

    pub(crate) fn refresh_usage(&mut self, ctx: &egui::Context) {
        self.analytics.now = unix_now();
        self.analytics.error = None;
        if self.conn.status() != Status::Connected {
            self.analytics.loading = false;
            self.analytics.request = None;
            return;
        }
        if self.analytics.request.is_some() {
            return;
        }
        self.analytics.loading = true;
        self.analytics.request = self.conn.send(request::usage_analytics()).map(|id| (id, Instant::now()));
        if self.analytics.request.is_none() {
            self.analytics.loading = false;
            self.analytics.error = Some("Could not reach the bridge. Direct API usage is still available.".into());
        }
        ctx.request_repaint_after(REQUEST_TIMEOUT);
    }

    pub(crate) fn ingest_usage_analytics(&mut self, events: &[ClientEvent], ctx: &egui::Context) {
        let pending = self.analytics.request.map(|(id, _)| id);
        for event in events {
            match event {
                ClientEvent::Event { event: ServerEvent::Other { kind, value }, req_id }
                    if kind == "usage:analytics" && pending == *req_id =>
                {
                    match serde_json::from_value::<AnalyticsReply>(value.clone()) {
                        Ok(reply) => {
                            self.analytics.calls = reply.calls;
                            self.analytics.agents = reply.agents;
                            self.analytics.calls.sort_by_key(|call| call.timestamp);
                            self.analytics.files = reply.files;
                            self.analytics.bad_lines = reply.bad_lines;
                            self.analytics.bad_files = reply.bad_files;
                            self.analytics.now = unix_now();
                        }
                        Err(error) => self.analytics.error = Some(format!("Could not read usage analytics: {error}")),
                    }
                    self.analytics.request = None;
                    self.analytics.loading = false;
                }
                ClientEvent::Event { event: ServerEvent::Error { message }, req_id } if pending == *req_id => {
                    self.analytics.error = Some(format!("Could not scan transcripts: {message}"));
                    self.analytics.request = None;
                    self.analytics.loading = false;
                }
                ClientEvent::SendFailed { req_id } if pending == Some(*req_id) => {
                    self.analytics.error = Some("Could not reach the bridge. Direct API usage is still available.".into());
                    self.analytics.request = None;
                    self.analytics.loading = false;
                }
                _ => {}
            }
        }
        if let Some((_, started)) = self.analytics.request {
            let left = REQUEST_TIMEOUT.saturating_sub(started.elapsed());
            if left.is_zero() {
                self.analytics.request = None;
                self.analytics.loading = false;
                self.analytics.error = Some("Transcript scanning timed out. Direct API usage is still available.".into());
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }
}

pub(crate) fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<u32>().ok()?;
    let day = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let month = month as i64;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn format_date(timestamp: i64) -> String {
    let days = timestamp.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pricing_matches_acrux_and_unknown_models_remain_unpriced() {
        let call = TelemetryCall {
            model: "claude-opus-5-5".into(),
            input_tokens: 1_000_000,
            cache_write_1h_tokens: 1_000_000,
            cache_read_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Default::default()
        };
        assert!((call.cost().unwrap().iter().sum::<f64>() - 32.2).abs() < 1e-9);
        let fast = TelemetryCall { fast: true, ..call };
        assert!((fast.cost().unwrap().iter().sum::<f64>() - 64.4).abs() < 1e-9);
        assert!(TelemetryCall { model: "unknown".into(), ..Default::default() }.cost().is_none());
    }

    #[test]
    fn custom_utc_ranges_are_validated_and_inclusive() {
        let filters = Filters { range: Range::Custom, from: "2024-02-29".into(), through: "2024-03-01".into(), ..Default::default() };
        let (from, to) = filters.bounds(0).unwrap();
        assert_eq!(format_date(from), "2024-02-29");
        assert_eq!(format_date(to - 1), "2024-03-01");
        assert!(Filters { range: Range::Custom, from: "2023-02-29".into(), through: "2024-01-01".into(), ..Default::default() }.bounds(0).is_err());
        assert!(Filters { range: Range::Custom, from: "2024-03-02".into(), through: "2024-03-01".into(), ..Default::default() }.bounds(0).is_err());
        assert_eq!(format_date(0), "1970-01-01");
        assert_eq!(format_date(1_797_170_400), "2026-12-13");
    }

    #[test]
    fn filters_and_groups_include_direct_api_and_partial_costs() {
        let mut analytics = UsageAnalytics { now: 1_000_000, ..Default::default() };
        analytics.filters.range = Range::Custom;
        analytics.filters.from = "1970-01-12".into();
        analytics.filters.through = "1970-01-12".into();
        analytics.calls = vec![
            TelemetryCall { timestamp: 950_400, provider: Provider::Claude, project: "orbit".into(), model: "claude-sonnet-5-5".into(), input_tokens: 100, output_tokens: 10, ..Default::default() },
            TelemetryCall { timestamp: 950_500, provider: Provider::DirectApi, project: "Direct API".into(), model: "custom".into(), input_tokens: 200, output_tokens: 20, ..Default::default() },
            TelemetryCall { timestamp: 1_036_800, provider: Provider::Codex, project: "orbit".into(), ..Default::default() },
        ];
        let direct = vec![TelemetryCall { timestamp: 950_600, provider: Provider::DirectApi, project: "Direct API".into(), model: "gemini-4-neon".into(), input_tokens: 300, output_tokens: 30, ..Default::default() }];
        let all = analytics.analysis(&direct).unwrap();
        assert_eq!(all.total.calls, 3);
        assert_eq!(all.total.total_tokens(), 660);
        assert_eq!(all.total.unpriced_calls, 1);
        assert!(all.total.money().contains("partial"));
        analytics.filters.provider = Some(Provider::DirectApi);
        assert_eq!(analytics.analysis(&direct).unwrap().total.calls, 2);
        analytics.filters.provider = None;
        analytics.filters.project = "orbit".into();
        assert_eq!(analytics.analysis(&direct).unwrap().total.calls, 1);
    }
}
