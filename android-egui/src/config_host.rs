//! Portable Naron app configuration for Git sync (Settings > Sync > "Naron config in Git").
//!
//! Ported from Acrux's `src/orbit/config_host.rs`: serializes user preferences, themes, look
//! overrides, agent defaults, and keyboard shortcuts while stripping bridge tokens, Direct API
//! keys, and machine-local targets/paths. The bridge runs the Git push/pull in a child process
//! (`bridge/config-host.mjs`).

use std::collections::BTreeMap;

use naron_proto::Backend;
use naron_proto::sync::{CloudConfig, SyncConfig};
use serde::{Deserialize, Serialize};

use crate::chat_subagents::SubagentVisibility;
use crate::look::LookPrefs;
use crate::settings::{AgentDefaults, CustomPalette, FilesFoldMode, FontMode, Settings, ThemeMode};

pub const DEFAULT_BRANCH: &str = "naron-config";

/// Stored locally in `Settings::config_host`: where this device syncs its app config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppConfigSync {
    pub repo_url: String,
    pub branch: String,
}

impl Default for AppConfigSync {
    fn default() -> Self {
        Self { repo_url: String::new(), branch: DEFAULT_BRANCH.into() }
    }
}

impl AppConfigSync {
    pub fn clean(&mut self) {
        self.repo_url = self.repo_url.trim().to_owned();
        let b = self.branch.trim();
        self.branch = if b.is_empty() { DEFAULT_BRANCH.into() } else { b.to_owned() };
    }
}

/// Subset of [`Settings`] safe to store in a private Git branch and share across devices.
/// Bridge targets/tokens, Direct API keys, ToS records, launcher icon alias, and local paths
/// are intentionally excluded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PortableSettings {
    pub agent: Backend,
    pub effects: String,
    pub follow_agent: bool,
    pub theme: ThemeMode,
    pub look: LookPrefs,
    pub font: FontMode,
    pub custom_palette: CustomPalette,
    pub custom_themes: Vec<crate::settings::CustomTheme>,
    pub active_custom_theme: Option<String>,
    pub session_split: f32,
    pub editor_pref: String,
    pub shell_bash: bool,
    pub expand_tools_by_default: bool,
    pub subagent_visibility: SubagentVisibility,
    pub files_fold_default: FilesFoldMode,
    pub agents: AgentDefaults,
    pub shortcuts: BTreeMap<String, String>,
    pub cloud: CloudConfig,
    pub sync: SyncConfig,
}

impl Default for PortableSettings {
    fn default() -> Self {
        Self::from_settings(&Settings::default())
    }
}

impl PortableSettings {
    pub fn from_settings(s: &Settings) -> Self {
        let mut cloud = s.cloud.clone();
        // Local folder overrides are machine-specific; strip before uploading.
        for loc in &mut cloud.locations {
            loc.local_path = None;
        }
        let mut agents = s.agents.clone();
        agents.clean();
        Self {
            agent: s.agent,
            effects: s.effects.clone(),
            follow_agent: s.follow_agent,
            theme: s.theme,
            look: s.look.clone(),
            font: s.font,
            custom_palette: s.custom_palette.clone(),
            custom_themes: s.custom_themes.clone(),
            active_custom_theme: s.active_custom_theme.clone(),
            session_split: s.session_split,
            editor_pref: s.editor_pref.clone(),
            shell_bash: s.shell_bash,
            expand_tools_by_default: s.expand_tools_by_default,
            subagent_visibility: s.subagent_visibility,
            files_fold_default: s.files_fold_default,
            agents,
            shortcuts: crate::keyboard::shortcuts::clean(&s.shortcuts),
            cloud,
            sync: s.sync.clone(),
        }
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| format!("Failed to serialize settings: {e}"))
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("Invalid Naron settings JSON: {e}"))
    }

    /// Merge downloaded portable settings into `local`, preserving all device-local targets,
    /// tokens, Direct API keys, local paths, and config-host coordinates.
    pub fn apply_to(&self, local: &mut Settings) {
        local.agent = self.agent;
        local.effects.clone_from(&self.effects);
        local.follow_agent = self.follow_agent;
        local.theme = self.theme;
        local.look = self.look.clone();
        local.font = self.font;
        local.custom_palette = self.custom_palette.clone();
        local.custom_themes = self.custom_themes.clone();
        local.active_custom_theme = self.active_custom_theme.clone();
        local.repair();
        local.session_split = self.session_split;
        local.editor_pref.clone_from(&self.editor_pref);
        local.shell_bash = self.shell_bash;
        local.expand_tools_by_default = self.expand_tools_by_default;
        local.subagent_visibility = self.subagent_visibility;
        local.files_fold_default = self.files_fold_default;
        let mut agents = self.agents.clone();
        agents.clean();
        local.agents = agents;
        // Apply only valid shortcut overrides; ignore malformed ones rather than breaking keys.
        let cleaned_keys = crate::keyboard::shortcuts::clean(&self.shortcuts);
        if crate::keyboard::shortcuts::apply(&cleaned_keys).is_ok() {
            local.shortcuts = cleaned_keys;
        }
        // Merge cloud locations while preserving any local folder override already set on this device.
        let mut cloud = self.cloud.clone();
        for loc in &mut cloud.locations {
            if let Some(own) = local.cloud.locations.iter().find(|l| l.id == loc.id) {
                loc.local_path.clone_from(&own.local_path);
            }
        }
        local.cloud = crate::settings::clean_cloud(&cloud);
        local.sync = crate::settings::clean_sync(&self.sync);
        local.repair();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{BridgeTarget, TargetKind};

    #[test]
    fn secrets_and_device_targets_never_leave_the_device() {
        let mut local = Settings { theme: ThemeMode::Laptop, ..Settings::default() };
        local.shortcuts.insert("Ctrl+B".into(), "F8".into());
        local.targets.push(BridgeTarget {
            id: "work-pc".into(),
            kind: TargetKind::Pc,
            label: "Work PC".into(),
            url: "https://10.0.0.5:8787".into(),
            hide_url: true,
            token: "super-secret-bridge-token".into(),
            fingerprint: Some("sha256:abcd".into()),
            deck_paired: true,
            default_workspace: "/secret/path".into(),
        });
        local.direct_api.anthropic.enabled = true;
        local.direct_api.anthropic.api_key = "sk-ant-secret-key".into();
        local.direct_api.anthropic.model = "claude-sonnet-5-5".into();
        local.cloud.locations[0].local_path = Some("/home/local/cloud".into());

        let json = PortableSettings::from_settings(&local).to_json().unwrap();
        assert!(!json.contains("super-secret-bridge-token"));
        assert!(!json.contains("sk-ant-secret-key"));
        assert!(!json.contains("work-pc"));
        assert!(!json.contains("/home/local/cloud"));

        let parsed = PortableSettings::from_json(&json).unwrap();
        let mut target = local.clone();
        target.theme = ThemeMode::Dark;
        target.shortcuts.clear();
        parsed.apply_to(&mut target);

        assert_eq!(target.theme, ThemeMode::Laptop);
        assert_eq!(target.shortcuts.get("Ctrl+B").map(String::as_str), Some("F8"));
        assert_eq!(target.targets.last().unwrap().token, "super-secret-bridge-token");
        assert_eq!(target.direct_api.anthropic.api_key, "sk-ant-secret-key");
        assert_eq!(target.cloud.locations[0].local_path.as_deref(), Some("/home/local/cloud"));
    }

    #[test]
    fn malformed_json_is_rejected() {
        assert!(PortableSettings::from_json("{not valid").is_err());
    }
}
