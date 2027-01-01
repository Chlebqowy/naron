//! Client -> server messages (without `reqId`; [`crate::client::BridgeClient`] adds it).

use crate::types::Backend;
use serde_json::{Map, Value, json};

/// Options for a new session (absent = the bridge's default).
#[derive(Debug, Clone, Default)]
pub struct NewSession {
    pub backend: Backend,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

fn obj(kind: &str, fields: Value) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), kind.into());
    if let Value::Object(f) = fields {
        for (k, v) in f {
            if !v.is_null() {
                m.insert(k, v);
            }
        }
    }
    Value::Object(m)
}

pub fn new_session(o: &NewSession) -> Value {
    obj(
        "session:new",
        json!({"backend": o.backend.as_str(), "cwd": o.cwd, "title": o.title, "mode": o.mode, "model": o.model, "effort": o.effort}),
    )
}

/// The reply (`session:prompt_result`) only comes when the turn ends: drive the UI from events.
pub fn prompt(session_id: &str, text: &str, backend: Backend) -> Value {
    obj("session:prompt", json!({"sessionId": session_id, "text": text, "backend": backend.as_str()}))
}

/// Sends a prompt with optional model-generated title settings (ignored by older bridges).
pub fn prompt_with_title(
    session_id: &str,
    text: &str,
    backend: Backend,
    auto_title: bool,
    title_prompt: Option<&str>,
) -> Value {
    let custom_prompt = title_prompt.map(str::trim).filter(|s| !s.is_empty());
    obj(
        "session:prompt",
        json!({
            "sessionId": session_id,
            "text": text,
            "backend": backend.as_str(),
            "autoTitle": auto_title,
            "titlePrompt": custom_prompt,
        }),
    )
}

/// Keeps a prompt from changing files or running commands, whatever the chat's mode is; it may read and
/// use the web. Only hosts with the feature `readOnly` do so: others ignore it.
pub fn read_only(mut prompt: Value) -> Value {
    prompt["readOnly"] = true.into();
    prompt
}

pub fn edit_queued(session_id: &str, id: &str, text: &str) -> Value {
    json!({ "type": "session:edit_queued", "sessionId": session_id, "queueId": id, "text": text })
}

pub fn cancel(session_id: &str) -> Value {
    obj("session:cancel", json!({"sessionId": session_id}))
}

/// Pause all work (`flow:pause`; the reply is `flow:result`). Only for hosts whose hello lists the
/// `flow` feature. `session_id` is the session on screen, saved even when idle.
pub fn flow_pause(session_id: Option<&str>) -> Value {
    obj("flow:pause", json!({"sessionId": session_id}))
}

/// Resume what `flow_pause` saved.
pub fn flow_unpause() -> Value {
    obj("flow:unpause", json!({}))
}

/// The session was shown (`session:seen`, no reply): the host clears its unread mark. Only for hosts
/// whose hello lists the `flow` feature.
pub fn session_seen(session_id: &str) -> Value {
    obj("session:seen", json!({"sessionId": session_id}))
}

/// The app's Autoresume setting (`flow:options`); the host keeps it, so it holds with the app closed.
pub fn flow_options(autoresume: bool) -> Value {
    obj("flow:options", json!({"autoresume": autoresume}))
}

/// `/resend`: the host sends the messages the agent never saw, as one prompt.
pub fn flow_resend(session_id: &str) -> Value {
    obj("flow:resend", json!({"sessionId": session_id}))
}

/// `/rollover`: the host has the session write a handoff, starts a fresh session and has it pick the
/// handoff up. The reply (`flow:result`, with `newSessionId`) comes when the fresh session was started.
pub fn flow_rollover(session_id: &str) -> Value {
    obj("flow:rollover", json!({"sessionId": session_id}))
}

pub fn history(session_id: &str) -> Value {
    obj("session:history", json!({"sessionId": session_id}))
}

