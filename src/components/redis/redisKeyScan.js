// SCAN can return an empty page before its cursor reaches zero, and may repeat keys.
export async function scanRedisKeyPages({
  start = '0', initial = [], limit = 500, maxPages = 80,
  readPage, formatRow = row => row,
  isCurrent = () => true, shouldPause = () => false, onUpdate = () => {}, onProgress = () => {},
}) {
  const signature = row => row.key.length + ':' + row.key.base64;
  const unique = new Map(initial.map(row => [signature(row), row]));
  let cursor = start;
  let publishedAt = performance.now();
  let lastProgress = publishedAt;
  let published = 0;
  let changes = 0;
  let found = 0;
  let pages = 0;

  function publish(finished) {
    onUpdate({ keys: [...unique.values()], cursor, complete: cursor === '0', finished });
    publishedAt = performance.now();
    published = changes;
  }

  do {
    const page = await readPage(cursor);
    if (!isCurrent()) return;
    for (const row of page.keys) {
      const id = signature(row);
      if (!unique.has(id)) {
        found += 1;
      } else if (unique.get(id).kind === row.kind) continue;
      unique.set(id, formatRow(row));
      changes += 1;
    }
    pages += 1;
    cursor = page.nextCursor;
    const finished = cursor === '0' || found >= limit || pages >= maxPages || shouldPause();
    const now = performance.now();
    const added = changes - published;
    // Snapshot and regroup less often as the key tree grows.
    const publishProgress = added > 0 && ((published === 0 && initial.length === 0)
      || (now - publishedAt >= 150 && added >= Math.max(128, unique.size / 8)));
    if (finished || now - lastProgress >= 150) {
      onProgress(unique.size);
      lastProgress = now;
    }
    if (finished || publishProgress) publish(finished);
    if (finished) return;
    // Give input/scroll/stop events time to run between IPC batches.
    await new Promise(resolve => setTimeout(resolve, 0));
    if (!isCurrent()) return;
    if (shouldPause()) {
      publish(true);
      return;
    }
  } while (true);
}
