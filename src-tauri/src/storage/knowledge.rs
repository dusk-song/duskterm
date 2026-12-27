use super::{
    normalize_optional_text, now_millis, validate_io_path, write_json_atomic, SharedStorageState,
    StorageState,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
};
use uuid::Uuid;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CommandKnowledgeEntry {
    pub id: String,
    pub title: String,
    pub command: String,
    pub trigger: Option<String>,
    pub tags: Vec<String>,
    pub description: Option<String>,
    pub favorite: bool,
    pub safety_level: String,
    pub execution_policy: String,
    pub usage_count: u64,
    pub last_used_at: Option<u64>,
    pub created_at: u64,
    pub updated_at: u64,
    pub legacy_source: Option<String>,
    // 未指定分类的旧条目由界面沿用首个标签，空字符串表示明确移出分类。
    pub category: Option<String>,
    // 独立拦截规则不进入终端候选。缺省时保留旧敏感命令的正则语义。
    pub rule_kind: Option<String>,
    pub template_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub parameter_defaults: HashMap<String, String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct CommandKnowledgeStorageData {
    schema_version: u16,
    entries: Vec<CommandKnowledgeEntry>,
}

impl Default for CommandKnowledgeStorageData {
    fn default() -> Self {
        Self {
            schema_version: 1,
            entries: Vec::new(),
        }
    }
}

fn parse_library(content: &str) -> Result<CommandKnowledgeStorageData, String> {
    let data: CommandKnowledgeStorageData =
        serde_json::from_str(content).map_err(|e| format!("知识库格式损坏，已停止写入。{e}"))?;
    if data.schema_version != 1 {
        return Err("不支持此知识库版本".into());
    }
    let mut ids = HashSet::new();
    for entry in &data.entries {
        if entry.id.trim().is_empty()
            || !ids.insert(entry.id.trim())
            || entry.title.trim().is_empty()
            || entry.command.trim().is_empty()
        {
            return Err("知识库包含空字段或重复 ID，已停止写入".into());
        }
    }
    Ok(data)
}

fn read_library(state: &StorageState) -> Result<Option<CommandKnowledgeStorageData>, String> {
    match fs::read_to_string(state.get_command_knowledge_path()) {
        Ok(content) => parse_library(&content).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

// 统计独立落盘，使用命令不会更新时间戳或占用上一个可恢复的版本。
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    usage_count: u64,
    last_used_at: u64,
}

fn read_usage(state: &StorageState) -> Result<HashMap<String, Usage>, String> {
    match fs::read(state.app_dir.join("command_knowledge_usage.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(e.to_string()),
    }
}

fn load_command_knowledge_storage_data(
    state: &StorageState,
) -> Result<CommandKnowledgeStorageData, String> {
    let mut data = read_library(state)?.unwrap_or_default();
    // 统计异常不应阻断安全规则的加载。
    if let Ok(stats) = read_usage(state) {
        for entry in &mut data.entries {
            if let Some(usage) = stats.get(&entry.id) {
                entry.usage_count = entry.usage_count.max(usage.usage_count);
                entry.last_used_at = entry.last_used_at.max(Some(usage.last_used_at));
            }
        }
    }
    Ok(data)
}

#[tauri::command]
pub fn record_command_knowledge_usage(
    state: tauri::State<'_, SharedStorageState>,
    id: String,
    usage_count: u64,
) -> Result<Usage, String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    record_usage(&state, id, usage_count)
}

fn record_usage(state: &StorageState, id: String, usage_count: u64) -> Result<Usage, String> {
    let mut stats = read_usage(state)?;
    let previous = stats.get(&id).map_or(0, |v| v.usage_count);
    let usage = Usage {
        usage_count: previous.max(usage_count).saturating_add(1),
        last_used_at: now_millis(),
    };
    stats.insert(id, usage.clone());
    write_json_atomic(&state.app_dir.join("command_knowledge_usage.json"), &stats)?;
    Ok(usage)
}

pub(crate) fn command_requires_ai_approval(
    state: &SharedStorageState,
    command: &str,
    require_knowledge_file: bool,
) -> Result<bool, String> {
    let content = {
        let state = state.lock().map_err(|_| "命令知识库不可用")?;
        match fs::read_to_string(state.get_command_knowledge_path()) {
            Ok(content) => content,
            Err(error)
                if !require_knowledge_file && error.kind() == std::io::ErrorKind::NotFound =>
            {
                return Ok(false)
            }
            Err(error) => return Err(error.to_string()),
        }
    };
    knowledge_matches_sensitive_command(&content, command)
}

fn knowledge_matches_sensitive_command(content: &str, command: &str) -> Result<bool, String> {
    let data = parse_library(content)?;
    let rules: Vec<_> = data
        .entries
        .iter()
        .filter(|entry| matches!(entry.safety_level.as_str(), "sensitive" | "dangerous"))
        .map(|entry| {
            if entry.rule_kind.as_deref() == Some("literal") {
                regex::escape(entry.command.trim())
            } else {
                entry.command.trim().to_owned()
            }
        })
        .filter(|pattern| !pattern.is_empty())
        .collect();
    if rules.is_empty() {
        return Ok(false);
    }
    // An unsupported pattern must keep manual approval available.
    let matcher = regex::RegexSetBuilder::new(rules)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(matcher.is_match(command.trim())
        || command.lines().any(|line| matcher.is_match(line.trim())))
}

fn save_command_knowledge_storage_data(
    state: &StorageState,
    data: &CommandKnowledgeStorageData,
) -> Result<(), String> {
    let path = state.get_command_knowledge_path();
    // 批量写入和迁移也必须先验证旧文件，不能用空库覆盖损坏的内容。
    if let Some(previous) = read_library(state)? {
        write_json_atomic(&path.with_extension("json.bak"), &previous)?;
    }
    write_json_atomic(&path, data)
}

fn restore_library(state: &StorageState) -> Result<CommandKnowledgeStorageData, String> {
    let path = state.get_command_knowledge_path();
    let backup = path.with_extension("json.bak");
    let content = fs::read_to_string(&backup).map_err(|e| format!("无法读取知识库备份。{e}"))?;
    let restored = parse_library(&content)?;
    // 恢复前保留原始字节，不将可能损坏的文件轮换成有效备份。
    if path.try_exists().map_err(|e| e.to_string())? {
        fs::copy(
            &path,
            path.with_extension(format!("{}.before-restore", now_millis())),
        )
        .map_err(|e| e.to_string())?;
    }
    write_json_atomic(&path, &restored)?;
    load_command_knowledge_storage_data(state)
}

#[tauri::command]
pub fn restore_command_knowledge(
    state: tauri::State<'_, SharedStorageState>,
) -> Result<Vec<CommandKnowledgeEntry>, String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    Ok(restore_library(&state)?.entries)
}

fn normalize_command_knowledge_entry(
    mut entry: CommandKnowledgeEntry,
) -> Result<CommandKnowledgeEntry, String> {
    entry.id = entry.id.trim().to_string();
    if entry.id.is_empty() {
        entry.id = Uuid::new_v4().to_string();
    }

    entry.title = entry.title.trim().to_string();
    entry.command = entry.command.trim().to_string();
    if entry.title.is_empty() {
        return Err("Command knowledge title is required".to_string());
    }
    if entry.command.is_empty() {
        return Err("Command knowledge command is required".to_string());
    }

    entry.trigger = normalize_optional_text(entry.trigger);
    entry.description = normalize_optional_text(entry.description);
    entry.legacy_source = normalize_optional_text(entry.legacy_source);
    entry.tags = entry
        .tags
        .into_iter()
        .filter_map(|tag| {
            let trimmed = tag.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        })
        .collect();

    entry.safety_level = match entry.safety_level.trim() {
        "sensitive" => "sensitive".to_string(),
        "dangerous" => "dangerous".to_string(),
        _ => "normal".to_string(),
    };

    if let Some(kind) = entry.rule_kind.as_deref() {
        if !matches!(kind, "literal" | "regex") || entry.safety_level == "normal" {
            return Err("无效的安全规则类型或级别".into());
        }
        if entry.command.contains(['\n', '\r']) || entry.command.encode_utf16().count() > 180 {
            return Err("安全规则须为单行，最多 180 个字符".into());
        }
        if kind == "regex" {
            regex::RegexBuilder::new(&entry.command)
                .size_limit(1 << 20)
                .build()
                .map_err(|e| format!("无效的正则表达式。{e}"))?;
        }
    }
    entry.execution_policy = match entry.execution_policy.trim() {
        _ if entry.safety_level == "dangerous" || entry.rule_kind.is_some() => "blockDirectExecute",
        "confirmBeforeExecute" => "confirmBeforeExecute",
        "blockDirectExecute" => "blockDirectExecute",
        "insertOnly" => "insertOnly",
        _ if entry.safety_level == "sensitive" => "confirmBeforeExecute",
        _ => "insertOnly",
    }
    .into();

    let timestamp = now_millis();
    if entry.created_at == 0 {
        entry.created_at = timestamp;
    }
    if entry.updated_at == 0 {
        entry.updated_at = timestamp;
    }

    Ok(entry)
}

#[tauri::command]
pub fn load_command_knowledge(
    state: tauri::State<'_, SharedStorageState>,
) -> Result<Vec<CommandKnowledgeEntry>, String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    Ok(load_command_knowledge_storage_data(&state)?.entries)
}

