export function redisKeyIdentity(row) {
  return row.identity ? `preview:${row.key.length}:${row.identity}` : `key:${row.key.length}:${row.key.base64}`;
}

// 每段保留有限的键名数据，达到预算后下一段从原游标继续，避免丢弃同一页的尾部。
export const segmentKeys = 12000;
export const segmentBytes = 4 * 1024 * 1024;

export function redisKeyScanOptions(pattern, kind, all) {
  const searching = Boolean(pattern || kind);
  return { limit: all ? 5000 : 500, maxPages: all || searching ? 80 : 16, bulk: all || searching };
}

// SCAN can return an empty page before its cursor reaches zero, and may repeat keys.
export async function scanRedisKeyPages({
  start = '0', initial = [], limit = 500, maxPages = 80,
  readPage, formatRow = row => row,
  isCurrent = () => true, shouldPause = () => false, onUpdate = () => {}, onProgress = () => {}, publishIntermediate = true,
}) {
  const unique = new Map(initial.map(row => [redisKeyIdentity(row), row]));
  let cursor = start;
  const started = performance.now();
  let bytes = initial.reduce((n, row) => n + row.key.base64.length, 0);
  let full = false;
  let publishedAt = performance.now();
  let lastProgress = publishedAt;
  let published = 0;
  let changes = 0;
  let found = 0;
  let pages = 0;

  function publish(finished) {
    onUpdate({ keys: [...unique.values()], cursor, full, complete: cursor === '0', finished });
    publishedAt = performance.now();
    published = changes;
  }

  do {
    const before = performance.now();
    const page = await readPage(cursor);
    const elapsed = performance.now() - before;
    if (!isCurrent()) return;
    for (const row of page.keys) {
      const id = redisKeyIdentity(row);
      if (!unique.has(id)) {
        found += 1;
        bytes += row.key.base64.length;
      } else if (unique.get(id).kind === row.kind) continue;
      unique.set(id, formatRow(row));
      changes += 1;
    }
    pages += 1;
    cursor = page.nextCursor;
    full = unique.size >= segmentKeys || bytes >= segmentBytes;
    // COUNT 只是提示。保留完整一页后暂停，稀疏搜索也受时间预算约束。
    const finished = full || performance.now() - started >= 2500 || cursor === '0' || found >= limit || pages >= maxPages || shouldPause();
    const now = performance.now();
    const added = changes - published;
    // Snapshot and regroup less often as the key tree grows.
    const publishProgress = added > 0 && ((published === 0 && initial.length === 0)
      || (now - publishedAt >= 150 && added >= Math.max(128, unique.size / 8)));
    if (finished || now - lastProgress >= 150) {
      onProgress(unique.size);
      lastProgress = now;
    }
    if (finished || publishIntermediate && publishProgress) publish(finished);
    if (finished) return;
    // Give input/scroll/stop events time to run between IPC batches.
    await new Promise(resolve => setTimeout(resolve, elapsed > 150 ? 25 : 5));
    if (!isCurrent()) return;
    if (shouldPause()) {
      publish(true);
      return;
    }
  } while (true);
}
