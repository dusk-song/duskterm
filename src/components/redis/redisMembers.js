import { byteLabel, decodeBytes, encodeText } from './redisBytes.js';
import { matchesRedisKey } from './redisKeyPatch.js';

export function entrySignature(row, kind) {
  // 完整字节可直接标识集合成员。List 同值按索引区分。
  return row.index ?? (kind === 'hash' ? row.field.base64 : row.value.base64);
}

// 只有读至游标归零才提交结果。SCAN 可以返回空页或重复项，List 相同值按索引区分。
export async function readRedisDetail(readPage, progress = () => {}) {
  let page = await readPage('0');
  if (!page || !['list', 'hash', 'set', 'zset'].includes(page.kind)) return page;
  const { kind, size } = page;
  const changed = () => new Error('读取期间集合已变化，请刷新当前键');
  const cursors = new Set();
  // List 按连续索引返回，直接追加，避免为大列表再建一份索引。
  const list = [];
  const unique = new Map();
  for (;;) {
    if (page.kind !== kind || page.size !== size) throw changed();
    for (const row of page.entries) {
      if (kind === 'list') {
        if (row.index !== list.length) throw changed();
        list.push(row);
      } else {
        unique.set(entrySignature(row, kind), row);
      }
    }
    if (page.nextCursor === '0') break;
    if (cursors.has(page.nextCursor)) throw new Error('成员游标重复，请刷新当前键');
    cursors.add(page.nextCursor);
    progress(kind === 'list' ? list.length : unique.size, size);
    page = await readPage(page.nextCursor);
    if (!page) return null;
  }
  // 搜索在本地进行，读取结果应与 Redis 返回的成员总数一致。
  const entries = kind === 'list' ? list : Array.from(unique.values());
  if (entries.length !== size) throw changed();
  return { ...page, entries };
}

// 只筛选完整快照中的引用，保留 List 下标和 ZSet 排序。按 UTF-8 字节搜索，也能匹配二进制中的文本。
export async function filterRedisMembers(rows, kind, query, cancelled = () => false) {
  if (!query) return rows;
  const glob = /[*?]|\[[^\]]+\]/.test(query);
  const needle = atob(encodeText(query));
  const matches = glob
    ? value => matchesRedisKey(query, value.base64)
    : value => atob(value.base64).includes(needle);
  const result = [];
  let started = performance.now();
  for (const row of rows) {
    if (matches(row.value) || (kind === 'hash' && matches(row.field))
      || (kind === 'zset' && !glob && row.score.includes(query))
      || (kind === 'list' && query === '#' + row.index)) result.push(row);
    // 大集合分时查找，输入变化或切键时丢弃旧结果，不再访问 Redis。
    if (performance.now() - started >= 8) {
      await new Promise(resolve => setTimeout(resolve, 0));
      if (cancelled()) return null;
      started = performance.now();
    }
  }
  return result;
}

// 表格只排版首行摘要。详情、搜索和写入始终使用完整字节，避免给每一行创建超长文本节点。
export function memberLabel(value) {
  if (value.length <= 384) return byteLabel(value);
  try {
    const start = new TextDecoder('utf-8', { fatal: true }).decode(decodeBytes(value.base64.slice(0, 512)), { stream: true });
    if (!/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(start)) return start.replace(/\s+/g, ' ') + '…';
  } catch { /* 二进制成员在详情中查看原始字节。 */ }
  return '二进制 · ' + value.length + ' B';
}
