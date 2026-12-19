export const TUNNEL_MODES = [
  { value: 'local', label: '本地转发' },
  { value: 'remote', label: '远程转发' },
  { value: 'dynamic', label: '动态代理' },
];

export const TUNNEL_STATUS_LABELS = {
  starting: '启动中',
  running: '监听中',
  stopping: '停止中',
  stopped: '已停止',
  failed: '异常',
};

const LOOPBACK_HOSTS = ['127.0.0.1', 'localhost', '::1'];

export const isSshProfile = (profile) =>
  String(profile?.protocol || 'ssh').trim().toLowerCase() === 'ssh';

export function formatAddress(host, port) {
  if (!host) return '—';
  const address = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  return `${address}:${port || '自动分配'}`;
}

export function tunnelAccessHost(host) {
  if (host === '0.0.0.0') return '127.0.0.1';
  if (host === '::' || host === '[::]') return '::1';
  return host;
}

export function tunnelAccessAddress(rule) {
  const host = tunnelAccessHost(rule.listenHost);
  const address = formatAddress(host, rule.listenPort);
  if (rule.mode === 'dynamic') return `socks5://${address}`;
  if (rule.accessScheme && rule.mode === 'local') return `${rule.accessScheme}://${address}`;
  return address;
}

export function tunnelTargetAddress(rule) {
  return rule.mode === 'dynamic'
    ? '由 SOCKS5 客户端指定'
    : formatAddress(rule.targetHost, rule.targetPort);
}

export function tunnelTargetStatus(rule) {
  if (rule.mode === 'dynamic' || rule.status !== 'running') return '';
  if (rule.targetStatus === 'reachable') return '目标可达';
  if (rule.targetStatus === 'unreachable') return '目标连接失败';
  return '目标未验证';
}

export function tunnelHasError(rule) {
  return rule.status === 'failed' || rule.targetStatus === 'unreachable';
}

export function tunnelModeLabel(mode) {
  return TUNNEL_MODES.find((item) => item.value === mode)?.label || mode;
}

export function tunnelPublicBind(rule) {
  return !LOOPBACK_HOSTS.includes(String(rule.listenHost || '').trim().toLowerCase());
}

export function tunnelRiskReasons(rule) {
  const reasons = [];
  if (tunnelPublicBind(rule)) reasons.push(`监听地址 ${rule.listenHost} 会暴露到非本机网络`);
  if (rule.listenPort > 0 && rule.listenPort < 1024) reasons.push(`监听端口 ${rule.listenPort} 属于系统保留端口`);
  if (rule.mode !== 'dynamic' && rule.targetPort > 0 && rule.targetPort < 1024) {
    reasons.push(`目标端口 ${rule.targetPort} 属于系统保留端口`);
  }
  if (rule.mode === 'remote') reasons.push('远程转发会直接影响目标服务器的暴露面');
  return reasons;
}

export function parseTunnelPort(value, allowAutomatic = false) {
  const text = String(value ?? '').trim();
  if (allowAutomatic && (text === '' || text === '0')) return 0;
  if (!/^\d{1,5}$/.test(text)) return null;
  const number = Number(text);
  return number >= 1 && number <= 65535 ? number : null;
}
