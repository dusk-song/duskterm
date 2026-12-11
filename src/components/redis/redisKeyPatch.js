import { complete, decodeBytes } from './redisBytes.js';

const tokens = { star: 42, any: 63, open: 91, close: 93, not: 94, range: 45, escape: 92 };

// Redis glob patterns match bytes, including inside character ranges.
export function matchesRedisKey(pattern, base64) {
  if (!pattern) return true;
  const mask = new TextEncoder().encode(pattern);
  const key = decodeBytes(base64);
  let p = 0;
  let k = 0;
  let star = -1;
  let retry = 0;
  while (k < key.length) {
    const token = mask[p];
    if (token === tokens.star) {
      star = ++p;
      retry = k;
      continue;
    }
    const match = token === tokens.open ? characterGroup(mask, p, key[k]) : null;
    const escaped = token === tokens.escape && p + 1 < mask.length;
    if (match?.found || token === tokens.any || !match && mask[p + Number(escaped)] === key[k]) {
      p = match?.next ?? p + 1 + Number(escaped);
      k += 1;
    } else if (star >= 0) {
      p = star;
      k = ++retry;
    } else {
      return false;
    }
  }
  while (mask[p] === tokens.star) p += 1;
  return p === mask.length;
}

function characterGroup(mask, start, value) {
  let index = start + 1;
  const negated = mask[index] === tokens.not;
  if (negated) index += 1;
  let found = false;
  while (index < mask.length && mask[index] !== tokens.close) {
    if (mask[index] === tokens.escape && index + 1 < mask.length) {
      found ||= mask[index + 1] === value;
      index += 2;
    } else if (mask[index + 1] === tokens.range && index + 2 < mask.length) {
      const [a, b] = [mask[index], mask[index + 2]];
      found ||= Math.min(a, b) <= value && value <= Math.max(a, b);
      index += 3;
    } else {
      found ||= mask[index] === value;
      index += 1;
    }
  }
  return { found: negated ? !found : found, next: Math.min(index + 1, mask.length) };
}

export function patchRedisKeyRows(rows, changes) {
  if (!changes.size) return rows;
  const patched = [];
  const remaining = new Map(changes);
  let changed = false;
  for (const row of rows) {
    const key = row.key.base64;
    if (!remaining.has(key) || !complete(row.key)) {
      patched.push(row);
      continue;
    }
    const updated = remaining.get(key);
    if (updated?.kind === row.kind) patched.push(row);
    else {
      if (updated) patched.push(updated);
      changed = true;
    }
    remaining.delete(key);
  }
  for (const row of remaining.values()) {
    if (row) {
      patched.push(row);
      changed = true;
    }
  }
  return changed ? patched : rows;
}
