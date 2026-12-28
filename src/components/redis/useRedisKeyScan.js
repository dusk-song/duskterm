import { onBeforeUnmount, ref } from 'vue';
import { byteLabel, readText } from './redisBytes';
import { redisErrorMessage } from './redisRecovery';
import { redisKeyScanOptions, scanRedisKeyPages } from './redisKeyScan';
import { matchesRedisKey, patchRedisKeyRows } from './redisKeyPatch';

export function useRedisKeyScan({
  props, redis, db, page, connected, kind, pattern, keys, expandedGroups,
  keyViewport, resetScroll, request, reportRequestError,
}) {
  const needsScan = ref(true);
  const scanPending = ref(false);
  const scanStopRequested = ref(false);
  const scanComplete = ref(false);
  const scanInvalidated = ref(false);
  const scanError = ref('');
  const scanCount = ref(0);
  const extendedScan = ref(false);
  let scanRevision = 0;
  let scanChanges = new Map();
  const nextKeyCursor = ref('0');
  const segmentFull = ref(false);

  function formatKeyRow(row) {
    const text = readText(row.key);
    const label = row.identity ? `超长键 · ${row.key.length} B · ${row.identity.slice(0, 8)}` : byteLabel(row.key, text);
    return { ...row, text, label };
  }

  function patchKeyCache(removed, added = []) {
    const changes = new Map(removed.map(key => [key, null]));
    for (const { key, kind: type } of added) {
      const matching = (!kind.value || kind.value === type) && matchesRedisKey(pattern.value, key);
      changes.set(key, matching ? formatKeyRow({ kind: type, key: { base64: key, length: atob(key).length } }) : null);
    }
    if (scanPending.value) for (const [key, row] of changes) scanChanges.set(key, row);
    keys.value = patchRedisKeyRows(keys.value, changes);
  }

  async function loadKeys(reset = true, all = false, retain = false) {
    if (!connected.value || !props.active || page.value !== 'data' || (!reset && (scanPending.value || scanInvalidated.value))) return;
    const revision = ++scanRevision;
    const changes = new Map();
    scanChanges = changes;
    const database = db.value;
    const generation = props.session.generation;
    const filterPattern = pattern.value;
    const filterKind = kind.value;
    const scanOptions = redisKeyScanOptions(filterPattern, filterKind, all);
    let replaceSegment = !reset && segmentFull.value;
    scanStopRequested.value = false;
    scanPending.value = true;
    scanError.value = '';
    extendedScan.value = all;
    scanCount.value = reset ? 0 : keys.value.length;
    if (reset) {
      needsScan.value = false;
      scanComplete.value = false;
      scanInvalidated.value = false;
      nextKeyCursor.value = '0';
      segmentFull.value = false;
      if (!retain) {
        expandedGroups.value = new Set();
        keys.value = [];
        resetScroll();
        if (keyViewport.value) keyViewport.value.scrollTop = 0;
      }
    }
    try {
      await scanRedisKeyPages({
        start: nextKeyCursor.value, initial: reset || replaceSegment ? [] : keys.value,
        ...scanOptions, publishIntermediate: !retain,
        readPage: async start => {
          const result = await request('redis_scan', { start, pattern: filterPattern, kind: filterKind, bulk: scanOptions.bulk }, database);
          if (revision === scanRevision && database === db.value) redis.reportHealth(props.session.id, generation, result);
          return result;
        },
        formatRow: formatKeyRow,
        isCurrent: () => connected.value && revision === scanRevision && generation === props.session.generation && database === db.value,
        shouldPause: () => scanStopRequested.value || !props.active || page.value !== 'data',
        onProgress: count => { scanCount.value = count; },
        onUpdate: result => {
          if (replaceSegment) {
            replaceSegment = false;
            expandedGroups.value = new Set();
            resetScroll();
            if (keyViewport.value) keyViewport.value.scrollTop = 0;
          }
          segmentFull.value = result.full;
          keys.value = patchRedisKeyRows(result.keys, changes);
          nextKeyCursor.value = result.cursor;
          scanComplete.value = result.complete;
        },
      });
    } catch (cause) {
      if (revision === scanRevision && generation === props.session.generation && database === db.value) {
        scanError.value = redisErrorMessage(cause);
        if (retain || /Redis (拓扑已变化|集群扫描节点已变化)/.test(scanError.value)) scanInvalidated.value = true;
        if (props.active) reportRequestError(cause);
      }
    } finally {
      if (revision === scanRevision) {
        scanPending.value = false;
        scanChanges.clear();
      }
    }
  }

  function resetScan() {
    scanRevision += 1;
    scanPending.value = false;
    keys.value = [];
    extendedScan.value = false;
    nextKeyCursor.value = '0';
    segmentFull.value = false;
    needsScan.value = true;
    scanChanges.clear();
  }
  onBeforeUnmount(() => { scanRevision += 1; });
  return {
    needsScan, loadKeys, resetScan, patchKeyCache, scanPending, scanStopRequested,
    scanComplete, scanInvalidated, scanError, scanCount, extendedScan, segmentFull,
  };
}