pub fn rename(session_id: &str, title: &str) -> Value {
    obj("session:rename", json!({"sessionId": session_id, "title": title.chars().take(80).collect::<String>()}))
}

pub fn delete(session_ids: &[String]) -> Value {
    obj("session:delete", json!({"sessionIds": session_ids}))
}

pub fn set_mode(session_id: &str, mode_id: &str, backend: Backend) -> Value {
    obj("session:set_mode", json!({"sessionId": session_id, "modeId": mode_id, "backend": backend.as_str()}))
}

pub fn set_model(session_id: &str, model_id: &str, backend: Backend) -> Value {
    obj("session:set_model", json!({"sessionId": session_id, "modelId": model_id, "backend": backend.as_str()}))
}

pub fn set_effort(session_id: &str, effort: &str) -> Value {
    obj("session:set_effort", json!({"sessionId": session_id, "effort": effort}))
}

pub fn set_cwd(session_id: Option<&str>, cwd: &str, create_new: bool, backend: Backend) -> Value {
    obj("session:set_cwd", json!({"sessionId": session_id, "cwd": cwd, "createNew": create_new, "backend": backend.as_str()}))
}

pub fn list_dirs(path: Option<&str>, base_cwd: Option<&str>, include_files: bool) -> Value {
    obj("fs:list_dirs", json!({"path": path, "baseCwd": base_cwd, "includeFiles": include_files}))
}

pub fn fs_create(dir: &str, name: &str, kind: &str, base_cwd: Option<&str>) -> Value {
    obj("fs:create", json!({"dir": dir, "name": name, "kind": kind, "baseCwd": base_cwd}))
}

pub fn file_open(path: &str, cwd: Option<&str>) -> Value {
    obj("file:open", json!({"path": path, "cwd": cwd}))
}

pub fn file_trash(path: &str) -> Value {
    obj("file:trash", json!({"path": path}))
}

pub fn file_read(path: &str, cwd: Option<&str>) -> Value {
    obj("file:read", json!({"path": path, "cwd": cwd}))
}

pub fn file_write(path: &str, cwd: Option<&str>, content: &str) -> Value {
    obj("file:write", json!({"path": path, "cwd": cwd, "content": content}))
}

/// Hex mode. Reply: `file:content` with `contentBase64`.
pub fn file_read_bytes(path: &str, cwd: Option<&str>) -> Value {
    obj("file:read_bytes", json!({"path": path, "cwd": cwd}))
}

/// Hex mode. Reply: `file:saved`.
pub fn file_write_bytes(path: &str, cwd: Option<&str>, content_base64: &str) -> Value {
    obj("file:write_bytes", json!({"path": path, "cwd": cwd, "contentBase64": content_base64}))
}

/// An image of the chat (hosts with the `images` feature). Reply: `image:content {path, mime, mtimeMs,
/// contentBase64}` or `{error}`; `{unchanged}` when the file still has `mtime_ms` (0 = not loaded yet).
pub fn image_read(path: &str, cwd: &str, mtime_ms: f64) -> Value {
    obj("image:read", json!({"path": path, "cwd": (!cwd.is_empty()).then_some(cwd), "mtimeMs": (mtime_ms > 0.0).then_some(mtime_ms)}))
}

/// A picked image for the next prompt. Reply: `image:uploaded {path}` or `{error}`.
pub fn image_upload(name: &str, content_base64: &str) -> Value {
    obj("image:upload", json!({"name": name, "contentBase64": content_base64}))
}

/// The host's micro config. Reply: `editor:config {settings, bindings}`, each text or null.
pub fn editor_config() -> Value {
    obj("editor:config", json!({}))
}

/// The file as git's HEAD has it. Reply: `file:baseline {content}`, null when untracked.
pub fn file_baseline(path: &str, cwd: Option<&str>) -> Value {
    obj("file:baseline", json!({"path": path, "cwd": cwd}))
}

