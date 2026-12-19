import { encodeText, validateStringInput } from './redisBytes.js';
import { editableRedisType } from './redisTypes.js';

const encoder = new TextEncoder();
const maxKeyBytes = 8192;
const maxValueBytes = 65536;
const maxTtlSeconds = 31536000000;

export const redisTtlUnits = [
  { value: 1, label: '秒' },
  { value: 60, label: '分钟' },
  { value: 3600, label: '小时' },
  { value: 86400, label: '天' },
];

export function readUnsigned(value, max) {
  const text = String(value ?? '').trim();
  const number = Number(text);
  return /^\d+$/.test(text) && Number.isSafeInteger(number) && number <= max ? number : null;
}

export function readScore(value) {
  const text = String(value ?? '').trim();
  const number = Number(text);
  return /^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(text) && Number.isFinite(number) ? number : null;
}

export function createRedisKeyDraft() {
  return {
    kind: 'string', key: '', field: '', value: '', score: '0',
    stringInput: { format: 'utf8', text: '' },
    ttlMode: 'permanent', ttlAmount: '', ttlUnit: 1,
  };
}

export function validateRedisCreateKey(draft) {
  const keyBytes = encoder.encode(draft.key).length;
  const fieldBytes = draft.kind === 'hash' ? encoder.encode(draft.field).length : 0;
  const stringResult = draft.kind === 'string' ? validateStringInput(draft.stringInput) : null;
  const valueBytes = stringResult ? stringResult.length ?? 0 : encoder.encode(draft.value).length;
  const score = draft.kind === 'zset' ? readScore(draft.score) : undefined;
  const errors = {};

  if (!keyBytes) errors.key = '请输入键名';
  else if (keyBytes > maxKeyBytes) errors.key = '键名不能超过 8 KiB';
  if (!editableRedisType.has(draft.kind)) errors.kind = '请选择可创建的键类型';
  if (fieldBytes > maxKeyBytes) errors.field = '字段名不能超过 8 KiB';
  if (stringResult?.error) errors.value = stringResult.error;
  else if (valueBytes > maxValueBytes) errors.value = '值不能超过 64 KiB';
  if (score === null) errors.score = '请输入有效的有限数值';

  let ttlMs = 0;
  if (draft.ttlMode === 'custom') {
    const unit = redisTtlUnits.find(option => option.value === draft.ttlUnit);
    const amount = readUnsigned(draft.ttlAmount, Number.MAX_SAFE_INTEGER);
    if (!amount) errors.ttl = '请输入有效的正整数';
    else if (!unit || amount > Math.floor(maxTtlSeconds / unit.value)) errors.ttl = '过期时间超出允许范围';
    else ttlMs = amount * unit.value * 1000;
  }

  let change = null;
  if (!Object.keys(errors).length) {
    change = { action: 'create', kind: draft.kind, key: encodeText(draft.key) };
    if (stringResult) change.valueBase64 = stringResult.base64;
    else {
      change.value = draft.value;
      if (draft.kind === 'hash') change.field = encodeText(draft.field);
      if (draft.kind === 'zset') change.score = score;
    }
    if (ttlMs > 0) change.ttlMs = ttlMs;
  }
  return { errors, stringResult, valueBytes, change };
}
