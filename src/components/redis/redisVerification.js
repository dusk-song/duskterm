import { encodeText } from './redisBytes.js';

export function changeVerificationTargets(change) {
  const { action, kind, key, field, expected, index, value, valueBase64, renameTo, ttlMs, score } = change;
  const destination = renameTo ?? key;
  const targets = [];
  if (destination !== key) targets.push({ key, expectedMissing: true });
  const target = { key: destination, expectedMissing: action === 'delete', ttlMs };
  if (kind === 'string' && (action === 'string' || action === 'create')) {
    target.expectedValue = valueBase64 ?? encodeText(value ?? '');
  }
  if (action === 'json') {
    target.inspections = [{ view: 'json', argument: change.path, expected: encodeText(value), summary: change.path }];
  }
  if (action === 'move') {
    target.inspections = [
      { view: 'list_index', argument: String(index), expected: change.expectedNeighbor, summary: '索引 ' + index },
      { view: 'list_index', argument: String(change.moveTo), expected, summary: '索引 ' + change.moveTo },
    ];
  }
  if (['add', 'update', 'remove', 'create'].includes(action)) {
    const current = value == null ? null : encodeText(value);
    const removed = action === 'remove';
    if (kind === 'hash') {
      target.inspections = [{ view: 'hash_field', argument: field, expected: removed ? null : current }];
    } else if (kind === 'list' && index != null) {
      target.inspections = [{ view: 'list_index', argument: String(index), expected: removed ? undefined : current, summary: '索引 ' + index }];
    } else if (kind === 'set' || kind === 'zset') {
      const view = kind + '_member';
      target.inspections = [{ view, argument: removed ? expected : current, expected: removed ? null : current, score }];
      if (action === 'update' && expected !== current) target.inspections.push({ view, argument: expected, expected: null });
    }
  }
  targets.push(target);
  return targets;
}

export function consoleVerificationTargets(args) {
  const [verb, name, first, second] = args;
  const key = encodeText(name);
  switch (verb.toUpperCase()) {
    case 'SET':
    case 'SETNX': return changeVerificationTargets({ action: 'string', kind: 'string', key, value: first });
    case 'HSET': return changeVerificationTargets({ action: 'update', kind: 'hash', key, field: encodeText(first), value: second });
    case 'HDEL': return changeVerificationTargets({ action: 'remove', kind: 'hash', key, field: encodeText(first) });
    case 'SADD': return changeVerificationTargets({ action: 'add', kind: 'set', key, value: first });
    case 'SREM': return changeVerificationTargets({ action: 'remove', kind: 'set', key, expected: encodeText(first) });
    case 'ZADD': return changeVerificationTargets({ action: 'add', kind: 'zset', key, value: second, score: Number(first) });
    case 'ZREM': return changeVerificationTargets({ action: 'remove', kind: 'zset', key, expected: encodeText(first) });
    case 'UNLINK': return [{ key, expectedMissing: true }];
    case 'PERSIST': return [{ key, ttlMs: 0 }];
    case 'EXPIRE': return [{ key, ttlMs: Number(first) * 1000 }];
    default: return [{ key }];
  }
}
