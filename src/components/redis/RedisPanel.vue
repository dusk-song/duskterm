<script setup>
import { computed, defineAsyncComponent, nextTick, onBeforeUnmount, onMounted, ref, shallowReactive, shallowRef, toRaw, watch } from 'vue';
import { ArrowDown, ArrowLeft, ArrowRightToLine, ArrowUp, Check, ChevronDown, ChevronRight, Copy, Download, Ellipsis, Eye, Folder, ListChecks, Pencil, Plus, RefreshCw, Search, Square, TextCursorInput, Timer, Trash2, X } from '@lucide/vue';
import { AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuItem } from '@/components/ui/dropdown-menu';
import Badge from '@/components/ui/badge/Badge.vue';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { Table, TableBody, TableCaption, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { TooltipHint } from '@/components/ui/tooltip';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import { useVirtualList } from '@/composables/useVirtualList';
import { toast } from '@/composables/useToast';
import { confirm } from '@/composables/useConfirm';
import { redisModeLabels, useRedisStore } from '@/stores/redis';
import { invokeCommand } from '@/utils/ipc';
import RedisStringEditor from './RedisStringEditor.vue';
import RedisValueView from './RedisValueView.vue';
import RedisConnectionOverview from './RedisConnectionOverview.vue';
import RedisConsole from './RedisConsole.vue';
import RedisSplitPane from './RedisSplitPane.vue';
import RedisIconButton from './RedisIconButton.vue';
import RedisEntryEditor from './RedisEntryEditor.vue';
import RedisTypeBadge from './RedisTypeBadge.vue';
import RedisStructuredValue from './RedisStructuredValue.vue';
import RedisAdvancedViewMenu from './RedisAdvancedViewMenu.vue';
import RedisBatchDialog from './RedisBatchDialog.vue';
import RedisCreateKeyForm from './RedisCreateKeyForm.vue';
import { editableRedisType, redisKeyTypes, redisTypeByName } from './redisTypes';
import { byteLabel, commandArgs, complete, decodeBytes, encodeText, formatStringInput, readText, validateStringInput } from './redisBytes';
import { createRedisKeyDraft, readScore, readUnsigned } from './redisCreateKey';
import { isRedisConnectionError, redisErrorMessage, redisReconnectDelay, sameRedisPrimary } from './redisRecovery';
import { changeVerificationTargets, consoleVerificationTargets } from './redisVerification';
import { clusterTopology, formatRedisEndpoint, replicationTopology, sentinelTopology } from './redisTopology';
import { parseRedisInfo, redisDatabaseOptions } from './redisInfo';
import { buildRedisKeyTree, flattenRedisKeyTree } from './redisKeyTree';
import { redisKeyScanOptions, scanRedisKeyPages } from './redisKeyScan';
import { matchesRedisKey, patchRedisKeyRows } from './redisKeyPatch';
import { swapRedisListEntries } from './redisListMove';

const RedisTopologyGraph = defineAsyncComponent(() => import('./RedisTopologyGraph.vue'));
const props = defineProps({ session: { type: Object, required: true }, active: Boolean });
const redis = useRedisStore();
const mode = computed(() => props.session.config.redis?.mode ?? 'standalone');
const cluster = computed(() => mode.value === 'cluster');
const sentinel = computed(() => mode.value === 'sentinel');
const filters = [{ value: '', label: '全部类型' }, ...redisKeyTypes];
const pages = [
  { id: 'data', label: '数据' }, { id: 'console', label: '控制台' },
  { id: 'status', label: '状态' }, { id: 'topology', label: '拓扑' },
];
const topologyStatuses = {
  connected: ['已连接', 'ok'],
  online: ['在线', 'ok'],
  replicating: ['复制链路正常', 'ok'],
  responding: ['查询成功', 'ok'],
  known: ['已发现', 'neutral'],
  disconnected: ['已断开', 'error'],
  'replication-down': ['复制链路断开', 'error'],
  fail: ['故障', 'error'],
  syncing: ['同步中', 'warning'],
  suspected: ['疑似故障', 'warning'],
  handshake: ['握手中', 'warning'],
  'no-address': ['地址未知', 'warning'],
  configured: ['仅配置', 'neutral'],
  'not-probed': ['未直接探测', 'neutral'],
  unknown: ['未知', 'neutral'],
};
const topologyStatusClasses = {
  ok: 'text-[var(--app-toast-success)]',
  error: 'text-destructive',
  warning: 'text-[var(--app-risk-warning)]',
  neutral: 'text-muted-foreground',
};
const displayLimit = 2000;
const db = ref(cluster.value ? 0 : props.session.config.redis?.db ?? 0);
const dbInput = ref(String(db.value));
const page = ref('data');
const narrowView = ref('keys');
const patternInput = ref('');
const pattern = ref('');
const kind = ref('');
const keys = shallowRef([]);
const expandedGroups = ref(new Set());
const keyTree = computed(() => buildRedisKeyTree(keys.value, props.session.config.redis?.keySeparator ?? ':'));
const keyRows = computed(() => flattenRedisKeyTree(keyTree.value, expandedGroups.value));
const keySearch = ref(null);
const keyViewport = ref(null);
const detailViewport = ref(null);
const consoleView = ref(null);
let keyScrollFrame = 0;
const rowHeight = 32;
const { visibleItems, totalHeight, translateY, scrollTop, setScrollTop, setViewportHeight, resetScroll } =
  useVirtualList({ items: keyRows, rowHeight, overscan: 4 });
const selected = ref(null);
const detail = shallowRef(null);
const detailGeneration = ref(0);
const detailError = ref('');
const nextKeyCursor = ref('0');
const info = shallowRef({});
const infoCategory = ref('');
const infoSections = computed(() => parseRedisInfo(info.value.status));
const infoCategories = computed(() => [{ value: '', label: '全部类别' }, ...infoSections.value.map(section => ({ value: section.name, label: section.name }))]);
const visibleInfoSections = computed(() => infoSections.value.filter(section => !infoCategory.value || section.name === infoCategory.value));
const databases = shallowRef(null);
const databasesPending = ref(false);
const databasesError = ref('');
const databaseOptions = computed(() => redisDatabaseOptions(databases.value, db.value));
const scanPending = ref(false);
const scanStopRequested = ref(false);
const scanComplete = ref(false);
const scanInvalidated = ref(false);
const scanError = ref('');
const scanCount = ref(0);
const scanAllMode = ref(false);
const memberInput = ref('');
const memberPattern = ref('');
const memberSearchable = computed(() => ['hash', 'set', 'zset'].includes(detail.value?.kind));
const advancedView = ref('');
const structured = computed(() => ['stream', 'json', 'bitmap', 'timeseries', 'vectorset'].includes(detail.value?.kind) || !!advancedView.value);
const structuredDraft = shallowRef(null);
const structuredDirty = computed(() => !!structuredDraft.value);
const structuredRevision = ref(0);
const structuredRefresh = ref(0);
const batchMode = ref(false);
const batchKeys = shallowRef(new Map());
const batchDialog = shallowRef(null);
const detailPending = ref(false);
const infoRequests = shallowReactive(new Map());
const infoLastRequested = new Map();
const topologyError = ref('');
const dbPending = ref(false);
const saving = ref(false);
const moving = ref(false);
const listEntriesByIndex = computed(() => detail.value?.kind === 'list'
  ? new Map(detail.value.entries.map(row => [row.index, row])) : new Map());
const confirmingDelete = ref(false);
const retryDelay = ref(null);
const draft = ref(null);
const task = ref(null);
const taskRef = ref(null);
const detailHeader = ref(null);
const stringEditor = ref(null);
const renameInput = ref(null);
const ttlEditor = ref(null);
const formats = ref({});
const consoles = new Map();
const consoleConfirmation = shallowRef(null);
const consoleWrites = new Set(['SET', 'SETNX', 'INCR', 'DECR', 'HSET', 'HDEL', 'SADD', 'SREM', 'ZADD', 'ZREM', 'EXPIRE', 'PERSIST', 'UNLINK']);
const consoleHelp = '写命令：' + [...consoleWrites].join('、')
  + '\n查询：PING、DBSIZE、GET、HGET、TYPE、TTL、PTTL、EXISTS、HLEN、LLEN、SCARD、ZCARD、ZSCORE';
let guardResolve;
let scanRevision = 0;
let scanChanges = new Map();
let detailRevision = 0;
let detailPageCount = 0;
let consoleSequence = 0;
let detailScrollTop = 0;
let databasesRevision = 0;
let initializedGeneration = 0;
let needsScan = true;
let retryAttempts = 0;
let disposed = false;

const connected = computed(() => props.session.status === 'connected' && !props.session.closing);
const writeState = computed(() => redis.getWrite(props.session.config, db.value));
const writeBlocked = computed(() => !!writeState.value);
const writeUncertain = computed(() => writeBlocked.value && !writeState.value.pending);
const readOnly = computed(() => !!props.session.config.redis?.readOnly || props.session.capabilities?.write === 'read_only');
const canWrite = computed(() => connected.value && !readOnly.value && !writeBlocked.value && !saving.value && !dbPending.value);
const detailReady = computed(() => !!detail.value && !detailError.value && detailGeneration.value === props.session.generation
  && sameRedisPrimary(detail.value.primary, props.session.primary));
const requestedDb = computed(() => readUnsigned(dbInput.value, 4294967295));
const primaryLabel = computed(() => formatRedisEndpoint(props.session.primary));
const verificationReady = computed(() => task.value?.type === 'verify'
  && task.value.rows !== null && !task.value.rows.some(row => row.error) && !task.value.pending && connected.value
  && task.value.db === db.value && task.value.generation === props.session.generation
  && task.value.operationId === writeState.value?.operationId);
const keyWritable = computed(() => canWrite.value && detailReady.value && editableRedisType.has(detail.value?.kind)
  && detail.value?.ttlMs !== -2 && !detailPending.value && !confirmingDelete.value && !moving.value);
const editable = computed(() => keyWritable.value && !task.value);
const entryTask = computed(() => task.value?.type === 'entry' ? task.value : null);
const editingEntry = computed(() => entryTask.value && entryTask.value.action !== 'view');
const entryRow = computed(() => toRaw(entryTask.value?.row));
const entryAvailable = computed(() => !draft.value && !confirmingDelete.value && !detailPending.value
  && (!task.value || entryTask.value?.action === 'view'));
const entryEditable = computed(() => keyWritable.value && entryAvailable.value);
const entryPane = ref(null);
const canEditString = computed(() => complete(detail.value?.value));
const editedString = computed(() => draft.value?.stringInput && validateStringInput(draft.value.stringInput));
const editedName = computed(() => {
  if (draft.value?.renameInput == null) return null;
  const name = draft.value.renameInput;
  if (!name.length) return { error: '请输入新的键名' };
  if (new TextEncoder().encode(name).length > 8192) return { error: '键名不能超过 8 KiB' };
  return { base64: encodeText(name) };
});
const editedTtl = computed(() => draft.value?.ttlInput != null ? parseTtlInput(draft.value.ttlInput) : null);
const draftError = computed(() => editedString.value?.error || editedName.value?.error || editedTtl.value?.error);
const entrySubmitDisabled = computed(() => !canWrite.value || entryTask.value && (!detailReady.value || entryTask.value.generation !== props.session.generation
    || entryTask.value.db !== db.value || entryTask.value.action === 'update' && !hasEntryChanges(entryTask.value)));
const dirty = computed(() => {
  const change = draft.value;
  if (!change) return false;
  if (change.ttlInput !== change.initialTtl) return true;
  if (change.renameInput != null && (editedName.value?.error || editedName.value?.base64 !== selected.value?.base64)) return true;
  if (change.renameTo || change.ttlMs != null) return true;
  if (change.action === 'string') return editedString.value.base64 !== change.expected;
  return !!change.action;
});
const selectionOutsideFilter = computed(() => selected.value && !keys.value.some(row => complete(row.key) && row.key.base64 === selected.value.base64) && (pattern.value || kind.value));
const ttlLabel = computed(() => {
  const ttl = detail.value?.ttlMs;
  if (ttl === -1) return '永久';
  return ttl >= 0 ? Math.ceil(ttl / 1000) + ' 秒' : '已过期';
});
const valueMode = computed({
  get: () => formats.value[db.value + ':' + selected.value?.base64] || 'auto',
  set: mode => { formats.value[db.value + ':' + selected.value?.base64] = mode; }
});
const currentConsole = computed(() => {
  const database = db.value;
  if (!consoles.has(database)) consoles.set(database, shallowReactive({ command: '', history: [], log: [] }));
  return consoles.get(database);
});
const currentInfoView = computed(() => {
  if (page.value === 'status' || page.value === 'topology') return page.value;
  return page.value === 'data' && !selected.value && !task.value ? 'status' : null;
});
const infoPending = computed(() => infoRequests.has(currentInfoView.value));
const topologySnapshot = computed(() => info.value.topology);
const discoveredSentinels = computed(() => info.value.sentinels?.nodes);
const topologyRows = computed(() => {
  const { config } = props.session;
  const rows = cluster.value ? clusterTopology(topologySnapshot.value ?? []) : replicationTopology(topologySnapshot.value, config);
  if (sentinel.value) {
    rows.push(...sentinelTopology(discoveredSentinels.value, [config, ...(config.redis.seeds ?? [])], config.redis.sentinelService));
  }
  return rows.map(row => {
    const [statusLabel, tone] = Object.hasOwn(topologyStatuses, row.status) ? topologyStatuses[row.status] : topologyStatuses.unknown;
    const statusTitle = cluster.value ? '集群链路' : row.role === 'sentinel' ? '哨兵状态'
      : row.role === 'replica' ? '复制状态' : row.status === 'not-probed' ? '探测状态' : '连接状态';
    return { ...row, statusLabel, statusTitle, statusTone: tone, statusClass: topologyStatusClasses[tone] };
  });
});
const keyLabel = computed(() => selected.value ? byteLabel(selected.value) : '');
const targetLabel = computed(() => props.session.name + ' · DB ' + db.value);

function parseTtlInput(value) {
  const text = String(value ?? '').trim();
  if (!text || text === '-1') return { ttlMs: 0 };
  const seconds = readUnsigned(text, 31536000000);
  return seconds === null || seconds === 0 ? { error: 'TTL 须为正整数，单位秒；-1 或留空为永久' } : { ttlMs: seconds * 1000 };
}

async function request(command, data = {}, targetDb = db.value) {
  const generation = props.session.generation;
  try {
    return await invokeCommand(command, { id: props.session.id, db: targetDb, ...data });
  } catch (cause) {
    if (targetDb === db.value) redis.reportFailure(props.session.id, generation, cause);
    throw cause;
  }
}

function reportRequestError(cause) {
  if (!connected.value && isRedisConnectionError(cause)) return;
  toast.error(redisErrorMessage(cause), 4000);
}

function entrySignature(row, kind = detail.value?.kind) {
  return row.index ?? (row.identity || (kind === 'hash' ? row.field.base64 : row.value.base64));
}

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
  scanStopRequested.value = false;
  scanPending.value = true;
  scanError.value = '';
  scanAllMode.value = all;
  scanCount.value = reset ? 0 : keys.value.length;
  if (reset) {
    needsScan = false;
    scanComplete.value = false;
    scanInvalidated.value = false;
    nextKeyCursor.value = '0';
    if (!retain) {
      keys.value = [];
      resetScroll();
      if (keyViewport.value) keyViewport.value.scrollTop = 0;
    }
  }
  try {
    await scanRedisKeyPages({
      start: nextKeyCursor.value, initial: reset ? [] : keys.value,
      ...scanOptions, publishIntermediate: !retain,
      readPage: async start => {
        const result = await request('redis_scan', { start, pattern: filterPattern, kind: filterKind, bulk: scanOptions.bulk }, database);
        if (revision === scanRevision && database === db.value) redis.reportHealth(props.session.id, generation, result);
        return result;
      },
      formatRow: formatKeyRow,
      isCurrent: () => !disposed && connected.value && revision === scanRevision && generation === props.session.generation && database === db.value,
      shouldPause: () => scanStopRequested.value || !scanOptions.bulk && (!props.active || page.value !== 'data'),
      onProgress: count => { scanCount.value = count; },
      onUpdate: result => {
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
    if (revision === scanRevision) scanPending.value = false;
  }
}

function queueKeyScroll(event) {
  if (keyScrollFrame) return;
  const target = event.currentTarget;
  keyScrollFrame = requestAnimationFrame(() => {
    keyScrollFrame = 0;
    if (target === keyViewport.value && target.clientHeight) setScrollTop(target.scrollTop);
  });
}

function searchKeys() {
  if (scanPending.value && pattern.value === patternInput.value) return;
  if (new TextEncoder().encode(patternInput.value).length > 1024) {
    toast.warning('键名匹配模式不能超过 1 KiB，可使用完整键名直接打开');
    return;
  }
  pattern.value = patternInput.value;
  return loadKeys();
}

function openExactKey() {
  const text = patternInput.value;
  const length = new TextEncoder().encode(text).length;
  if (!text || length > 8192) {
    toast.warning('请输入 8 KiB 以内的完整键名');
    return;
  }
  return openKey({ key: { base64: encodeText(text), length } });
}

function findMembers() {
  if (new TextEncoder().encode(memberInput.value).length > 1024) {
    toast.warning('成员匹配模式不能超过 1 KiB');
    return;
  }
  memberPattern.value = memberInput.value;
  return loadDetail(true, false, true);
}

async function loadDetail(reset = true, preservePosition = false, retain = preservePosition) {
  if (!connected.value || !selected.value || (!reset && (detailPending.value || !detailReady.value))) return;
  const revision = ++detailRevision;
  detailPending.value = true;
  const key = selected.value.base64;
  const database = db.value;
  const generation = props.session.generation;
  const pattern = memberPattern.value || null;
  const previous = detail.value;
  const isCurrent = () => !disposed && connected.value && revision === detailRevision && database === db.value
    && generation === props.session.generation && key === selected.value?.base64;
  const readPage = async start => {
    const result = await request('redis_detail', { key, start, memberPattern: pattern }, database);
    if (!isCurrent()) return null;
    if (!sameRedisPrimary(result.primary, props.session.primary)) {
      redis.reportHealth(props.session.id, generation, result);
      return null;
    }
    return result;
  };
  const pagesToRead = preservePosition ? Math.max(detailPageCount, Math.ceil((previous?.entries.length ?? 0) / 32)) : 1;
  if (reset && !retain) {
    detail.value = null;
    detailScrollTop = 0;
    if (detailViewport.value) detailViewport.value.scrollTop = 0;
  }
  try {
    let result = await readPage(reset ? '0' : previous.nextCursor);
    if (!result) return;
    if (!reset && result.kind !== previous.kind) return loadDetail(true);
    let pagesRead = 1;
    const searchedKind = result.kind;
    while (pattern && result.kind === searchedKind && !result.entries.length && result.nextCursor !== '0' && pagesRead < 4) {
      const start = result.nextCursor;
      result = await readPage(start);
      if (!result) return;
      if (result.kind !== searchedKind) throw new Error('键类型已变化，请重新读取');
      pagesRead += 1;
      if (start === result.nextCursor) break;
    }
    if (preservePosition && result.kind === previous?.kind && pagesToRead > 1) {
      const kind = result.kind;
      const entries = new Map(result.entries.map(row => [entrySignature(row, kind), row]));
      while (pagesRead < pagesToRead && result.nextCursor !== '0' && entries.size < previous.entries.length) {
        const start = result.nextCursor;
        result = await readPage(start);
        if (!result) return;
        pagesRead += 1;
        if (result.kind !== kind) throw new Error('键类型已变化，请重新读取');
        for (const row of result.entries) entries.set(entrySignature(row, kind), row);
        if (start === result.nextCursor) break;
      }
      if (result.kind === kind) result.entries = [...entries.values()];
    }
    if (result.kind === 'none') {
      detailPageCount = 0;
      detail.value = null;
      detailError.value = '键已过期或被删除';
      if (props.active) toast.info('键已过期或被删除');
      return;
    }
    if (!reset && detail.value?.kind === result.kind) {
      const unique = new Map(detail.value.entries.map(row => [entrySignature(row), row]));
      for (const row of result.entries) unique.set(entrySignature(row), row);
      result.entries = [...unique.values()];
    }
    detailPageCount = reset ? pagesRead : detailPageCount + pagesRead;
    detailGeneration.value = generation;
    detailError.value = '';
    detail.value = result;
    return true;
  } catch (cause) {
    if (isCurrent()) {
      detailError.value = redisErrorMessage(cause);
      if (props.active) reportRequestError(cause);
    }
  } finally {
    if (revision === detailRevision) detailPending.value = false;
  }
}

async function loadInfo(target = currentInfoView.value) {
  if (!connected.value || !props.active || !target || infoRequests.has(target)) return;
  const database = db.value;
  const generation = props.session.generation;
  const token = Symbol();
  infoRequests.set(target, token);
  infoLastRequested.set(target, Date.now());
  const isCurrent = () => infoRequests.get(target) === token && database === db.value && generation === props.session.generation;
  // A failure reading the Sentinel itself need not interrupt the data connection.
  const sentinels = target === 'topology' && sentinel.value
    ? invokeCommand('redis_sentinel_nodes', { id: props.session.id }).then(nodes => ({ nodes }), cause => ({ error: redisErrorMessage(cause) }))
    : Promise.resolve(null);
  try {
    const load = cluster.value && target === 'topology'
      ? await request('redis_cluster_nodes')
      : await request('redis_info', { section: target === 'topology' ? 'replication' : '' });
    if (!isCurrent()) return;
    info.value = { ...info.value, [target]: load, [target + 'UpdatedAt']: Date.now() };
    if (target === 'topology') topologyError.value = '';
    else if (info.value.statusError) {
      info.value = { ...info.value, statusError: '' };
    }
  } catch (cause) {
    if (isCurrent()) {
      const message = redisErrorMessage(cause);
      if (target === 'topology') topologyError.value = message;
      else info.value = { ...info.value, statusError: message };
      if (props.active && page.value === target) reportRequestError(cause);
    }
  } finally {
    if (isCurrent()) {
      const report = await sentinels;
      if (report && isCurrent()) {
        info.value = { ...info.value, sentinels: report.error ? { ...info.value.sentinels, error: report.error } : report };
      }
    }
    if (infoRequests.get(target) === token) infoRequests.delete(target);
  }
}

function resetInfo() {
  infoRequests.clear();
  infoLastRequested.clear();
  info.value = {};
  topologyError.value = '';
}

async function loadDatabases() {
  if (!connected.value || !props.active) return;
  const revision = ++databasesRevision;
  const generation = props.session.generation;
  databasesPending.value = true;
  try {
    const result = await request('redis_databases');
    if (revision !== databasesRevision || generation !== props.session.generation) return;
    databases.value = result;
    databasesError.value = '';
  } catch (cause) {
    if (revision === databasesRevision) databasesError.value = redisErrorMessage(cause);
  } finally {
    if (revision === databasesRevision) databasesPending.value = false;
  }
}

watch(infoCategories, options => {
  if (!options.some(option => option.value === infoCategory.value)) infoCategory.value = '';
});

async function copyInfo() {
  if (!info.value.status) return;
  try {
    await navigator.clipboard.writeText(info.value.status);
    toast.success('已复制 Redis INFO 输出');
  } catch {
    toast.error('无法访问剪贴板');
  }
}

watch([() => props.active, () => props.session.generation, page, currentInfoView], ([active, generation, , infoView]) => {
  if (!active || !generation || !connected.value) return;
  if (initializedGeneration !== generation) {
    initializedGeneration = generation;
    detailRevision += 1;
    detailPending.value = false;
    resetInfo();
    databases.value = null;
    databasesError.value = '';
    void loadDatabases();
    needsScan = true;
    void loadKeys(true, scanAllMode.value, true);
    if (selected.value && !draft.value) void loadDetail(true, true);
  } else if (needsScan) {
    void loadKeys();
  }
  if (infoView && Date.now() - (infoLastRequested.get(infoView) ?? 0) >= 15000) void loadInfo(infoView);
}, { immediate: true });
watch([() => props.active, page], ([active, currentPage]) => {
  if (!active || currentPage !== 'console') consoleConfirmation.value = null;
});
watch(kind, () => { needsScan = true; void loadKeys(); });
watch([db, () => props.session.generation], () => {
  batchMode.value = false;
  batchKeys.value = new Map();
});
watch(() => selected.value?.base64, () => {
  memberInput.value = '';
  memberPattern.value = '';
  advancedView.value = '';
  detailError.value = '';
}, { flush: 'sync' });
watch(() => detail.value?.kind, (current, previous) => {
  if (current !== previous) advancedView.value = '';
});
watch([() => props.active, connected, page, () => selected.value?.base64, db, () => props.session.generation],
  ([active, online, currentPage, key, database, generation], _, onCleanup) => {
    if (!active || !online || currentPage !== 'data' || key == null) return;
    let cancelled = false;
    let timer;
    onCleanup(() => { cancelled = true; clearTimeout(timer); });
    const poll = async () => {
      if (!saving.value && !dbPending.value && !detailPending.value && detailReady.value && !task.value) {
        const revision = detailRevision;
        try {
          const health = await request('redis_ttl', { key }, database);
          if (!cancelled && revision === detailRevision && generation === props.session.generation && detailReady.value) {
            if (!sameRedisPrimary(health.primary, props.session.primary)) {
              redis.reportHealth(props.session.id, generation, health);
            } else if (detail.value.ttlMs !== health.ttlMs) {
              detail.value = { ...detail.value, ttlMs: health.ttlMs };
            }
          }
        } catch (cause) {
          if (!cancelled) redis.reportFailure(props.session.id, generation, cause);
        }
      }
      if (!cancelled) timer = setTimeout(poll, 5000);
    };
    timer = setTimeout(poll, 5000);
  }, { immediate: true });
watch([() => props.active, () => props.session.status, () => props.session.closing], ([active, status, closing], _, onCleanup) => {
  retryDelay.value = null;
  if (!active || closing) return;
  let timer;
  let cancelled = false;
  onCleanup(() => {
    cancelled = true;
    clearTimeout(timer);
  });

  if (status === 'disconnected') {
    retryDelay.value = redisReconnectDelay(props.session, retryAttempts);
    if (retryDelay.value === null) return;
    const retry = () => {
      if (saving.value || dbPending.value) {
        timer = setTimeout(retry, 1000);
        return;
      }
      retryAttempts += 1;
      void redis.connect(props.session.id, { automatic: true });
    };
    timer = setTimeout(retry, retryDelay.value);
    return;
  }

  if (status !== 'connected') return;
  retryAttempts = 0;
  const probe = async () => {
    if (!saving.value && !dbPending.value) {
      const id = props.session.id;
      const generation = props.session.generation;
      const targetDb = db.value;
      try {
        const health = await invokeCommand('redis_ping', { id, db: targetDb });
        if (!cancelled && targetDb === db.value) redis.reportHealth(id, generation, health);
      } catch (cause) {
        if (!cancelled && targetDb === db.value) redis.reportFailure(id, generation, cause, true);
      }
    }
    if (!cancelled && connected.value) timer = setTimeout(probe, 15000);
  };
  timer = setTimeout(probe, 15000);
}, { immediate: true });
watch(keyViewport, (element, _, onCleanup) => {
  if (!element) return;
  const restore = () => {
    if (!element.clientHeight) return;
    const top = scrollTop.value;
    setViewportHeight(element.clientHeight);
    if (element.scrollTop !== top) element.scrollTop = scrollTop.value;
  };
  restore();
  const observer = new ResizeObserver(restore);
  observer.observe(element);
  onCleanup(() => {
    observer.disconnect();
    cancelAnimationFrame(keyScrollFrame);
    keyScrollFrame = 0;
  });
}, { flush: 'post' });
watch(detailViewport, element => {
  if (element) element.scrollTop = detailScrollTop;
}, { flush: 'post' });

function showTask(state) {
  task.value = { db: db.value, generation: props.session.generation, ...state, returnPage: page.value, trigger: document.activeElement, keyLabel: keyLabel.value };
  page.value = 'data';
  focusTask();
}

function focusTask() {
  nextTick(() => (taskRef.value?.querySelector('form [data-initial-focus]')
    || taskRef.value?.querySelector('[data-initial-focus]'))?.focus());
}

function closeTask(restoreFocus = true) {
  const previous = task.value;
  task.value = previous.previous ?? null;
  if (previous.type !== 'entry') page.value = previous.returnPage;
  if (!restoreFocus) return;
  if (task.value) focusTask();
  else nextTick(() => {
    if (!props.active || page.value !== 'data') return;
    const preferred = previous.trigger?.disabled ? previous.trigger.closest('form')?.querySelector('input') : previous.trigger;
    if (preferred?.getClientRects().length && !preferred.disabled) preferred.focus({ preventScroll: true });
    else focusBrowser();
  });
}

function focusBrowser() {
  if (!props.active || page.value !== 'data') return;
  if (keyViewport.value?.getClientRects().length) {
    (keyViewport.value.querySelector('[aria-pressed="true"]') || keySearch.value?.querySelector('input'))?.focus();
  } else {
    detailHeader.value?.querySelector('[data-close-key]')?.focus();
  }
}

function resolveGuard(value) {
  const resolve = guardResolve;
  guardResolve = undefined;
  closeTask(!value);
  resolve?.(value);
}

async function canLeave() {
  if (saving.value || moving.value || dbPending.value || confirmingDelete.value || guardResolve) return false;
  if (structuredDirty.value) {
    try {
      await confirm({ title: '有未保存的 JSON 修改', content: '放弃此路径的修改并继续？', okText: '放弃修改', cancelText: '继续编辑' });
    } catch {
      return false;
    }
    structuredDraft.value = null;
    structuredRevision.value += 1;
  }
  if (!dirty.value && !hasEntryChanges(entryTask.value)) {
    draft.value = null;
    task.value = null;
    return true;
  }
  redis.activate(props.session.id);
  showTask({ type: 'unsaved', title: '有未保存的修改', previous: task.value });
  return new Promise(resolve => { guardResolve = resolve; });
}

function hasEntryChanges(entry) {
  return entry && (entry.action === 'add' || entry.action === 'update') && (entry.field !== ''
    || entry.value !== (entry.row ? readText(entry.row.value) ?? '' : '')
    || entry.score !== (entry.row?.score || '0'));
}

onMounted(() => redis.guardClose(props.session.id, canLeave));
onBeforeUnmount(() => {
  disposed = true;
  cancelAnimationFrame(keyScrollFrame);
  redis.guardClose(props.session.id, null);
  scanRevision += 1;
  detailRevision += 1;
  infoRequests.clear();
  databasesRevision += 1;
  guardResolve?.(false);
});

async function openKey(row) {
  if (task.value || !complete(row.key)) return;
  const changed = selected.value?.base64 !== row.key.base64;
  if (changed && !await canLeave()) return;
  narrowView.value = 'detail';
  if (changed) {
    memberPattern.value = '';
    selected.value = row.key;
    void loadDetail();
  }
  nextTick(focusBrowser);
}

async function closeKey() {
  if (task.value || !await canLeave()) return;
  detailRevision += 1;
  detailPending.value = false;
  selected.value = null;
  memberPattern.value = '';
  detail.value = null;
  narrowView.value = 'keys';
  nextTick(focusBrowser);
}

function toggleGroup(row) {
  const expanded = new Set(expandedGroups.value);
  if (expanded.has(row.id)) expanded.delete(row.id);
  else expanded.add(row.id);
  expandedGroups.value = expanded;
}

async function switchDb(value = dbInput.value) {
  if (cluster.value || !connected.value || saving.value || dbPending.value || task.value || consoleConfirmation.value) return;
  const target = readUnsigned(String(value), 4294967295);
  if (target === null) {
    toast.warning('请输入有效的 DB 编号');
    return;
  }
  dbInput.value = String(db.value);
  if (target === db.value || !await canLeave()) return;
  if (!connected.value || saving.value || dbPending.value) return;
  dbPending.value = true;
  const generation = props.session.generation;
  let health;
  try {
    health = await request('redis_ping', {}, target);
  } catch (cause) {
    reportRequestError(cause);
    return;
  } finally {
    dbPending.value = false;
  }
  if (!connected.value || generation !== props.session.generation) return;
  db.value = target;
  expandedGroups.value = new Set();
  dbInput.value = String(target);
  scanRevision += 1;
  scanPending.value = false;
  keys.value = [];
  scanAllMode.value = false;
  nextKeyCursor.value = '0';
  needsScan = true;
  detailRevision += 1;
  detailPending.value = false;
  selected.value = null;
  memberPattern.value = '';
  detail.value = null;
  narrowView.value = 'keys';
  resetInfo();
  redis.reportHealth(props.session.id, generation, health);
  if (generation === props.session.generation) await Promise.all([loadKeys(), loadInfo(), loadDatabases()]);
}

async function refresh() {
  if (task.value || !await canLeave()) return;
  await Promise.all([
    loadKeys(true, scanAllMode.value, true),
    selected.value ? reloadDetail() : loadInfo('status'),
    loadDatabases(),
  ]);
}

async function reloadDetail() {
  if (await loadDetail(true, true)) structuredRefresh.value += 1;
}

async function refreshDetail() {
  if (!connected.value || !selected.value || detailPending.value || task.value && !entryTask.value || !await canLeave()) return;
  await reloadDetail();
}

function openVerification() {
  if (!connected.value || !writeUncertain.value || saving.value || dbPending.value ||
    guardResolve || task.value?.type === 'verify') return;
  showTask({
    type: 'verify', title: '核实写入结果', db: db.value, generation: props.session.generation,
    operationId: writeState.value.operationId,
    rows: null, pending: false, previous: task.value,
  });
  void readVerification();
}

async function readVerification() {
  const verification = task.value;
  const targetDb = verification.db;
  if (verification.pending || !connected.value || targetDb !== db.value ||
    verification.operationId !== writeState.value?.operationId) return;
  const { targets } = writeState.value;
  const generation = props.session.generation;
  verification.rows = null;
  verification.pending = true;
  try {
    const rows = [];
    for (let index = 0; index < targets.length; index += 3) {
      const slice = await Promise.all(targets.slice(index, index + 3).map(target => readVerificationTarget(target, targetDb)));
      if (task.value !== verification || generation !== props.session.generation) return;
      rows.push(...slice);
    }
    if (task.value !== verification) return;
    const observed = rows.filter(row => !row.error);
    const primary = observed[0]?.detail.primary;
    if (!connected.value || props.session.generation !== generation ||
      observed.some(row => !sameRedisPrimary(primary, row.detail.primary)
        || row.inspections.some(item => !sameRedisPrimary(primary, item.primary)))) {
      toast.warning('连接或主节点已变化，请重新读取目标键');
      return;
    }
    redis.reportHealth(props.session.id, generation, { primary });
    verification.generation = props.session.generation;
    verification.rows = rows;
  } catch (cause) {
    if (task.value === verification) reportRequestError(cause);
  } finally {
    verification.pending = false;
  }
}

async function readVerificationTarget(target, targetDb) {
  const { key } = target;
  const label = byteLabel({ base64: key, length: decodeBytes(key).length });
  try {
    const metadataOnly = !!(target.inspections?.length || target.expectedMissing || target.ttlMs != null && target.expectedValue == null);
    const detail = await request('redis_detail', { key, start: '0', metadataOnly }, targetDb);
    const inspections = [];
    for (const check of target.inspections ?? []) {
      const result = await request('redis_inspect', { key, query: { view: check.view, argument: check.argument } }, targetDb);
      inspections.push({ ...check, value: result.items[0]?.[0], actualScore: readText(result.items[0]?.[1]), primary: result.primary });
    }
    return { ...target, label, detail, inspections };
  } catch (cause) {
    return { key, label, error: redisErrorMessage(cause) };
  }
}

function finishVerification(confirmed = false) {
  if (confirmed && !verificationReady.value) return;
  const verification = task.value;
  if (confirmed) {
    if (!redis.confirmWrite(props.session.config, verification.db, verification.operationId)) return;
    toast.success('已核实目标键，可继续操作');
  }
  closeTask();
}

function verificationBytes(base64) {
  return { base64, length: decodeBytes(base64).length };
}

function inspectionLabel(check) {
  if (check.summary != null) return check.summary;
  const kind = check.view === 'hash_field' ? '字段' : '成员';
  return kind + ' ' + byteLabel(verificationBytes(check.argument));
}

function beginDraft(change) {
  const ttl = detail.value?.ttlMs;
  const initialTtl = ttl > 0 ? String(Math.ceil(ttl / 1000)) : '-1';
  draft.value = { generation: props.session.generation, ttlInput: initialTtl, initialTtl, ...draft.value, ...change };
}

function openStringEditor() {
  const value = detail.value?.value;
  if (!complete(value)) return;
  const text = formatStringInput(value, 'utf8');
  const mode = valueMode.value;
  const format = mode === 'hex' || mode === 'base64' ? mode : text === null ? 'hex' : 'utf8';
  beginDraft({
    action: 'string',
    expected: value.base64,
    stringInput: { format, text: format === 'utf8' ? text : formatStringInput(value, format) },
  });
  nextTick(() => stringEditor.value?.querySelector('textarea')?.focus());
}

function entryTarget(action, row) {
  const current = detail.value.kind;
  return {
    type: 'entry', action, row, kind: current, key: selected.value.base64,
    db: db.value, generation: props.session.generation,
    expectedSize: current === 'list' && row ? detail.value.size : undefined,
    field: '',
    value: row ? readText(row.value) ?? '' : '',
    score: row?.score || '0',
  };
}

function showEntry(action, row) {
  if (!entryAvailable.value || (action !== 'view' && (!entryEditable.value || row && !canChangeEntry(row, true)))) return;
  const target = entryTarget(action, row);
  const label = target.kind === 'hash' ? '字段' : '成员';
  const titles = { view: '查看', add: '新增', update: '编辑' };
  showTask({ ...target, title: titles[action] + label });
  if (action === 'view') {
    nextTick(() => entryPane.value?.querySelector('[data-entry-close]')?.focus({ preventScroll: true }));
  }
}

function canChangeEntry(row, edit = false) {
  return entryEditable.value && complete(row.value)
    && (detail.value.kind !== 'hash' || complete(row.field))
    && (row.score === '' || Number.isFinite(Number(row.score)))
    && (!edit || readText(row.value) !== null);
}

function canMoveEntry(row, direction) {
  const destination = row.index + direction;
  const neighbor = listEntriesByIndex.value.get(destination);
  return !task.value && canChangeEntry(row) && destination >= 0 && destination < detail.value.size
    && (!neighbor || complete(neighbor.value));
}

async function moveEntry(row, direction) {
  if (!canMoveEntry(row, direction)) return;
  const snapshot = detail.value;
  const key = selected.value.base64;
  const database = db.value;
  const generation = props.session.generation;
  const position = row.index + direction;
  moving.value = true;
  try {
    let neighbor = listEntriesByIndex.value.get(position);
    if (!neighbor) {
      const result = await request('redis_inspect', { key, query: { view: 'list_index', argument: String(position) } }, database);
      const value = result.items[0]?.[0];
      if (!sameRedisPrimary(result.primary, props.session.primary) || !complete(value)) {
        toast.warning('相邻元素已变化或当前无法完整读取，请刷新列表');
        return;
      }
      neighbor = { ...row, index: position, value };
    }
    if (task.value || database !== db.value || generation !== props.session.generation || selected.value?.base64 !== key
      || detail.value?.entries !== snapshot.entries) return;
    const moved = await apply({
      action: 'move', kind: 'list', key, index: row.index, moveTo: position, expectedSize: snapshot.size,
      expected: row.value.base64, expectedNeighbor: neighbor.value.base64,
    });
    if (!moved || generation !== props.session.generation || selected.value?.base64 !== key
      || detail.value?.entries !== snapshot.entries) return;
    detail.value = swapRedisListEntries(detail.value, row, neighbor);
    moving.value = false;
    await nextTick();
    if (props.active) {
      const target = detailViewport.value?.querySelector('[data-list-index="' + position + '"]');
      const button = target?.querySelector('[data-member-menu]:not([disabled])');
      button?.focus({ preventScroll: true });
      button?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  } catch (cause) {
    reportRequestError(cause);
  } finally {
    moving.value = false;
  }
}

function updateEntryField(name, value) {
  if (entryTask.value) entryTask.value[name] = value;
}

function openRename() {
  const name = readText(selected.value) ?? '';
  beginDraft({ renameInput: name });
  nextTick(() => { renameInput.value?.$el?.focus(); renameInput.value?.$el?.select(); });
}

function openTtlEditor() {
  beginDraft({});
  nextTick(() => {
    ttlEditor.value?.$el?.focus();
    ttlEditor.value?.$el?.select();
  });
}

async function applyEntry(entry) {
  if (!detailReady.value || entry.db !== db.value || entry.generation !== props.session.generation || entry.key !== selected.value?.base64) {
    toast.warning('连接或目标键已变化，请重新打开此操作');
    return false;
  }
  const score = entry.kind === 'zset' ? readScore(entry.score) : undefined;
  if (score === null) {
    toast.warning('请输入有效的分数');
    return false;
  }
  return apply({
    key: entry.key,
    kind: entry.kind,
    action: entry.action,
    field: entry.row?.field.base64 ?? encodeText(entry.field),
    expected: entry.row?.value.base64,
    expectedSize: entry.expectedSize,
    value: entry.value,
    index: entry.row?.index,
    score,
    expectedScore: entry.kind === 'zset' && entry.row ? Number(entry.row.score) : undefined,
  });
}

async function confirmDelete(row) {
  if (row ? !canChangeEntry(row) : !editable.value || draft.value) return;
  const database = db.value;
  const generation = props.session.generation;
  const key = selected.value.base64;
  const snapshot = detail.value;
  const entry = row ? entryTarget('remove', row) : null;
  const keyName = keyLabel.value;
  const kind = snapshot.kind;
  const rowName = row && (kind === 'hash' ? '字段「' + byteLabel(row.field) + '」'
    : kind === 'list' ? '索引 ' + row.index + ' 的元素「' + byteLabel(row.value) + '」' : '成员「' + byteLabel(row.value) + '」');
  confirmingDelete.value = true;
  try {
    await confirm({
      title: '确认删除',
      content: row ? `删除 DB ${database} 中键「${keyName}」的${rowName}？` : `删除 DB ${database} 中的键「${keyName}」及其全部数据？`,
      okText: '删除',
      cancelText: '取消',
      danger: true,
    });
  } catch {
    return;
  } finally {
    confirmingDelete.value = false;
  }
  if (disposed || !props.active || page.value !== 'data' || !keyWritable.value || database !== db.value
    || generation !== props.session.generation || key !== selected.value?.base64) return;
  if (entry) {
    if (!await applyEntry(entry)) return;
    if (entryTask.value) closeTask(false);
    await loadDetail(true, true);
    if (detail.value) return;
  } else {
    const change = { action: 'delete', kind, key, expectedSize: snapshot.size };
    if (kind === 'string' && complete(snapshot.value)) change.expected = snapshot.value.base64;
    if (!await apply(change)) return;
  }
  patchKeyCache([key]);
  selected.value = null;
  detail.value = null;
  narrowView.value = 'keys';
  void loadDatabases();
}

async function saveAndContinue() {
  const entry = task.value?.previous?.type === 'entry' ? task.value.previous : null;
  if (!await (entry ? applyEntry(entry) : saveDraft(true))) return;
  if (entry) task.value.previous = null;
  resolveGuard(true);
}

async function apply(change) {
  if (!canWrite.value) return false;
  const targetDb = db.value;
  const expectedPrimary = props.session.primary;
  saving.value = true;
  try {
    await redis.executeWrite(props.session.config, targetDb, changeVerificationTargets(change), operationId =>
      request('redis_mutate', { change: { ...change, operationId }, expectedPrimary }, targetDb));
    const success = { delete: 'Redis 键已删除', create: 'Redis 键已创建', move: 'List 元素已移动' };
    toast.success(success[change.action] ?? 'Redis 修改已保存');
    return true;
  } catch (cause) {
    if (writeUncertain.value) {
      toast.warning(redisErrorMessage(cause), 4000);
    } else {
      reportRequestError(cause);
    }
    return false;
  } finally {
    saving.value = false;
  }
}

async function saveJson(change) {
  if (!canWrite.value || !detailReady.value || detailPending.value || detail.value.ttlMs === -2 || change.key !== selected.value?.base64 || task.value) return false;
  const targetDb = db.value;
  const expectedPrimary = props.session.primary;
  saving.value = true;
  try {
    await redis.executeWrite(props.session.config, targetDb, changeVerificationTargets({ ...change, action: 'json' }), operationId =>
      request('redis_json_set', { change: { ...change, operationId }, expectedPrimary }, targetDb));
    toast.success('Redis JSON 路径已更新');
    return true;
  } catch (cause) {
    reportRequestError(cause);
    return false;
  } finally {
    saving.value = false;
  }
}

function toggleBatchMode() {
  if (!canWrite.value || moving.value || structuredDirty.value) return;
  batchMode.value = !batchMode.value;
  if (!batchMode.value) batchKeys.value = new Map();
}

function handleKeyClick(row) {
  if (row.group) return toggleGroup(row);
  if (!batchMode.value) return openKey(row);
  const next = new Map(batchKeys.value);
  const key = row.key.base64;
  if (!next.delete(key)) {
    if (next.size >= 50) return toast.warning('每次最多选择 50 个键');
    next.set(key, { key, kind: row.kind, label: row.fullLabel || byteLabel(row.key) });
  }
  batchKeys.value = next;
}

function openBatch() {
  if (!canWrite.value || moving.value || !batchKeys.value.size || dirty.value || structuredDirty.value || task.value) return;
  batchDialog.value = {
    targets: [...batchKeys.value.values()], database: db.value, generation: props.session.generation,
    expectedPrimary: props.session.primary,
  };
}

async function executeBatch(action, ttlMs) {
  const batch = batchDialog.value;
  if (!canWrite.value || !batch || batch.database !== db.value || batch.generation !== props.session.generation) {
    throw new Error('连接或数据库已变化，请重新选择目标');
  }
  const verification = batch.targets.map(({ key }) => ({ key, expectedMissing: action === 'delete', ttlMs }));
  saving.value = true;
  try {
    const results = await redis.executeWrite(props.session.config, batch.database, verification, operationId =>
      request('redis_batch', {
        change: { action, ttlMs, targets: batch.targets.map(({ key, kind }) => ({ key, kind })), operationId },
        expectedPrimary: batch.expectedPrimary,
      }, batch.database));
    batchMode.value = false;
    batchKeys.value = new Map();
    if (!disposed && db.value === batch.database && props.session.generation === batch.generation) {
      const updated = results.filter(row => row.status === 'ok').map(row => row.key);
      if (action === 'delete' && updated.length) {
        patchKeyCache(updated);
        if (updated.includes(selected.value?.base64)) {
          detailRevision += 1;
          detailPending.value = false;
          selected.value = null;
          detail.value = null;
          narrowView.value = 'keys';
        }
        void loadDatabases();
      } else if (action === 'ttl' && updated.includes(selected.value?.base64)) {
        void loadDetail(true, true);
      }
    }
    return results;
  } catch (cause) {
    if (!writeUncertain.value) throw cause;
    return batch.targets.map(({ key }) => ({ key, status: 'unknown', message: redisErrorMessage(cause) }));
  } finally {
    saving.value = false;
  }
}

async function saveDraft(leaving = false) {
  if (!dirty.value) {
    discardDraft();
    return true;
  }
  if (writeBlocked.value || draftError.value) return false;
  const { generation, stringInput, renameInput: name, ttlInput, initialTtl, ...pending } = draft.value;
  if (generation !== props.session.generation || !selected.value || !detailReady.value) {
    toast.warning('连接已变化，请放弃当前编辑后重新读取键详情');
    return false;
  }
  const change = { action: 'metadata', ...pending, key: selected.value.base64, kind: detail.value.kind };
  if (change.action === 'metadata') {
    change.expectedSize = detail.value.size;
    if (change.kind === 'string' && complete(detail.value.value)) change.expected = detail.value.value.base64;
  }
  if (ttlInput !== initialTtl) change.ttlMs = editedTtl.value.ttlMs;
  if (name != null && editedName.value.base64 !== selected.value.base64) change.renameTo = editedName.value.base64;
  if (stringInput) change.valueBase64 = editedString.value.base64;
  if (!await apply(change)) return false;
  if (generation !== props.session.generation || selected.value?.base64 !== change.key) {
    draft.value = null;
    return true;
  }
  const stored = change.valueBase64 != null ? verificationBytes(change.valueBase64) : detail.value?.value;
  if (detail.value) {
    detail.value = {
      ...detail.value,
      value: stored,
      size: stored?.length ?? detail.value.size,
      ttlMs: change.ttlMs === 0 ? -1 : change.ttlMs ?? detail.value.ttlMs,
    };
  }
  if (change.renameTo) {
    patchKeyCache([change.key], [{ key: change.renameTo, kind: change.kind }]);
    selected.value = { base64: change.renameTo, length: atob(change.renameTo).length };
  }
  draft.value = null;
  const keysChanged = !!change.renameTo;
  if (keysChanged) void loadDatabases();
  if (!leaving) await loadDetail(true, true);
  return true;
}

function discardDraft() {
  draft.value = null;
  if (!detailReady.value && connected.value && selected.value && !detailPending.value) void reloadDetail();
}

async function submitEntryTask() {
  const current = entryTask.value;
  if (!current || current.action === 'view' || entrySubmitDisabled.value) return;
  if (current.db !== db.value || current.generation !== props.session.generation) {
    toast.warning('连接或数据库已变化，请关闭此操作并重新打开');
    return;
  }
  if (!await applyEntry(current)) return;
  closeTask();
  await loadDetail(true, true);
}

async function submitCreate(change) {
  const current = task.value;
  if (current?.type !== 'create' || !canWrite.value) return;
  if (current.db !== db.value || current.generation !== props.session.generation) {
    toast.warning('连接或数据库已变化，请重新打开新建键');
    return;
  }
  if (!await apply(change)) return;
  if (disposed || task.value !== current || current.db !== db.value || current.generation !== props.session.generation) return;
  patchKeyCache([], [{ key: change.key, kind: change.kind }]);
  closeTask(false);
  selected.value = { base64: change.key, length: atob(change.key).length };
  narrowView.value = 'detail';
  await loadDetail();
  void loadDatabases();
  if (props.active) focusBrowser();
}

async function createKey() {
  if (!canWrite.value || task.value || !await canLeave()) return;
  showTask({
    type: 'create', title: '新建键', createDraft: createRedisKeyDraft(),
  });
}

async function copyKey() {
  const text = readText(selected.value);
  try {
    await navigator.clipboard.writeText(text ?? selected.value.base64);
    toast.success(text === null ? '已复制键名的 Base64 字节表示' : '已复制键名');
  } catch {
    toast.error('无法访问剪贴板');
  }
}

async function runCommand() {
  const state = currentConsole.value;
  const command = state.command.trim();
  if (!props.active || page.value !== 'console' || !connected.value || state.log.at(-1)?.pending || consoleConfirmation.value || !command) return;
  let args;
  try {
    args = commandArgs(command);
  } catch (cause) {
    reportRequestError(cause);
    return;
  }
  const execution = { state, database: db.value, generation: props.session.generation, command, args };
  if (consoleWrites.has(args[0]?.toUpperCase())) {
    if (readOnly.value) {
      toast.warning('当前 Redis 会话为只读');
      return;
    }
    if (writeBlocked.value || saving.value || dbPending.value || dirty.value || editingEntry.value) {
      toast.warning('请先处理当前数据库的待核实写入或键详情中的修改');
      return;
    }
    consoleConfirmation.value = { ...execution, writes: true, expectedPrimary: props.session.primary };
    return;
  }
  await executeConsole(execution);
}

function confirmConsoleWrite() {
  const execution = consoleConfirmation.value;
  if (!execution || !props.active || page.value !== 'console') return;
  consoleConfirmation.value = null;
  void executeConsole(execution);
}

async function executeConsole({ state, database, generation, command, args, writes, expectedPrimary }) {
  if (!connected.value || state.log.at(-1)?.pending || database !== db.value || generation !== props.session.generation) return;
  if (writes && (!canWrite.value || moving.value || editingEntry.value || dirty.value || structuredDirty.value)) return;
  const commandPreview = command.length > 2048 ? command.slice(0, 2048) + '…' : command;
  const entry = { id: ++consoleSequence, command: commandPreview, result: '执行中…', pending: true };
  state.log = [...state.log.slice(-19), entry];
  if (writes) saving.value = true;
  state.command = '';
  state.history = [command, ...state.history.filter(item => item !== command)].slice(0, 50);
  let result;
  let failed = false;
  try {
    result = writes
      ? await redis.executeWrite(props.session.config, database, consoleVerificationTargets(args), operationId =>
          request('redis_console', { args, operationId, expectedPrimary }, database))
      : await request('redis_console', { args }, database);
    if (writes) {
      if (entryTask.value?.action === 'view') closeTask(false);
      await syncConsoleKey(encodeText(args[1]), database, generation);
    }
  } catch (cause) {
    result = redisErrorMessage(cause);
    failed = true;
    if (props.active && page.value === 'console') reportRequestError(cause);
  } finally {
    const output = String(result ?? '');
    const preview = output.length > 16384 ? output.slice(0, 16384) + '\n… 输出过长，已截断预览' : output;
    state.log = [...state.log.slice(0, -1), { ...entry, result: preview, failed, pending: false }];
    if (writes) saving.value = false;
  }
}

async function syncConsoleKey(key, database, generation) {
  try {
    const result = await request('redis_detail', { key, start: '0', metadataOnly: true }, database);
    if (disposed || db.value !== database || generation !== props.session.generation) return;
    if (!sameRedisPrimary(result.primary, props.session.primary)) {
      redis.reportHealth(props.session.id, generation, result);
      return;
    }
    const existed = keys.value.some(row => complete(row.key) && row.key.base64 === key);
    const present = result.kind !== 'none';
    patchKeyCache(present ? [] : [key], present ? [{ key, kind: result.kind }] : []);
    if (selected.value?.base64 === key) void loadDetail(true, true);
    if (existed !== present) void loadDatabases();
  } catch (cause) {
    if (props.active) reportRequestError(cause);
  }
}

function focusKeys(event) {
  const buttons = [...event.currentTarget.querySelectorAll('[data-redis-row]:not([disabled])')];
  const offset = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
  if (!offset) return;
  const index = buttons.indexOf(document.activeElement);
  if (buttons[index + offset]) {
    event.preventDefault();
    buttons[index + offset].focus();
  }
}
</script>

<template>
  <section class="redis-panel flex h-full min-h-0 flex-col text-foreground" aria-label="Redis 会话">
    <div v-if="databasesError || databases?.warnings?.length" role="status" class="flex shrink-0 flex-wrap items-center gap-2 border-b border-border px-3 py-2 text-xs text-muted-foreground">
      <span>{{ databasesError || databases.warnings.join('；') }}</span>
      <form v-if="!cluster && databases?.total == null" class="flex items-center gap-2" @submit.prevent="switchDb()">
        <Input v-model="dbInput" class="w-24" inputmode="numeric" aria-label="手动指定数据库编号" :disabled="!connected || dbPending || !!task" />
        <Button type="submit" size="sm" variant="outline" :disabled="!connected || dbPending || !!task || requestedDb === null || requestedDb === db">切换</Button>
      </form>
    </div>
    <div v-if="writeUncertain" class="flex flex-wrap items-center gap-2 border-b border-border px-3 py-1.5 text-xs">
      <span class="text-destructive" role="status">DB {{ db }} 有写入结果待核实</span>
      <Button v-if="task?.type !== 'verify'" size="xs" variant="outline" :disabled="!connected || saving || dbPending || task?.type === 'unsaved'" @click="openVerification">核实写入</Button>
    </div>
    <p v-if="readOnly" class="border-b border-border px-3 py-1.5 text-xs text-muted-foreground" role="status">当前会话为只读</p>
    <Tabs v-if="active" v-model="page" :unmount-on-hide="true" activation-mode="manual" class="min-h-0 flex-1 !gap-0">
      <div class="redis-toolbar flex shrink-0 items-center gap-2 border-b border-border pb-2 pt-1 pl-3 pr-20">
        <div class="flex min-w-0 flex-1 items-center overflow-x-auto">
          <TabsList class="shrink-0" variant="line" aria-label="Redis 视图">
            <TabsTrigger v-for="item in pages" :key="item.id" :value="item.id"
              :disabled="task?.type === 'unsaved' || structuredDirty && item.id !== 'data'">{{ item.label }}</TabsTrigger>
          </TabsList>
        </div>
        <div class="ml-auto flex shrink-0 items-center gap-1">
          <Button v-if="session.status === 'disconnected'" variant="outline" size="sm" @click="redis.connect(session.id)">重连</Button>
          <SettingsSelect item-class="text-sm" :model-value="db" :options="databaseOptions" :trigger-label="'DB ' + db"
            aria-label="选择 Redis 数据库" class="redis-db-select !w-24"
            :disabled="!connected || cluster || saving || dbPending || !!task || !!consoleConfirmation" @update:model-value="switchDb" />
        </div>
      </div>
      <TabsContent value="data" class="redis-data-page min-h-0 flex-1">
        <RedisSplitPane :view="task ? 'detail' : narrowView">
          <template #keys>
          <section class="flex h-full min-h-0 min-w-0 flex-col" aria-label="键列表">
            <header class="grid shrink-0 gap-2 px-2.5 pb-2 pt-2.5">
              <form ref="keySearch" class="flex min-w-0 items-center gap-1" autocomplete="off" @submit.prevent="searchKeys">
                <Input v-model="patternInput" :maxlength="8192" type="text" size="sm" class="min-w-0 flex-1"
                  placeholder="键名模式，例如 user:*" aria-label="搜索 Redis 键" :disabled="!!task" />
                <RedisIconButton type="submit" label="搜索" :disabled="!connected || !!task"><Search /></RedisIconButton>
                <RedisIconButton label="按完整键名打开" :disabled="!connected || !!task || !patternInput" @click="openExactKey">
                  <ArrowRightToLine />
                </RedisIconButton>
              </form>
              <div class="flex min-w-0 flex-wrap items-center gap-1">
                <SettingsSelect item-class="!text-[12px] [--redis-body-size:12px]" v-model="kind" class="redis-type-filter" aria-label="键类型筛选"
                  :options="filters" :disabled="!connected || !!task">
                  <template #option="{ option }"><RedisTypeBadge v-if="option.value" :kind="option.value" /><span v-else>{{ option.label }}</span></template>
                </SettingsSelect>
                <div class="ml-auto flex shrink-0 items-center gap-1">
                  <RedisIconButton label="刷新" :disabled="!connected || scanPending || detailPending || databasesPending || infoPending || !!task" @click="refresh"><RefreshCw /></RedisIconButton>
                  <RedisIconButton label="新建键" :disabled="!canWrite || !!task" @click="createKey"><Plus /></RedisIconButton>
                  <RedisIconButton :label="batchMode ? '退出批量选择' : '批量选择'" :variant="batchMode ? 'secondary' : 'ghost'"
                    :disabled="!canWrite || structuredDirty || !!task" @click="toggleBatchMode"><ListChecks /></RedisIconButton>
                </div>
              </div>
              <div v-if="batchMode" class="flex items-center justify-between gap-2">
                <span class="text-xs text-muted-foreground" aria-live="polite">已选择 {{ batchKeys.size }} / 50 个键</span>
                <Button variant="outline" size="xs" :disabled="!canWrite || !batchKeys.size || dirty || structuredDirty || !!task"
                  @click="openBatch">批量操作</Button>
              </div>
            </header>
            <div ref="keyViewport" class="min-h-0 flex-1 overflow-auto p-1 [overflow-anchor:none]" @keydown="focusKeys" @scroll.passive="queueKeyScroll">
              <div v-if="keys.length" class="relative" :style="{ height: totalHeight + 'px' }">
                <div class="absolute inset-x-0 top-0" :style="{ transform: 'translateY(' + translateY + 'px)' }">
                  <TooltipHint v-for="row in visibleItems" :key="row.id"
                    v-memo="[row, selected?.base64 === row.key?.base64, !!task, batchMode, batchKeys.has(row.key?.base64)]"
                    :text="row.group ? row.label : (row.fullLabel || row.label) + '\n' + (redisTypeByName.get(row.kind)?.label ?? row.kind)" side="right">
                    <Button data-redis-row :data-redis-group="row.group ? '' : undefined" :data-redis-key="row.group ? undefined : ''"
                      :variant="!row.group && complete(row.key) && (batchMode ? batchKeys.has(row.key.base64) : selected?.base64 === row.key.base64) ? 'secondary' : 'ghost'"
                      :aria-pressed="row.group ? undefined : complete(row.key) && (batchMode ? batchKeys.has(row.key.base64) : selected?.base64 === row.key.base64)"
                      :aria-expanded="row.group ? row.expanded : undefined" size="sm" class="w-full !justify-start gap-1.5 !transition-none"
                      :class="{ 'disabled:opacity-75': !row.group && task && complete(row.key) }"
                      :style="{ height: rowHeight + 'px', paddingLeft: 'min(' + (8 + row.depth * 14) + 'px, 25%)' }"
                      :disabled="!!task || !row.group && !complete(row.key)" @click="handleKeyClick(row)">
                      <span class="flex size-3.5 shrink-0 items-center justify-center" aria-hidden="true">
                        <ChevronDown v-if="row.group && row.expanded" />
                        <ChevronRight v-else-if="row.group" />
                        <Check v-else-if="batchMode && complete(row.key) && batchKeys.has(row.key.base64)" />
                      </span>
                      <Folder v-if="row.group" class="text-muted-foreground" aria-hidden="true" />
                      <RedisTypeBadge v-else :kind="row.kind" compact />
                      <code class="min-w-0 flex-1 truncate text-left font-normal text-foreground">{{ row.label }}</code>
                    </Button>
                  </TooltipHint>
                </div>
              </div>
              <p v-if="!keys.length" class="p-2 text-xs text-muted-foreground">{{ scanPending ? '正在扫描匹配的键…' : !scanComplete ? '尚未扫描完成' : '没有匹配的键' }}</p>
            </div>
            <footer class="flex min-h-8 shrink-0 items-center justify-between gap-1 border-t border-border px-2.5 py-1 text-xs text-muted-foreground">
              <TooltipHint :text="scanError">
                <span aria-live="polite">{{ scanPending ? '扫描中 · 已找到 ' + scanCount + ' 个键' : scanInvalidated ? '扫描已中断，请重新扫描' : scanError ? '扫描失败 · 已加载 ' + keys.length + ' 个键' : (scanComplete ? '扫描完成 · ' : '已加载 ') + keys.length + ' 个键' }}</span>
              </TooltipHint>
              <RedisIconButton v-if="scanPending" label="停止加载" :disabled="scanStopRequested" @click="scanStopRequested = true"><Square /></RedisIconButton>
              <RedisIconButton v-else-if="scanInvalidated" label="重新扫描" :disabled="!connected || dbPending" @click="loadKeys(true, scanAllMode, true)"><RefreshCw /></RedisIconButton>
              <RedisIconButton v-else-if="!scanComplete" :label="pattern || kind ? '继续搜索' : '加载全部'" :disabled="!connected || dbPending" @click="loadKeys(false, true)"><Download /></RedisIconButton>
            </footer>
          </section>
          </template>
          <section class="redis-key-detail flex h-full min-h-0 min-w-0 flex-col" aria-label="键详情">
            <header v-show="(!task || entryTask) && !!selected" ref="detailHeader" class="grid shrink-0 gap-2 border-b border-border px-3 py-2.5">
              <div v-if="selected" class="flex min-w-0 items-start gap-1">
                <Input v-if="draft?.renameInput != null" ref="renameInput" v-model="draft.renameInput" aria-label="重命名键"
                  class="min-w-0 flex-1 font-mono" autocomplete="off" :disabled="saving" :aria-invalid="!!editedName?.error"
                  @keydown.enter.prevent="saveDraft()" @keydown.esc.prevent="discardDraft" />
                <TooltipHint v-else :text="keyLabel" side="bottom" align="start">
                  <h3 class="redis-key-title line-clamp-2 min-w-0 flex-1 break-all font-mono font-semibold leading-6">{{ keyLabel }}</h3>
                </TooltipHint>
                <RedisIconButton label="刷新当前键" variant="ghost" :disabled="!connected || detailPending || saving || moving || dbPending || !!task && !entryTask" @click="refreshDetail"><RefreshCw /></RedisIconButton>
                <DropdownMenu align="end" hint="键操作" @close-auto-focus="event => { if (draft) event.preventDefault() }">
                  <template #trigger>
                    <Button variant="ghost" size="icon-lg" aria-label="键操作" :disabled="saving || dbPending"><Ellipsis /></Button>
                  </template>
                  <DropdownMenuItem @select="copyKey"><Copy />复制键名</DropdownMenuItem>
                  <template v-if="editableRedisType.has(detail?.kind)">
                    <DropdownMenuItem :disabled="!editable || !!draft || structuredDirty" @select="openRename"><TextCursorInput />重命名键</DropdownMenuItem>
                    <DropdownMenuItem :disabled="!editable || !!draft || structuredDirty" @select="openTtlEditor"><Timer />修改 TTL</DropdownMenuItem>
                    <DropdownMenuItem variant="destructive" :disabled="!editable || !!draft || structuredDirty" @select="confirmDelete()"><Trash2 />删除键</DropdownMenuItem>
                  </template>
                </DropdownMenu>
                <RedisIconButton label="关闭键详情" variant="ghost" data-close-key :disabled="saving || dbPending || !!task" @click="closeKey"><X /></RedisIconButton>
              </div>
              <div v-if="detail" class="flex min-w-0 flex-wrap items-center justify-between gap-x-3 gap-y-2">
                <div class="flex min-w-0 flex-wrap items-center gap-2 text-xs text-muted-foreground">
                  <RedisTypeBadge :kind="detail.kind" />
                  <div v-if="draft && draft.action !== 'string'" class="flex items-center gap-1.5">
                    <Label :for="'redis-edit-ttl-' + session.id">TTL</Label>
                    <TooltipHint text="单位秒，-1 或留空设为永久">
                      <Input ref="ttlEditor" :id="'redis-edit-ttl-' + session.id" v-model="draft.ttlInput" class="!h-7 !w-20 font-mono" type="text"
                        inputmode="text" placeholder="-1" autocomplete="off" :disabled="saving" :aria-invalid="!!editedTtl?.error"
                        @keydown.enter.prevent="saveDraft()" />
                    </TooltipHint>
                    <span>秒</span>
                  </div>
                  <TooltipHint v-else text="每 5 秒从 Redis 获取剩余存活时间">
                    <Badge variant="outline" class="rounded-md font-mono font-normal">TTL {{ ttlLabel }}</Badge>
                  </TooltipHint>
                  <Badge v-if="detail.value || editableRedisType.has(detail.kind) || detail.kind === 'stream'" variant="outline" class="rounded-md font-mono font-normal">
                    {{ detail.value ? detail.value.length + ' B' : detail.size + ' 项' }}
                  </Badge>
                </div>
                <div v-if="draft && draft.action !== 'string'" class="ml-auto flex flex-wrap items-center justify-end gap-1.5" role="group" aria-label="键修改">
                  <Button size="sm" variant="outline" :disabled="saving" @click="discardDraft">取消</Button>
                  <Button size="sm" :disabled="!dirty || !canWrite || !detailReady || !!draftError" @click="saveDraft()">{{ saving ? '保存中…' : '保存修改' }}</Button>
                </div>
              </div>
              <p v-if="draftError && draft?.action !== 'string'" class="mt-1 text-xs text-destructive" role="alert">{{ draftError }}</p>
            </header>
            <div v-show="!task || entryTask" class="redis-detail-workspace min-h-0 flex-1" :class="{ 'has-entry-pane': !!entryTask }">
            <div ref="detailViewport" class="redis-detail-viewport min-h-0 min-w-0 overflow-auto p-3"
              @scroll.passive="event => { if (event.currentTarget.clientHeight) detailScrollTop = event.currentTarget.scrollTop; }"
              :class="detail?.value && !advancedView && draft?.action !== 'string' ? 'flex flex-col' : ''">
              <p v-if="selectionOutsideFilter" class="mb-2 text-xs text-muted-foreground">当前键不在已加载的筛选结果中。</p>
              <p v-if="selected && detailError" role="alert" class="mb-2 text-xs text-destructive">{{ detailError }}<template v-if="detail"> · 显示上次读取结果，请刷新当前键</template></p>
              <p v-else-if="selected && detail && !detailReady && !detailPending" class="mb-2 text-xs text-muted-foreground">连接已变化，请刷新当前键。</p>
              <div v-if="advancedView && detail && !draft" class="mb-3 flex items-center justify-between gap-2">
                <span class="font-semibold">{{ advancedView === 'bitmap' ? 'Bitmap 解析' : advancedView === 'hyperloglog' ? 'HyperLogLog 解析' : 'Geo 坐标解析' }}</span>
                <Button size="sm" variant="outline" @click="advancedView = ''">返回{{ detail.kind === 'string' ? '值' : '成员' }}</Button>
              </div>
              <RedisStructuredValue v-if="selected && (structuredDraft || detail && structured && !draft && detail.ttlMs !== -2)"
                :key="selected.base64 + ':' + db + ':' + structuredRevision" class="mb-3"
                :selected-key="selected.base64" :kind="structuredDraft ? 'json' : detail.kind" :generation="session.generation" :request="request"
                :optional-view="advancedView" :refresh-token="structuredRefresh"
                v-model:draft="structuredDraft" :save-json="saveJson" :connected="connected" :writable="canWrite && detailReady && !detailPending && detail?.ttlMs !== -2 && !task" />
              <RedisConnectionOverview v-if="!selected" :session="session" :database="db" :databases="databases"
                :report="info.status" :pending="infoPending" :error="info.statusError" :updated-at="info.statusUpdatedAt" />
              <p v-else-if="!detail && !detailError" class="text-xs text-muted-foreground">{{ detailPending ? '正在读取键…' : '选择一个键查看详情。' }}</p>
              <template v-else-if="detail?.value && !advancedView">
                <div v-if="draft?.action === 'string'" ref="stringEditor">
                  <div class="mb-2 flex items-center justify-between gap-2">
                    <span class="font-semibold">编辑值</span>
                    <div class="flex gap-1.5">
                      <Button size="sm" variant="outline" :disabled="saving" @click="discardDraft">取消</Button>
                      <Button size="sm" :disabled="!dirty || !canWrite || !detailReady || !!draftError" @click="saveDraft()">{{ saving ? '保存中…' : '保存值' }}</Button>
                    </div>
                  </div>
                  <RedisStringEditor v-model="draft.stringInput" :result="editedString" :disabled="saving" />
                </div>
                <RedisValueView v-else v-model="valueMode" :value="detail.value" hide-size fill>
                  <template #actions>
                    <RedisAdvancedViewMenu v-model="advancedView" kind="string" :disabled="!detailReady || !connected || !!draft || !!task" />
                    <Button v-if="canEditString" size="sm" :disabled="!editable || !!draft" @click="openStringEditor"><Pencil />编辑值</Button>
                  </template>
                </RedisValueView>
              </template>
              <template v-else-if="detail && editableRedisType.has(detail.kind) && !advancedView">
                <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
                  <span class="font-semibold">{{ detail.kind === 'hash' ? '字段' : detail.kind === 'list' ? '元素' : '成员' }}</span>
                  <div class="flex flex-wrap items-center gap-1.5">
                    <RedisAdvancedViewMenu v-model="advancedView" :kind="detail.kind" :disabled="!detailReady || !connected || !!draft || !!task" />
                    <Button size="sm" :disabled="!entryEditable" @click="showEntry('add')"><Plus />{{ detail.kind === 'hash' ? '新增字段' : detail.kind === 'list' ? '新增元素' : '新增成员' }}</Button>
                  </div>
                </div>
                <form v-if="memberSearchable && !draft" class="mb-2 flex gap-2" @submit.prevent="findMembers">
                  <Input v-model="memberInput" :maxlength="1024" size="sm" aria-label="查找集合成员"
                    :placeholder="detail.kind === 'hash' ? '字段模式，例如 user:*' : '成员模式，例如 user:*'" :disabled="!connected || !!entryTask" />
                  <Button size="sm" variant="outline" type="submit" :disabled="!connected || !!entryTask">查找</Button>
                </form>
                <Table class="redis-members-table">
                  <TableHeader><TableRow>
                    <TableHead v-if="detail.kind === 'hash' || detail.kind === 'list'">{{ detail.kind === 'hash' ? '字段' : '索引' }}</TableHead>
                    <TableHead>{{ detail.kind === 'hash' ? '值' : detail.kind === 'list' ? '元素' : '成员' }}</TableHead>
                    <TableHead v-if="detail.kind === 'zset'">分数</TableHead><TableHead class="redis-member-actions">操作</TableHead>
                  </TableRow></TableHeader>
                  <TableBody>
                    <TableRow v-for="(row, index) in detail.entries" :key="String(entrySignature(row)) + ':' + index" :data-list-index="row.index"
                      :class="{ 'bg-muted/30': index % 2 !== 0, 'cursor-pointer': entryAvailable }" :data-state="entryRow === row ? 'selected' : undefined"
                      :tabindex="entryAvailable ? 0 : undefined" @click="showEntry('view', row)"
                      @keydown.enter.self.prevent="showEntry('view', row)" @keydown.space.self.prevent="showEntry('view', row)">
                      <TableCell v-if="detail.kind === 'hash'" class="max-w-40">
                        <code class="block truncate">{{ byteLabel(row.field) }}</code>
                      </TableCell>
                      <TableCell v-else-if="detail.kind === 'list'">{{ row.index }}</TableCell>
                      <TableCell class="max-w-48"><code class="block truncate">{{ byteLabel(row.value) }}</code></TableCell>
                      <TableCell v-if="detail.kind === 'zset'">{{ row.score }}</TableCell>
                      <TableCell class="redis-member-actions" @click.stop>
                        <DropdownMenu align="end" hint="成员操作" @close-auto-focus="event => { if (task) event.preventDefault() }">
                          <template #trigger>
                            <Button variant="ghost" size="icon-sm" data-member-menu aria-label="成员操作" :disabled="!entryAvailable"><Ellipsis /></Button>
                          </template>
                          <DropdownMenuItem :disabled="!entryAvailable" @select="showEntry('view', row)"><Eye />查看{{ detail.kind === 'hash' ? '字段' : '成员' }}</DropdownMenuItem>
                          <DropdownMenuItem :disabled="!canChangeEntry(row, true)" @select="showEntry('update', row)"><Pencil />编辑{{ detail.kind === 'hash' ? '字段' : '成员' }}</DropdownMenuItem>
                          <template v-if="detail.kind === 'list'">
                            <DropdownMenuItem :disabled="!canMoveEntry(row, -1)" @select="moveEntry(row, -1)"><ArrowUp />上移一位</DropdownMenuItem>
                            <DropdownMenuItem :disabled="!canMoveEntry(row, 1)" @select="moveEntry(row, 1)"><ArrowDown />下移一位</DropdownMenuItem>
                          </template>
                          <DropdownMenuItem variant="destructive" :disabled="!canChangeEntry(row)" @select="confirmDelete(row)"><Trash2 />删除{{ detail.kind === 'hash' ? '字段' : '成员' }}</DropdownMenuItem>
                        </DropdownMenu>
                      </TableCell>
                    </TableRow>
                  </TableBody>
                </Table>
                <p v-if="memberPattern && !detail.entries.length && detail.nextCursor === '0'" class="py-2 text-xs text-muted-foreground">未找到匹配成员。</p>
                <RedisIconButton v-if="detail.nextCursor !== '0' && detail.entries.length < displayLimit" :label="memberPattern ? '继续查找成员' : '加载更多成员'"
                  :disabled="detailPending || !detailReady || !!task" @click="loadDetail(false)"><Download /></RedisIconButton>
              </template>
              <p v-else-if="detail && !structured" class="text-xs text-muted-foreground">当前键类型为 {{ detail.kind }}，可查看类型和 TTL。</p>
            </div>
            <aside v-if="entryTask" ref="entryPane" class="redis-entry-pane min-h-0 min-w-0 overflow-auto border-l border-border bg-background p-3"
              aria-label="成员操作区" @keydown.esc.stop="!saving && closeTask()">
              <header class="mb-3 flex items-center justify-between gap-2">
                <h3 class="font-semibold">{{ entryTask.title }}</h3>
                <RedisIconButton label="关闭操作区" data-entry-close :disabled="saving" @click="closeTask()"><X /></RedisIconButton>
              </header>
              <div v-if="entryTask.action === 'view'" :key="entrySignature(entryTask.row, entryTask.kind)" class="grid gap-3">
                <RedisValueView v-if="entryTask.kind === 'hash'" :value="entryTask.row.field" label="字段" />
                <p v-else-if="entryTask.kind === 'list'" class="text-muted-foreground">索引 {{ entryTask.row.index }}</p>
                <p v-else-if="entryTask.kind === 'zset'" class="text-muted-foreground">分数 {{ entryTask.row.score }}</p>
                <RedisValueView :value="entryTask.row.value" :label="entryTask.kind === 'hash' ? '值' : '成员'" />
              </div>
              <template v-else>
                <p v-if="entryTask.generation !== session.generation" class="mb-2 text-xs text-destructive" role="status">连接已变化，请关闭此操作并重新打开成员。</p>
                <RedisEntryEditor :entry="entryTask" :busy="saving" :save-disabled="entrySubmitDisabled"
                  @update-field="updateEntryField" @save="submitEntryTask" @cancel="closeTask()" />
              </template>
            </aside>
            </div>
            <section v-if="task && !entryTask" ref="taskRef" class="flex min-h-0 flex-1 flex-col" :aria-label="task.title">
              <header v-if="task.type === 'create'" class="flex shrink-0 items-start justify-between gap-2 border-b border-border px-3 py-2.5">
                <div class="min-w-0">
                  <h3 class="font-semibold">新建键</h3>
                  <p class="mt-1 break-all text-xs text-muted-foreground">{{ targetLabel }}</p>
                </div>
                <RedisIconButton label="关闭新建键" variant="ghost" :disabled="saving" @click="closeTask()"><X /></RedisIconButton>
              </header>
              <header v-else class="shrink-0 border-b border-border px-3 py-2.5">
                <h3 class="font-semibold">{{ task.title }}</h3>
                <p class="mt-1 break-all text-xs text-muted-foreground">
                  {{ targetLabel }}<template v-if="task.keyLabel && task.type === 'unsaved'"> · <code>{{ task.keyLabel }}</code></template>
                </p>
                <div class="flex shrink-0 flex-wrap items-center gap-2 mt-3">
                  <template v-if="task.type === 'verify'">
                    <RedisIconButton label="返回" data-initial-focus @click="finishVerification()"><ArrowLeft /></RedisIconButton>
                    <RedisIconButton label="重新读取" :disabled="task.pending || !connected" @click="readVerification"><RefreshCw /></RedisIconButton>
                    <RedisIconButton label="已核实，恢复写入" variant="default" :disabled="!verificationReady" @click="finishVerification(true)"><Check /></RedisIconButton>
                  </template>
                  <template v-else>
                    <RedisIconButton label="取消" data-initial-focus :disabled="saving" @click="resolveGuard(false)"><X /></RedisIconButton>
                    <template v-if="task.type === 'unsaved'">
                      <RedisIconButton label="放弃修改" variant="destructive" :disabled="saving" @click="discardDraft(); resolveGuard(true)"><Trash2 /></RedisIconButton>
                      <RedisIconButton label="保存并继续" variant="default" :disabled="saving || !connected || writeBlocked || !!draftError" @click="saveAndContinue"><Check /></RedisIconButton>
                    </template>
                  </template>
                </div>
              </header>
              <RedisCreateKeyForm v-if="task.type === 'create'" v-model="task.createDraft" :id="'redis-create-' + session.id"
                :writable="canWrite" :busy="saving" :stale="task.db !== db || task.generation !== session.generation"
                @submit="submitCreate" @cancel="closeTask()" />
              <div v-else class="min-h-0 flex-1 overflow-auto">
                <div class="p-3">
                  <div class="grid max-w-xl gap-3">
                    <template v-if="task.type === 'verify'">
                      <p v-if="task.pending" class="text-xs text-muted-foreground">正在重新读取目标键…</p>
                      <p v-else-if="task.rows && task.generation !== session.generation" class="text-xs text-destructive">连接已变化，请重新读取目标键。</p>
                      <div v-for="row in task.generation === session.generation ? task.rows ?? [] : []" :key="row.key" class="grid gap-2 rounded-md border border-border p-3">
                        <p class="break-all font-mono text-xs">{{ row.label }}</p>
                        <p v-if="row.error" class="text-xs text-destructive">{{ row.error }}</p>
                        <template v-else>
                          <p v-if="row.expectedMissing" class="text-xs text-muted-foreground">目标状态：键不存在</p>
                          <p v-if="row.ttlMs != null" class="text-xs text-muted-foreground">
                            本次设置：{{ row.ttlMs === 0 ? '永久' : row.ttlMs / 1000 + ' 秒 TTL' }}
                          </p>
                          <p v-if="row.detail.kind === 'none'" class="text-xs text-muted-foreground">当前键不存在</p>
                          <p v-else class="flex flex-wrap items-center gap-2 text-muted-foreground">
                            <RedisTypeBadge :kind="row.detail.kind" />TTL {{ row.detail.ttlMs === -1 ? '永久' : Math.ceil(row.detail.ttlMs / 1000) + ' 秒' }}
                          </p>
                          <RedisValueView v-if="row.expectedValue != null" :value="verificationBytes(row.expectedValue)" label="目标值" />
                          <RedisValueView v-if="row.detail.value" :value="row.detail.value" label="当前值" />
                          <div v-for="check in row.inspections" :key="check.view + check.argument" class="grid gap-1 border-t border-border pt-2">
                            <p class="break-all font-mono text-xs">{{ inspectionLabel(check) }}</p>
                            <p v-if="check.expected === null" class="text-xs text-muted-foreground">目标状态：不存在</p>
                            <RedisValueView v-else-if="check.expected !== undefined" :value="verificationBytes(check.expected)" label="目标值" />
                            <p v-if="check.score != null || check.actualScore" class="text-xs text-muted-foreground">
                              分数 {{ check.score ?? '—' }} → {{ check.actualScore || '—' }}
                            </p>
                            <RedisValueView v-if="check.value" :value="check.value" label="当前值" />
                            <p v-else class="text-xs text-muted-foreground">当前不存在</p>
                          </div>
                        </template>
                      </div>
                    </template>
                    <template v-else-if="task.type === 'unsaved'">
                      <p class="text-xs">继续前，可以保存或放弃当前键的修改。</p>
                      <p v-if="draftError" class="text-xs text-destructive">{{ draftError }}</p>
                    </template>
                  </div>
                </div>
              </div>
            </section>
          </section>
        </RedisSplitPane>
      </TabsContent>
      <TabsContent value="console" class="min-h-0 flex-1">
        <RedisConsole ref="consoleView" :state="currentConsole" :connected="connected" :command-help="consoleHelp"
          @update-command="text => { currentConsole.command = text; }" @execute="runCommand" />
      </TabsContent>
      <TabsContent value="status" class="min-h-0 flex-1 overflow-hidden p-3">
        <div class="flex h-full min-h-0 flex-col gap-2">
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            <code class="font-semibold">INFO</code>
            <SettingsSelect item-class="text-sm" v-model="infoCategory" :options="infoCategories" aria-label="INFO 类别筛选" class="!w-44" :disabled="!infoSections.length" />
            <span v-if="cluster" class="text-xs text-muted-foreground">单个集群节点</span>
            <span v-else-if="primaryLabel" class="text-xs text-muted-foreground">主节点 {{ primaryLabel }}</span>
            <Button class="ml-auto" size="sm" variant="outline" :disabled="!connected || infoPending" @click="loadInfo()">
              <RefreshCw />{{ infoPending ? '刷新中…' : '刷新' }}
            </Button>
            <Button size="sm" variant="ghost" :disabled="!info.status" @click="copyInfo"><Copy />复制输出</Button>
          </div>
          <p v-if="info.status?.includes('# DuskTerm: INFO 输出已截断')" role="status" class="text-xs text-muted-foreground">INFO 输出超出预览上限，当前仅显示部分信息。</p>
          <div v-if="infoSections.length" class="min-h-0 min-w-0 flex-1 overflow-auto rounded-lg border border-border">
            <Table class="redis-info-table table-fixed">
              <TableCaption class="sr-only">Redis INFO 状态信息</TableCaption>
              <TableHeader class="sticky top-0 z-10 bg-background"><TableRow>
                <TableHead class="w-[45%]">名称</TableHead><TableHead>值</TableHead>
              </TableRow></TableHeader>
              <TableBody v-for="section in visibleInfoSections" :key="section.name">
                <TableRow class="redis-info-category bg-muted/40"><TableCell :colspan="2" class="font-semibold">{{ section.name }}</TableCell></TableRow>
                <TableRow v-for="(row, index) in section.rows" :key="row.name + ':' + index">
                  <TableCell class="!whitespace-normal break-all font-mono">{{ row.name }}</TableCell>
                  <TableCell class="!whitespace-normal break-all font-mono">{{ row.value || '（空值）' }}</TableCell>
                </TableRow>
              </TableBody>
            </Table>
          </div>
          <p v-else role="status" class="text-xs text-muted-foreground">{{ infoPending ? '正在读取 INFO…' : '暂无 INFO 输出' }}</p>
        </div>
      </TabsContent>
      <TabsContent value="topology" class="min-h-0 flex-1 overflow-hidden p-3">
        <div class="flex h-full min-h-0 flex-col gap-2">
        <div class="mb-2 flex flex-wrap items-center gap-2">
          <div class="mr-auto flex flex-wrap items-center gap-2">
            <span class="text-xs font-semibold">{{ redisModeLabels[mode] }}</span>
            <span v-if="topologyRows.length" class="text-xs text-muted-foreground">{{ topologyRows.length }} 个节点</span>
            <span v-if="info.topologyUpdatedAt" class="text-xs text-muted-foreground">查询于 {{ new Date(info.topologyUpdatedAt).toLocaleTimeString('zh-CN', { hour12: false }) }}</span>
          </div>
          <Button size="sm" variant="outline" :disabled="!connected || infoPending" @click="loadInfo()">
            <RefreshCw />{{ infoPending ? '刷新中…' : '刷新' }}
          </Button>
        </div>
        <p v-if="topologyError" role="status" class="mb-2 break-words text-xs text-destructive">
          拓扑读取失败 · {{ topologyError }}<template v-if="info.topology"> · 显示上次结果</template>
        </p>
        <p v-else-if="!connected && info.topology" class="mb-2 text-xs text-muted-foreground">连接已断开，显示上次查询结果。</p>
        <p v-if="info.sentinels?.error" role="status" class="mb-2 break-words text-xs text-[var(--app-risk-warning)]">
          哨兵节点读取失败 · {{ info.sentinels.error }}<template v-if="info.sentinels.nodes"> · 显示上次发现结果</template>
        </p>
        <p v-if="!cluster && info.topology?.includes('# DuskTerm: INFO 输出已截断')" class="mb-2 text-xs text-muted-foreground">
          复制信息超出预览上限，部分副本可能未列出。
        </p>
        <RedisTopologyGraph v-if="topologyRows.length" :rows="topologyRows" />
        <p v-else-if="!topologyError" role="status" class="text-xs text-muted-foreground">
          {{ infoPending ? '正在读取拓扑…' : connected ? '暂无拓扑节点' : '连接后可查看拓扑' }}
        </p>
        </div>
      </TabsContent>
    </Tabs>
    <AlertDialog v-if="active && page === 'console'" :open="!!consoleConfirmation" @update:open="open => { if (!open) consoleConfirmation = null; }">
      <AlertDialogContent @close-auto-focus.prevent="consoleView?.focusCommand()">
        <AlertDialogHeader>
          <AlertDialogTitle>执行 Redis 写命令</AlertDialogTitle>
          <AlertDialogDescription>将在 {{ session.name }}（{{ primaryLabel || formatRedisEndpoint(session.config) }}）的 DB {{ consoleConfirmation?.database }} 执行以下命令。</AlertDialogDescription>
        </AlertDialogHeader>
        <code class="max-h-40 overflow-auto whitespace-pre-wrap break-all rounded-md bg-muted p-3 text-xs">{{ consoleConfirmation?.command }}</code>
        <p v-if="consoleConfirmation?.args[0]?.toUpperCase() === 'SET'" class="text-xs text-muted-foreground">SET 会覆盖同名字符串及原有的过期时间。</p>
        <AlertDialogFooter>
          <AlertDialogCancel>取消</AlertDialogCancel>
          <Button variant="destructive" :disabled="!canWrite" @click="confirmConsoleWrite">确认执行</Button>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
    <RedisBatchDialog v-if="batchDialog" :targets="batchDialog.targets"
      :destination="session.name + ' · DB ' + batchDialog.database" :execute="executeBatch"
      :disabled="!canWrite || batchDialog.database !== db || batchDialog.generation !== session.generation"
      @close="batchDialog = null" />
  </section>
</template>

<style scoped>
.redis-panel {
  --redis-body-size: var(--app-font-body-size);
  container-type: inline-size;
  font-size: var(--redis-body-size);
}
.redis-panel :deep([data-slot="button"]),
.redis-panel :deep([data-slot="input"]),
.redis-panel :deep([data-slot="textarea"]),
.redis-panel :deep([data-slot="label"]),
.redis-panel :deep([data-slot="tabs-trigger"]),
.redis-panel :deep([data-slot="select-trigger"]),
.redis-panel :deep(:is(button, input)[data-slot="tooltip-trigger"]),
.redis-panel :deep([data-slot="table"]) { font-size: var(--redis-body-size); line-height: var(--app-line-height-ui); }
.redis-key-title,
.redis-data-page :deep(.text-xs) { font-size: var(--redis-body-size); }
.redis-data-page :deep(.redis-type-filter) {
  --redis-body-size: 12px;
  width: calc(4em + 42px);
  flex: none;
  font-size: var(--redis-body-size);
}
.redis-data-page :deep(.redis-type-filter .redis-type-badge) { padding-inline: 0.15em; }
.redis-key-detail { container: redis-key-detail / inline-size; }
.redis-detail-workspace {
  position: relative;
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr);
}
.redis-detail-workspace.has-entry-pane { grid-template-columns: minmax(0, 1fr) clamp(270px, 36%, 360px); }
.redis-detail-viewport { scrollbar-gutter: stable; }
.redis-panel :deep([data-redis-group][aria-expanded="true"]:not(:hover)) { background: transparent; }
.redis-data-page :deep(.redis-members-table [data-slot="table-row"]) { border-bottom-width: 0; }
.redis-data-page :deep(.redis-members-table [data-slot="table-cell"]) { padding-block: 0.25rem; }
.redis-member-actions { width: 1%; white-space: nowrap; text-align: right; }
.redis-panel :deep(.redis-info-table thead tr),
.redis-panel :deep(.redis-info-table tbody tr) { border-bottom: 0; }
.redis-panel :deep(.redis-info-table tbody tr.redis-info-category) { border-bottom: 1px solid hsl(var(--border)); }
@container redis-key-detail (max-width: 660px) {
  .redis-detail-workspace.has-entry-pane { grid-template-columns: minmax(0, 1fr); }
  .redis-detail-workspace.has-entry-pane .redis-detail-viewport { visibility: hidden; }
  .redis-entry-pane { position: absolute; inset: 0; z-index: 1; border-left: 0; }
}
@container (max-width: 420px) {
  .redis-toolbar { gap: 0.25rem; padding-left: 0.25rem; }
  .redis-db-select { width: 5rem !important; }
  .redis-toolbar { flex-wrap: wrap; }
}
</style>