/// Answer a permission request. `rpc_id` exactly as received.
pub fn permission(rpc_id: &Value, option_id: &str) -> Value {
    obj("permission:respond", json!({"rpcId": rpc_id, "optionId": option_id}))
}

pub fn permission_cancelled(rpc_id: &Value, option_id: &str) -> Value {
    obj("permission:respond", json!({"rpcId": rpc_id, "optionId": option_id, "cancelled": true}))
}

/// Answer an AskUserQuestion card: question text -> chosen label(s), comma-joined for multi-select.
pub fn answer_questions(rpc_id: &Value, answers: &[(String, Vec<String>)]) -> Value {
    let answers: Map<String, Value> = answers.iter().map(|(q, labels)| (q.clone(), Value::String(labels.join(", ")))).collect();
    obj("permission:respond", json!({"rpcId": rpc_id, "optionId": "answer", "answers": answers}))
}

pub fn skip_questions(rpc_id: &Value) -> Value {
    obj("permission:respond", json!({"rpcId": rpc_id, "optionId": "reject_once", "cancelled": true}))
}

pub fn usage_refresh() -> Value {
    obj("usage:refresh", json!({}))
}

/// `usage:refresh` carrying the token budgets from Settings > Agents (optional `budgets`:
/// `agy5h`, `agy7d`, `claude5h`, `claude7d`). Old bridges ignore the field.
pub fn usage_refresh_with_budgets(budgets: [Option<u64>; 4]) -> Value {
    let [agy5h, agy7d, claude5h, claude7d] = budgets;
    obj("usage:refresh", json!({ "budgets": { "agy5h": agy5h, "agy7d": agy7d, "claude5h": claude5h, "claude7d": claude7d } }))
}

/// Reply: `usage:analytics {calls, files, badLines, badFiles}`.
pub fn usage_analytics() -> Value {
    obj("usage:analytics", json!({}))
}

/// Reply: `skills:list {skills}` with the project and user skills visible to this agent.
pub fn skills_list(backend: Backend, cwd: &str) -> Value {
    obj("skills:list", json!({"backend": backend.as_str(), "cwd": cwd}))
}

/// Completions for the end of a shell's draft. Reply: `shell:complete {start, items: [{label,
/// kind, insert}]}`; `insert` replaces the line from byte `start`. Feature `shellComplete`.
pub fn shell_complete(line: &str, cwd: &str, shell_id: Option<&str>, bash: bool) -> Value {
    obj("shell:complete", json!({"line": line, "cwd": cwd, "shellId": shell_id, "bash": bash}))
}

/// The project's build and test commands. Reply: `tasks:list {dir, name, file, error, tasks:
/// [{name, command, own}]}`. Feature `tasks`. When `shell_id` is `Some`, the host looks up that
/// shell's current folder (`""` for the primary shell) before falling back to `cwd`.
pub fn tasks_list(cwd: &str, shell_id: Option<&str>, bash: bool) -> Value {
    match shell_id {
        Some(id) => obj("tasks:list", json!({"cwd": cwd, "shellId": id, "bash": bash})),
        None => obj("tasks:list", json!({"cwd": cwd})),
    }
}

/// Speech on the computer (features `hear` and `speak`; `id` is the phone's own). After `start`
/// come `speech:heard {id, state: notice|ready|partial|final|failed, text}`; `audio` is 16 kHz mono
/// 16-bit sound and belongs after `ready`.
pub fn speech_start(id: u64, language: &str) -> Value {
    obj("speech:start", json!({"id": id, "language": language}))
}

pub fn speech_audio(id: u64, pcm: &[u8]) -> Value {
    obj("speech:audio", json!({"id": id, "data": crate::pty::encode_base64(pcm)}))
}

/// `keep`: the text so far still comes, as `final`.
pub fn speech_stop(id: u64, keep: bool) -> Value {
    obj("speech:stop", json!({"id": id, "keep": keep}))
}

