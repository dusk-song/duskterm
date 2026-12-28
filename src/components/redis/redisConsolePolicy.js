import { findMatchedCommandInPayload } from '../../utils/sensitiveCommand.js';

// 使用与终端一致的知识库规则，同时匹配实际送往 Redis 的参数，避免引号改变匹配结果。
export function consoleRisk(command, args, rules) {
  const raw = findMatchedCommandInPayload(command, rules);
  const normalized = findMatchedCommandInPayload(args.join(' '), rules);
  return raw?.severity === 'critical' ? raw : normalized || raw;
}

export function privateCommand(args) {
  const verb = args[0]?.toUpperCase();
  const sub = args[1]?.toUpperCase();
  return ['AUTH', 'HELLO', 'MIGRATE'].includes(verb)
    || verb === 'ACL' && ['SETUSER', 'GETUSER', 'LIST', 'GENPASS'].includes(sub)
    || verb === 'CONFIG' && ['SET', 'GET'].includes(sub);
}

export const syncKeyCommands = new Set([
  'SET', 'SETNX', 'SETEX', 'PSETEX', 'INCR', 'INCRBY', 'DECR', 'DECRBY', 'HSET', 'HDEL',
  'SADD', 'SREM', 'ZADD', 'ZREM', 'EXPIRE', 'PEXPIRE', 'PERSIST', 'UNLINK', 'DEL', 'RPUSH', 'LPUSH',
]);
