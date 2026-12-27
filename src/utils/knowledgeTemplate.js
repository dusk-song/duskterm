// 旧版示例使用 <name>。新模板优先用 {{name}}，避免将 Shell 重定向识别成参数。
const legacyNames = new Set(('path keyword command dir file source target name pattern link exclude old new pid service port host domain device mountpoint user mode group archive local_file remote_path remote_file local_path url package key_file local_port target_host target_port ssh_host remote_port').split(' '));
const token = /\{\{([\p{L}_][\p{L}\d_]{0,63})\}\}|<([a-zA-Z_]\w{0,63})>/gu;

function substitute(entry, transform) {
  if (!entry || entry.ruleKind || entry.templateEnabled === false) return entry?.command || '';
  return entry.command.replace(token, (raw, named, legacy) => {
    if (legacy && !entry.templateEnabled && !legacyNames.has(legacy)) return raw;
    return transform(named || legacy, raw);
  });
}

export function parameterNames(entry) {
  const keys = new Set();
  substitute(entry, (key, raw) => { keys.add(key); return raw; });
  return [...keys];
}

export function resolveTemplate(entry, values = {}) {
  let missing = false;
  let error = '';
  const command = substitute(entry, (key, raw) => {
    // 读取缺省键也要参与 Vue 依赖追踪，首次输入后立即刷新预览。
    const rawValue = values?.[key];
    const value = typeof rawValue === 'string' ? rawValue.trim() : '';
    if (!value) {
      missing = true;
      return raw;
    }
    // 终端可能连接不同 Shell，无法可靠推断引用上下文。只接受单个简单参数，复杂内容留在终端编辑。
    if (!/^[\p{L}\p{N}._:@/,+-]+$/u.test(value)) error = '参数包含空格或特殊字符，请在终端中编辑';
    else if (/(^|_)port$/.test(key) && (!/^\d+$/.test(value) || +value < 1 || +value > 65535)) error = '端口须为 1 到 65535 的整数';
    return value;
  });
  return { command, missing, error, ready: !!command && !missing && !error };
}

export function canExecuteKnowledge(entry) {
  return !!entry && !entry.ruleKind && entry.safetyLevel !== 'dangerous'
    && entry.executionPolicy === 'confirmBeforeExecute';
}