/// Reply: `speech:said {id, rate, data}` (mono 16-bit sound) or `speech:said {id, error}`.
pub fn speech_say(id: u64, text: &str, language: &str) -> Value {
    obj("speech:say", json!({"id": id, "text": text, "language": language}))
}

pub fn cmd_exec(kind: &str, command: Option<&str>, args: Option<&[String]>, cwd: Option<&str>) -> Value {
    obj("cmd:exec", json!({"kind": kind, "command": command, "args": args, "cwd": cwd}))
}

/// Reply: `git:log {root, headBranch, headHash, commits, refs}` (or `error`).
pub fn git_log(cwd: Option<&str>, limit: usize) -> Value {
    obj("git:log", json!({"cwd": cwd, "limit": limit}))
}

/// Reply: `git:commit_files {hash, files}` (or `error`).
pub fn git_commit_files(cwd: Option<&str>, hash: &str) -> Value {
    obj("git:commit_files", json!({"cwd": cwd, "hash": hash}))
}

/// Reply: `git:file_diff {hash, path, fullPath, oldLabel, newLabel, oldContent, newContent}` (or `error`).
pub fn git_file_diff(cwd: Option<&str>, hash: &str, path: &str, old_path: Option<&str>) -> Value {
    obj("git:file_diff", json!({"cwd": cwd, "hash": hash, "path": path, "oldPath": old_path}))
}

pub fn git_sync(cwd: Option<&str>) -> Value {
    obj("git:sync", json!({"cwd": cwd}))
}

/// Reply: `git:checkout {ok, target}` (or `error`).
pub fn git_checkout(cwd: Option<&str>, hash: &str, branch: Option<&str>) -> Value {
    obj("git:checkout", json!({"cwd": cwd, "hash": hash, "branch": branch}))
}

pub fn bridge_restart() -> Value {
    obj("bridge:restart", json!({}))
}

pub fn bridge_run_setup() -> Value {
    obj("bridge:run_setup", json!({}))
}

pub fn setup_install(backend: Backend) -> Value {
    obj(&format!("setup:install_{}", backend.as_str()), json!({}))
}

pub fn setup_update(backend: Backend) -> Value {
    obj("setup:update", json!({"target": backend.as_str()}))
}

pub fn auth_start(backend: Backend) -> Value {
    obj("auth:start", json!({"backend": backend.as_str()}))
}

pub fn auth_input(backend: Backend, text: &str) -> Value {
    obj("auth:input", json!({"backend": backend.as_str(), "text": text}))
}

pub fn auth_cancel(backend: Backend) -> Value {
    obj("auth:cancel", json!({"backend": backend.as_str()}))
}

pub fn logs_read() -> Value {
    obj("logs:read", json!({}))
}

pub fn logs_set_terminal(enabled: bool) -> Value {
    obj("logs:set_terminal", json!({"enabled": enabled}))
}

pub fn versions_refresh() -> Value {
    obj("versions:refresh", json!({}))
}

pub fn termux_appearance_status() -> Value {
    obj("termux:appearance_status", json!({}))
}

pub fn termux_appearance_apply(theme: &str, agent: &str, palette: Option<Value>, sync_only: bool) -> Value {
    obj(
        "termux:appearance_apply",
        json!({"theme": theme, "agent": agent, "palette": palette, "syncOnly": sync_only}),
    )
}

pub fn termux_appearance_restore(backup: &str) -> Value {
    obj("termux:appearance_restore", json!({ "backup": backup }))
}

pub fn bridge_enable_lan() -> Value {
    obj("bridge:enable_lan", json!({}))
}

// ---- auth status, pairing, bridge update ----

/// Reply: `auth:status {authStatus}` (also pushed after sign-in as `auth:done`).
pub fn auth_status() -> Value {
    obj("auth:status", json!({}))
}

/// Reply: `bridge:pairing_info {pairing}`.
pub fn pairing_info() -> Value {
    obj("bridge:pairing_info", json!({}))
}

