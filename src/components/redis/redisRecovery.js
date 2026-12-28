export function redisErrorMessage(cause) {
  return typeof cause?.message === 'string' ? cause.message : String(cause ?? 'Redis 请求失败');
}

export function isRedisConnectionError(cause, includeTimeout = false) {
  const message = redisErrorMessage(cause);
  if (cause?.code === 'timeout') return includeTimeout;
  if (['auth_failed', 'tls_failed', 'ssh_verification_failed', 'connection_rejected'].includes(cause?.code)) return false;
  if (cause?.code === 'network_error' || cause?.code === 'ssh_transport_lost') return true;
  // 兼容旧版 IPC 返回的字符串。主机身份和认证失败需要用户处理。
  if (message.startsWith('Redis SSH 连接失败')) {
    return !/认证|密码|密钥|指纹|证书|拒绝接受|authenticat|host.?key|permission denied|password|certificate/i.test(message);
  }
  return /^Redis (网络连接失败|会话已断开)/.test(message)
    || (includeTimeout && message === 'Redis 请求超时');
}

export function redisReconnectDelay(session, attempts) {
  if (!session.generation || !isRedisConnectionError({ message: session.error, code: session.errorCode }, true)) return null;
  // 分散网络恢复后多个标签页的重连时间。
  return Math.min(30000, Math.round(2000 * 2 ** Math.min(attempts, 4) * (0.85 + Math.random() * 0.3)));
}

export function sameRedisPrimary(left, right) {
  return left?.host === right?.host && left?.port === right?.port;
}