#[tauri::command]
pub fn save_command_knowledge_entry(
    state: tauri::State<'_, SharedStorageState>,
    entry: CommandKnowledgeEntry,
) -> Result<CommandKnowledgeEntry, String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    let mut normalized = normalize_command_knowledge_entry(entry)?;
    normalized.updated_at = now_millis();
    let mut data = load_command_knowledge_storage_data(&state)?;

    if let Some(index) = data
        .entries
        .iter()
        .position(|item| item.id == normalized.id)
    {
        data.entries[index] = normalized.clone();
    } else {
        data.entries.push(normalized.clone());
    }

    save_command_knowledge_storage_data(&state, &data)?;
    Ok(normalized)
}

#[tauri::command]
pub fn delete_command_knowledge_entry(
    state: tauri::State<'_, SharedStorageState>,
    id: String,
) -> Result<(), String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    let mut data = load_command_knowledge_storage_data(&state)?;
    data.entries.retain(|entry| entry.id != id);
    save_command_knowledge_storage_data(&state, &data)
}

#[tauri::command]
pub fn replace_command_knowledge_entries(
    state: tauri::State<'_, SharedStorageState>,
    entries: Vec<CommandKnowledgeEntry>,
) -> Result<Vec<CommandKnowledgeEntry>, String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    let normalized: Vec<CommandKnowledgeEntry> = entries
        .into_iter()
        .map(normalize_command_knowledge_entry)
        .collect::<Result<Vec<_>, _>>()?;
    let mut ids = HashSet::new();
    if normalized.iter().any(|entry| !ids.insert(&entry.id)) {
        return Err("条目 ID 重复".into());
    }
    let data = CommandKnowledgeStorageData {
        schema_version: 1,
        entries: normalized.clone(),
    };
    save_command_knowledge_storage_data(&state, &data)?;
    Ok(normalized)
}

