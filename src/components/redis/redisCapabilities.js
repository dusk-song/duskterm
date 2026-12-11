const writeLabels = {
  read_only: '会话只读',
  sample_allowed: '抽样允许写入，实际权限按键和命令检查',
  legacy: '部分组合修改需要 Redis 7+',
  unknown: '需按目标键和命令确认',
  script_unavailable: '面板依赖 Lua，控制台按命令权限执行',
};

export function redisCapabilityRows(capabilities) {
  if (!capabilities) return [];
  return [
    { label: '浏览', value: capabilities.browse?.Err || '可用', error: !!capabilities.browse?.Err },
    { label: '写入', value: writeLabels[capabilities.write] || '未知' },
    { label: '状态', value: capabilities.status?.Err || '可用', error: !!capabilities.status?.Err },
    { label: '拓扑', value: capabilities.topology?.Err || '可用', error: !!capabilities.topology?.Err },
  ];
}