/// Phone host only: the codes match (or don't). No reply; `pair:ended` follows.
pub fn pair_decide(accept: bool) -> Value {
    obj("pair:decide", json!({ "accept": accept }))
}

/// Phone host only: revoke every paired device. Reply: `pair:forgotten`.
pub fn pair_forget() -> Value {
    obj("pair:forget", json!({}))
}

/// Termux only: push the bridge scripts (file name -> base64 bytes; the bridge accepts only
/// `package.json, server.mjs, pty-helper.py, termux-setup.sh, install-{agy,claude,codex}.sh,
/// bridge-version.txt`), then it re-runs setup and restarts (the socket drops). Reply
/// `bridge:update_started {written, buildTag}` or `bridge:error`.
pub fn bridge_update_files(files_b64: &[(String, String)], build_tag: &str) -> Value {
    let files: Map<String, Value> = files_b64.iter().map(|(k, v)| (k.clone(), Value::String(v.clone()))).collect();
    obj("bridge:update_files", json!({"files": files, "buildTag": build_tag}))
}

// ---- Claude Remote Control (PC bridges) ----

/// Reply and broadcast: `claude:rc_status {rc}`.
pub fn claude_rc_start(cwd: Option<&str>) -> Value {
    obj("claude:rc_start", json!({"cwd": cwd}))
}

pub fn claude_rc_stop() -> Value {
    obj("claude:rc_stop", json!({}))
}

pub fn claude_rc_status() -> Value {
    obj("claude:rc_status", json!({}))
}

// ---- setup sync (agent config dirs through git) ----

/// `sync:configure`: stores the given fields in the bridge's `naron-config.json` (absent = kept).
/// Fields: `autoSyncCloud, autoSyncAgentSetup, cloudRepoUrl, cloudBranch, cloudLocations,
/// activeCloudLocationId, setupRepoUrl, claudeBranch, geminiBranch, syncGemini, setupBaseAgent,
/// setupTargets`. Prefer `SyncConfig::configure_request` / `CloudConfig::configure_request`.
/// Reply: `sync:configured`.
pub fn sync_configure(fields: &Value) -> Value {
    obj("sync:configure", fields.clone())
}

/// `sync:status` / `sync:pull` / `sync:push` (`action` = `status|pull|push`). Reply: `sync:result`.
/// `message` is an optional commit message for push.
pub fn sync_action(action: &str, cfg: &crate::sync::SyncConfig, message: Option<&str>) -> Value {
    let t = |k: &str| cfg.targets.get(k).cloned().unwrap_or_default();
    obj(
        &format!("sync:{action}"),
        json!({
            "repoUrl": cfg.repo_url,
            "branch": t("claude").branch,
            "geminiBranch": t("gemini").branch,
            "syncGemini": t("gemini").enabled,
            "baseAgent": cfg.base_agent,
            "targets": cfg.targets,
            "message": message,
        }),
    )
}

/// `sync:merge_branch`. Reply: `sync:branch_result`.
pub fn sync_merge_branch(cfg: &crate::sync::SyncConfig, other_branch: &str, direction: crate::sync::BranchSyncDirection) -> Value {
    let base = cfg.targets.get(&cfg.base_agent).map(|t| t.branch.clone()).unwrap_or_else(|| cfg.branch.clone());
    obj(
        "sync:merge_branch",
        json!({"repoUrl": cfg.repo_url, "baseAgent": cfg.base_agent, "baseBranch": base, "otherBranch": other_branch, "direction": direction.as_str(), "targets": cfg.targets}),
    )
}

/// `sync:all`: syncs everything configured on the bridge. Reply: `sync:all_result`
/// (and a `sync:auto_report` broadcast when something ran).
pub fn sync_all() -> Value {
    obj("sync:all", json!({}))
}