#[tauri::command]
pub fn export_command_knowledge_to(
    state: tauri::State<'_, SharedStorageState>,
    target_path: String,
    ids: Option<Vec<String>>,
) -> Result<(), String> {
    let state = state.lock().map_err(|_| "命令知识库不可用")?;
    let mut data = load_command_knowledge_storage_data(&state)?;
    let validated = validate_io_path(&target_path, false)?;
    let path = state.get_command_knowledge_path();
    for internal in [
        &path,
        &path.with_extension("json.bak"),
        &state.app_dir.join("command_knowledge_usage.json"),
    ] {
        if internal.canonicalize().is_ok_and(|p| p == validated) {
            return Err("请选择知识库数据文件以外的导出位置".into());
        }
    }
    if let Some(ids) = ids {
        let ids: HashSet<_> = ids.into_iter().collect();
        data.entries.retain(|e| ids.contains(&e.id));
    }
    write_json_atomic(&validated, &data)
}

#[derive(Serialize)]
pub struct ImportPreview {
    entries: Vec<CommandKnowledgeEntry>,
    invalid: usize,
}

fn parse_import(content: &str) -> Result<ImportPreview, String> {
    #[derive(Deserialize)]
    struct ImportFile {
        schema_version: u16,
        entries: Vec<serde_json::Value>,
    }
    let file: ImportFile =
        serde_json::from_str(content).map_err(|_| "请选择有效的命令知识库导出文件")?;
    if file.schema_version != 1 {
        return Err("不支持此知识库版本".into());
    }
    let mut preview = ImportPreview {
        entries: Vec::new(),
        invalid: 0,
    };
    for raw in file.entries {
        let parsed = serde_json::from_value::<CommandKnowledgeEntry>(raw)
            .map_err(|e| e.to_string())
            .and_then(|entry| {
                if entry.id.trim().is_empty() {
                    return Err("缺少 ID".into());
                }
                normalize_command_knowledge_entry(entry)
            });
        match parsed {
            Ok(entry) => preview.entries.push(entry),
            Err(_) => preview.invalid += 1,
        }
    }
    Ok(preview)
}

#[tauri::command]
pub fn preview_command_knowledge_import(source_path: String) -> Result<ImportPreview, String> {
    let path = validate_io_path(&source_path, true)?;
    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse_import(&content)
}