/// `config_host:push`: uploads portable app settings JSON to a dedicated Git branch.
/// Reply: `config_host:result`.
pub fn config_host_push(repo_url: &str, branch: &str, content: &str) -> Value {
    obj(
        "config_host:push",
        json!({"repoUrl": repo_url, "branch": branch, "content": content}),
    )
}

/// `config_host:pull`: downloads portable app settings JSON from a dedicated Git branch.
/// Reply: `config_host:result`.
pub fn config_host_pull(repo_url: &str, branch: &str) -> Value {
    obj(
        "config_host:pull",
        json!({"repoUrl": repo_url, "branch": branch}),
    )
}

// ---- cloud conversations ----

fn cloud_fields(loc: &crate::sync::CloudLocation, with_repo: bool) -> Value {
    json!({
        "locationId": loc.id,
        "name": loc.name,
        "localPath": loc.local_path.clone().unwrap_or_default(),
        "repoUrl": if with_repo { loc.repo_url.as_str() } else { "" },
        "branch": if loc.branch.is_empty() { "main" } else { loc.branch.as_str() },
    })
}

/// `cloud:init`. Reply: `cloud:inited`.
pub fn cloud_init(loc: &crate::sync::CloudLocation) -> Value {
    obj("cloud:init", cloud_fields(loc, true))
}

/// `cloud:status` / `cloud:sync` (`action` = `status|sync`). Reply: `cloud:result`.
pub fn cloud_action(action: &str, loc: &crate::sync::CloudLocation) -> Value {
    obj(&format!("cloud:{action}"), cloud_fields(loc, true))
}

/// `cloud:list`; `location_id` filters (None = all). Reply: `cloud:list {ok, conversations}`.
pub fn cloud_list(location_id: Option<&str>) -> Value {
    obj("cloud:list", json!({"locationId": location_id}))
}

/// `cloud:save`. `push` = the web's `cloudConfig.enabled && loc.enabled && repoUrl` (sets `autoPush`
/// and sends the repo URL). Reply: `cloud:saved`.
pub fn cloud_save(id: &str, title: &str, backend: Backend, cwd: &str, messages: &[crate::sync::CloudMessage], queued: &[String], loc: &crate::sync::CloudLocation, push: bool) -> Value {
    let mut v = cloud_fields(loc, push);
    v["id"] = json!(id);
    v["title"] = json!(title);
    v["backend"] = json!(backend.as_str());
    v["cwd"] = json!(cwd);
    v["messages"] = json!(messages);
    v["queued"] = json!(queued);
    v["autoPush"] = json!(push && !loc.repo_url.is_empty());
    obj("cloud:save", v)
}

/// `cloud:load`. Reply: `cloud:loaded {conversation}` or `bridge:error`.
pub fn cloud_load(id: &str, location_id: Option<&str>, local_path: Option<&str>) -> Value {
    obj("cloud:load", json!({"id": id, "locationId": location_id.unwrap_or(""), "localPath": local_path.unwrap_or("")}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_match_the_bridge() {
        assert_eq!(prompt("claude-1", "hi", Backend::Claude), json!({"type": "session:prompt", "sessionId": "claude-1", "text": "hi", "backend": "claude"}));
        assert_eq!(new_session(&NewSession { backend: Backend::Codex, ..Default::default() }), json!({"type": "session:new", "backend": "codex"}));
        assert_eq!(permission(&json!(5), "allow_once"), json!({"type": "permission:respond", "rpcId": 5, "optionId": "allow_once"}));
        assert_eq!(skills_list(Backend::Claude, "/work"), json!({"type": "skills:list", "backend": "claude", "cwd": "/work"}));
        let a = answer_questions(&json!("r"), &[("Which?".into(), vec!["A".into(), "B".into()])]);
        assert_eq!(a["answers"]["Which?"], "A, B");
        assert_eq!(rename("s", &"x".repeat(100))["title"].as_str().unwrap().len(), 80);
    }
}
