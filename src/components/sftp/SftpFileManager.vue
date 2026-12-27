<script setup>
import Button from '@/components/ui/button/Button.vue';
import Checkbox from '@/components/ui/checkbox/Checkbox.vue';
import ContextMenu from '@/components/ui/context-menu/ContextMenu.vue';
import ContextMenuContent from '@/components/ui/context-menu/ContextMenuContent.vue';
import ContextMenuItem from '@/components/ui/context-menu/ContextMenuItem.vue';
import ContextMenuSeparator from '@/components/ui/context-menu/ContextMenuSeparator.vue';
import ContextMenuTrigger from '@/components/ui/context-menu/ContextMenuTrigger.vue';
import Dialog from '@/components/ui/dialog/Dialog.vue';
import DialogContent from '@/components/ui/dialog/DialogContent.vue';
import DialogHeader from '@/components/ui/dialog/DialogHeader.vue';
import DialogTitle from '@/components/ui/dialog/DialogTitle.vue';
import Input from '@/components/ui/input/Input.vue';
import LoadingSpinner from '@/components/ui/loading-spinner/LoadingSpinner.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import { createTooltipInteraction, TOOLTIP_DELAY, tooltipInteractionKey } from '@/components/ui/tooltip/tooltipInteraction';
import { confirm } from '@/composables/useConfirm';
import { toast } from '@/composables/useToast';
import {
  ArrowLeft,
  Download,
  LocateFixed,
  RefreshCw,
  RotateCcw,
  Save as SaveIcon,
  SlidersHorizontal,
  Upload,
  X
} from '@lucide/vue';
import { open, save } from '@tauri-apps/plugin-dialog';
import { computed, inject, nextTick, onMounted, onUnmounted, reactive, ref, watch } from 'vue';
import { useFileSelection } from '@/composables/useFileSelection';
import { useSftpNativeDrop } from '@/composables/useSftpNativeDrop';
import { useSftpDirectory } from '@/composables/useSftpDirectory';
import { useVirtualList } from '@/composables/useVirtualList';
import { transferFileDialogOpen, withTransferFileDialog } from '@/composables/useTransferFileDialog';
import { useSftpTransfersStore } from '@/stores/sftpTransfers';
import { useSshStore } from '@/stores/ssh';
import { formatLocalTime, formatPermissions, formatSize, joinRemotePath } from '@/types/sftp';
import { invokeCommand } from '@/utils/ipc';
import { normalizeAbsoluteSftpPath, resolveSftpPath } from '@/utils/sftpPath';
import { classifyLocalUploadEntries, normalizeLocalUploadPaths } from '@/utils/sftpUpload';
import { enqueueSftpTransfer } from '@/utils/sftpTransferQueue';
import { pendingSftpReconnect, reconnectSftpOnce, waitForSftpReady } from '@/utils/sftpReconnect';
import {
  getNativeFileDragCapabilities,
  startNativeSftpFileDrag
} from '@/utils/nativeFileDrag';
import CodeEditor from './CodeEditor.vue';
import { runEditorRequest, usePlainEditor } from '@/utils/sftpEditor';
import EditorStatusBar from './EditorStatusBar.vue';
import FileIcon from '@/components/common/FileIcon.vue';
import IconButton from '@/components/common/IconButton.vue';

const props = defineProps({
  sessionId: String,
  followSessionId: String,
  visible: Boolean
});
const emit = defineEmits(['close']);

const sshStore = useSshStore();
const transferStore = useSftpTransfersStore();
const activeSession = computed(() => sshStore.getSession(props.sessionId));
const followedTerminalSession = computed(() => sshStore.getSession(props.followSessionId || props.sessionId));
const activeSessionStatus = computed(() => activeSession.value?.status || 'disconnected');
const currentPath = ref('/');
const connected = ref(false);
const initializing = ref(false);
const netError = ref('');
const followTerminalPath = ref(false);
const lastObservedTerminalCwd = ref('');
const showColumnSettings = ref(false);
const COLUMN_VISIBILITY_KEY = 'duskterm-sftp-columns-v1';
const loadColumnVisibility = () => {
  try {
    return {
      size: false,
      modified: false,
      permissions: false,
      ownerGroup: false,
      ...(JSON.parse(localStorage.getItem(COLUMN_VISIBILITY_KEY) || '{}')),
    };
  } catch {
    return { size: false, modified: false, permissions: false, ownerGroup: false };
  }
};
const visibleColumns = reactive(loadColumnVisibility());
watch(visibleColumns, (value) => {
  localStorage.setItem(COLUMN_VISIBILITY_KEY, JSON.stringify(value));
}, { deep: true });
const FILE_NAME_MIN_WIDTH = 170;
const OPTIONAL_COLUMN_WIDTHS = Object.freeze({
  size: 76,
  modified: 176,
  permissions: 92,
  ownerGroup: 104,
});
const renderedColumns = computed((previous) => {
  let remaining = Math.max(0, containerWidth.value - FILE_NAME_MIN_WIDTH);
  const result = { size: false, modified: false, permissions: false, ownerGroup: false };
  for (const key of ['size', 'modified', 'permissions', 'ownerGroup']) {
    if (!visibleColumns[key] || remaining < OPTIONAL_COLUMN_WIDTHS[key]) continue;
    result[key] = true;
    remaining -= OPTIONAL_COLUMN_WIDTHS[key];
  }
  return previous && Object.keys(result).every((key) => result[key] === previous[key]) ? previous : result;
});
const fileListColumns = computed(() => [
  'minmax(0, 1fr)',
  renderedColumns.value.size ? `${OPTIONAL_COLUMN_WIDTHS.size}px` : '',
  renderedColumns.value.modified ? `minmax(${OPTIONAL_COLUMN_WIDTHS.modified}px, 0.35fr)` : '',
  renderedColumns.value.permissions ? `${OPTIONAL_COLUMN_WIDTHS.permissions}px` : '',
  renderedColumns.value.ownerGroup ? `${OPTIONAL_COLUMN_WIDTHS.ownerGroup}px` : '',
].filter(Boolean).join(' '));

const bodyScrollRef = ref(null);
const viewportRef = ref(null);
const fileManagerRef = ref(null);
const nativeDragCapabilities = ref(null);

// Container width drives responsive optional-column visibility.
const containerWidth = ref(800);
let columnLayoutObserver = null;
let columnLayoutFrame = null;
let _pendingContainerWidth = 800;

const directory = useSftpDirectory({
  sessionIdRef: computed(() => props.sessionId),
  pathRef: currentPath
});

const draftFolderVisible = ref(false);
const draftFolderName = ref('');
const draftFolderSubmitting = ref(false);
const draftFolderInputRef = ref(null);
const draftFolderRecord = computed(() => (
  draftFolderVisible.value
    ? {
      name: draftFolderName.value,
      is_dir: true,
      modified: 0,
      size: 0,
      permissions: 0,
      owner: '',
      group: '',
      __draftFolder: true,
    }
    : null
));

const listItems = computed(() => {
  const rows = [];
  if (currentPath.value !== '/') {
    rows.push({ name: '..', is_dir: true, __parent: true });
  }
  if (draftFolderRecord.value) {
    rows.push(draftFolderRecord.value);
  }
  return rows.concat(directory.items.value);
});

const selection = useFileSelection(listItems);

const navigatingDir = ref(false);
const reconnectingSftp = ref(false);
let sftpUploadPreparationQueue = Promise.resolve();
const preparingUploads = ref(0);
let disposed = false;

const editorVisible = ref(false);
const editorLoading = ref(false);
const editorReadonly = ref(false);
const editorSaving = ref(false);
const editorRef = ref(null);
const editorStatusRef = ref(null);
const editorDirty = ref(false);
const editorOpenRequestId = ref(0);
let pendingEditorRead = null;
const editorFilePath = ref('');
const editorLanguage = ref('plaintext');
const editorContent = ref('');
const editorOriginalContent = ref('');
const editorReadFallback = ref(false);
const editorCasToken = ref('');
const editorEncoding = ref('utf-8');
const editorLineEnding = ref('lf');
const INLINE_EDITOR_MAX_BYTES = 8 * 1024 * 1024;
const editorMeta = reactive({
  size: 0,
  modified: 0,
  permissions: 0,
  owner: '-',
  group: '-'
});
const editorCloseConfirmVisible = ref(false);

const listVirtual = useVirtualList({
  items: listItems,
  rowHeight: 32,
  overscan: 10
});

const visibleRows = computed(() => listVirtual.visibleItems.value.map((item, idx) => ({
  item,
  index: listVirtual.startIndex.value + idx
})));
const ctxRecord = ref(null);
const focusedFileIndex = ref(-1);

function handleFileListKeydown(event) {
  if (event.isComposing || event.target !== event.currentTarget || !connected.value) return;
  const items = listItems.value;
  if (!items.length) return;
  let index = Math.min(items.length - 1, focusedFileIndex.value);
  if (event.key === 'ArrowDown') index = Math.min(items.length - 1, index + 1);
  else if (event.key === 'ArrowUp') index = Math.max(0, index - 1);
  else if (event.key === 'Home') index = 0;
  else if (event.key === 'End') index = items.length - 1;
  else if (event.key === 'Enter' && index >= 0) {
    event.preventDefault();
    void handleRowDoubleClick(items[index]);
    return;
  } else if (event.key === 'Backspace') {
    event.preventDefault();
    void goUp();
    return;
  } else return;
  event.preventDefault();
  event.stopPropagation();
  focusedFileIndex.value = index;
  if (!items[index].__parent && !items[index].__draftFolder) selection.handleRowSelect(items[index], index, event);
  const viewport = bodyScrollRef.value;
  if (viewport) {
    const top = index * listVirtual.rowHeight;
    if (top < viewport.scrollTop) syncListScrollTop(top);
    else if (top + listVirtual.rowHeight > viewport.scrollTop + viewport.clientHeight) syncListScrollTop(top + listVirtual.rowHeight - viewport.clientHeight);
  }
}

function prepareContextMenu(event) {
  const row = event.target instanceof Element
    ? event.target.closest('[data-sftp-context-index]')
    : null;
  const indexText = row?.getAttribute('data-sftp-context-index');
  const index = indexText == null ? -1 : Number(indexText);
  const record = Number.isInteger(index) && index >= 0 ? listItems.value[index] : null;
  ctxRecord.value = record || null;
  if (!record) {
    event.preventDefault();
    return;
  }
  hideRowTooltip();
  if (!record.__parent && !record.__draftFolder && !selection.isSelected(record)) {
    selection.selectSingle(record, index);
  }
}

const selectedRecords = computed(() => selection.selectedList.value.filter(item => !item.__parent));
const rowTooltipRef = ref(null);
const rowTooltipNameRef = ref(null);
const rowTooltipMetaRef = ref(null);
const rowHoverContentCache = new WeakMap();
const tooltipInteraction = inject(tooltipInteractionKey, null) || createTooltipInteraction();
let rowTooltipTimer = null;
let rowTooltipAnchor = null;
let rowTooltipObserver = null;

function rowHoverContent(item) {
  if (!item) return { name: '', meta: '' };
  const name = item.__parent ? '..' : item.name;
  if (item.__parent || item.__draftFolder) return { name, meta: '' };
  const columns = renderedColumns.value;
  const columnMask = [
    columns.size,
    columns.modified,
    columns.permissions,
    columns.ownerGroup,
  ].map(Number).join('');
  const signature = [
    item.name,
    item.is_dir,
    item.size,
    item.modified,
    item.permissions,
    item.owner,
    item.group,
    columnMask,
  ].join('\u0000');
  const cached = rowHoverContentCache.get(item);
  if (cached?.signature === signature) return cached;
  const meta = [
    columns.size ? '' : (item.is_dir ? '目录' : formatEntrySize(item)),
    columns.modified ? '' : localTime(item),
    columns.permissions ? '' : permissionText(item),
    columns.ownerGroup ? '' : `${item.owner || '-'}/${item.group || '-'}`,
  ].filter(Boolean).join(' · ');
  const content = { name, meta, signature };
  rowHoverContentCache.set(item, content);
  return content;
}

function hideRowTooltip() {
  clearTimeout(rowTooltipTimer);
  rowTooltipTimer = null;
  rowTooltipObserver?.disconnect();
  rowTooltipObserver = null;
  rowTooltipAnchor = null;
  tooltipInteraction.release(hideRowTooltip);
  const tooltip = rowTooltipRef.value;
  if (!tooltip) return;
  tooltip.classList.remove('is-visible');
  tooltip.setAttribute('aria-hidden', 'true');
}

function showRowTooltip(event, item) {
  hideRowTooltip();
  if (event.pointerType === 'touch' || item?.__draftFolder) return;
  const anchor = event.currentTarget;
  tooltipInteraction.claim(hideRowTooltip);
  rowTooltipAnchor = anchor;
  rowTooltipTimer = setTimeout(() => {
    rowTooltipTimer = null;
    if (!tooltipInteraction.owns(hideRowTooltip) || !props.visible
      || anchor !== rowTooltipAnchor || !anchor.isConnected || !anchor.matches(':hover')) {
      hideRowTooltip();
      return;
    }
    renderRowTooltip(anchor, item);
  }, TOOLTIP_DELAY);
  if (typeof IntersectionObserver !== 'undefined') {
    rowTooltipObserver = new IntersectionObserver(([entry]) => {
      if (entry?.target === rowTooltipAnchor && !entry.isIntersecting) hideRowTooltip();
    });
    rowTooltipObserver.observe(anchor);
  }
}

function renderRowTooltip(anchorElement, item) {
  const tooltip = rowTooltipRef.value;
  const nameElement = rowTooltipNameRef.value;
  const metaElement = rowTooltipMetaRef.value;
  if (!tooltip || !nameElement || !metaElement || item?.__draftFolder) {
    hideRowTooltip();
    return;
  }
  const content = rowHoverContent(item);
  if (!content.name) {
    hideRowTooltip();
    return;
  }

  nameElement.textContent = content.name;
  metaElement.textContent = content.meta;
  metaElement.hidden = !content.meta;
  tooltip.classList.add('is-visible');
  tooltip.setAttribute('aria-hidden', 'false');

  const anchor = anchorElement.getBoundingClientRect();
  const tooltipRect = tooltip.getBoundingClientRect();
  const viewportMargin = 8;
  const gap = 5;
  const maxLeft = Math.max(viewportMargin, window.innerWidth - tooltipRect.width - viewportMargin);
  let left = Math.min(Math.max(anchor.left + 20, viewportMargin), maxLeft);
  let top = anchor.bottom + gap;
  if (top + tooltipRect.height > window.innerHeight - viewportMargin) {
    top = anchor.top - tooltipRect.height - gap;
  }
  left = Math.round(left);
  top = Math.round(Math.max(viewportMargin, top));
  tooltip.style.transform = `translate3d(${left}px, ${top}px, 0)`;
}

watch([() => props.sessionId, currentPath, listItems], hideRowTooltip);

function handleBodyScroll(event) {
  hideRowTooltip();
  listVirtual.onScroll(event);
  cachePanelScrollState();
}

function handleRowPointerDown(event, item) {
  hideRowTooltip();
  onFilePointerDown(event, item);
}
const panelStateCache = new Map();
const defaultDirectoryCache = new Map();
let sessionSyncGeneration = 0;

const nativeDropEnabled = computed(() => (
  props.visible
  && !!props.sessionId
  && connected.value
  && activeSessionStatus.value === 'connected'
));

const {
  active: nativeDropActive,
  targetPath: nativeDropTargetPath,
  pathCount: nativeDropPathCount
} = useSftpNativeDrop({
  enabled: nativeDropEnabled,
  resolveTarget: resolveNativeDropTarget,
  onDrop: handleNativeFileDrop,
  onError: (error) => console.warn('[SFTP] native file drop unavailable:', error)
});

function isCurrentSessionSync(sessionId, generation) {
  return !disposed && props.sessionId === sessionId && sessionSyncGeneration === generation;
}

function scheduleColumnLayout(width) {
  if (!props.visible) return;
  const nextWidth = Math.round(Number(width) || 0);
  if (nextWidth <= 0) return;
  _pendingContainerWidth = nextWidth;
  if (columnLayoutFrame) return;
  columnLayoutFrame = requestAnimationFrame(() => {
    columnLayoutFrame = null;
    if (containerWidth.value !== _pendingContainerWidth) {
      containerWidth.value = _pendingContainerWidth;
    }
  });
}
const confirmOverwrite = async (remotePath) => {
  try {
    await confirm({
      title: '文件已存在',
      content: `目标文件已存在，是否覆盖？\n${remotePath}`,
      okText: '覆盖',
      cancelText: '取消',
    });
    return true;
  } catch {
    return false;
  }
};

const createTransferTask = (sessionId, direction, fileName, localPath, remotePath) => (
  transferStore.createTask({ sessionId, direction, fileName, localPath, remotePath })
);

const createUploadTask = (sessionId, file, remotePath) => {
  const fileName = file.name || file.path.split(/[/\\]/).pop() || 'unknown';
  const task = createTransferTask(sessionId, 'upload', fileName, file.path, remotePath);
  task.total = Number(file.size || 0);
  return task;
};

const createDownloadTask = (sessionId, remotePath, localPath, fileName) => (
  createTransferTask(sessionId, 'download', fileName, localPath, remotePath)
);

const markUploadTaskFailed = (task, err) => {
  task.status = 'failed';
  task.error = String(err || '上传失败');
  task.rate = 0;
  task.etaSeconds = null;
  task.telemetrySamples = [];
};

const markTransferTaskFailed = (task, err, fallback) => {
  task.status = 'failed';
  task.error = String(err || fallback);
  task.rate = 0;
  task.etaSeconds = null;
  task.telemetrySamples = [];
};

const markTransferTaskCancelled = (task) => {
  transferStore.applyProgress({
    sessionId: task.sessionId, id: task.id, status: 'cancelled',
    current: task.current, total: task.total,
  });
  task.error = '已取消';
  task.rate = 0;
  task.etaSeconds = null;
  task.telemetrySamples = [];
};

const isCancelledTransfer = (task, error) => (
  !/\[(RECOVERY_FAILED|VERIFY_FAILED)\]/.test(String(error || '')) && (
    task.status === 'cancelling'
    || task.status === 'cancelled'
    || /cancel|取消/i.test(String(error || ''))
  )
);

const summarizeTransferTasks = (tasks) => ({
  success: tasks.filter((task) => task.status === 'success').length,
  cancelled: tasks.filter((task) => task.status === 'cancelled').length,
  skipped: tasks.filter((task) => task.status === 'skipped').length,
  failed: tasks.filter((task) => task.status === 'failed').length
});

const notifyTransferSummary = (action, tasks) => {
  const summary = summarizeTransferTasks(tasks);
  const details = [`成功 ${summary.success}`];
  if (summary.cancelled) details.push(`取消 ${summary.cancelled}`);
  if (summary.skipped) details.push(`跳过 ${summary.skipped}`);
  if (summary.failed) details.push(`失败 ${summary.failed}`);
  if (summary.failed > 0) {
    toast.warning(`${action}完成：${details.join('，')}`);
  } else if (summary.cancelled > 0 || summary.skipped > 0) {
    toast.info(`${action}完成：${details.join('，')}`);
  } else {
    toast.success(`${action}完成：${summary.success} 个文件`);
  }
};

const beginTransferTask = (task) => {
  task.status = 'negotiating';
  task.phase = 'dispatch';
  task.error = '';
  task.rate = 0;
  task.etaSeconds = null;
  task.telemetrySamples = [];
  task.lastProgressAt = null;
  task.transferStartedAt = null;
  task.finalizingStartedAt = null;
  task.transferElapsedMs = null;
  task.finalizingElapsedMs = null;
};

const runSingleUploadTask = async (task) => {
  beginTransferTask(task);
  task.autoRetryPending = true;
  const uploadPayload = {
    sessionId: task.sessionId,
    localPath: task.localPath,
    remotePath: task.remotePath,
    reqId: task.id
  };

  const invokeUpload = async () => {
    await invokeCommand('sftp_upload_file', uploadPayload);
  };

  try {
    await invokeUpload();
    task.status = 'success';
    task.percent = task.total > 0 ? 100 : 0;
    if (task.total > 0) task.current = task.total;
  } catch (err) {
    if (isCancelledTransfer(task, err)) {
      markTransferTaskCancelled(task);
      throw err;
    }
    if (!String(err).includes('[RECOVERY_FAILED]') && !String(err).includes('[VERIFY_FAILED]') && isRecoverableSftpError(err) && task.sessionId === props.sessionId) {
      task.status = 'retrying';
      const ready = await waitForSftpReady(task, ensureSftpReady());
      if (isCancelledTransfer(task) || !transferStore.findTask(task.sessionId, task.id)) {
        markTransferTaskCancelled(task);
        throw err;
      }
      if (ready) {
        try {
          beginTransferTask(task);
          await invokeUpload();
          task.status = 'success';
          task.percent = task.total > 0 ? 100 : 0;
          if (task.total > 0) task.current = task.total;
          return;
        } catch (retryErr) {
          if (isCancelledTransfer(task, retryErr)) {
            markTransferTaskCancelled(task);
            throw retryErr;
          }
          markUploadTaskFailed(task, retryErr);
          toast.error(`重试上传失败: ${task.fileName} - ${String(retryErr)}`);
          throw retryErr;
        }
      }
    }
    markUploadTaskFailed(task, err);
    toast.error(`上传失败: ${task.fileName} - ${String(err)}`);
    throw err;
  } finally {
    task.autoRetryPending = false;
  }
};

const runSingleDownloadTask = async (task) => {
  beginTransferTask(task);
  try {
    await invokeCommand('sftp_download_file', {
      sessionId: task.sessionId,
      remotePath: task.remotePath,
      localPath: task.localPath,
      reqId: task.id
    });
    task.status = 'success';
    task.percent = task.total > 0 ? 100 : 0;
    if (task.total > 0) task.current = task.total;
    task.etaSeconds = 0;
  } catch (err) {
    if (isCancelledTransfer(task, err)) {
      markTransferTaskCancelled(task);
      throw err;
    }
    markTransferTaskFailed(task, err, '下载失败');
    toast.error(`下载失败: ${task.fileName} - ${String(err)}`);
    throw err;
  }
};

const runDownloadTasksWithConcurrency = (tasks) => Promise.all(tasks.map((task) =>
  enqueueSftpTransfer(task, runSingleDownloadTask).catch(() => {
    // The runner records the failure/cancellation on the task and reports errors.
  }),
));

const formatEntrySize = (record) => (!record || record.is_dir ? '-' : formatSize(record.size || 0));
const localTime = (record) => formatLocalTime(record?.modified || 0);
const permissionText = (record) => formatPermissions(record?.permissions || 0);
const hasWritePermission = (permissions) => ((permissions || 0) & 0o222) !== 0;
const editorConnectionLost = computed(() => editorVisible.value && activeSessionStatus.value !== 'connected');
const plainEditor = computed(() => usePlainEditor(editorMeta.size, editorContent.value));
const editorCanSave = computed(() => !editorReadonly.value && !editorSaving.value && !editorLoading.value && editorDirty.value && !editorConnectionLost.value);

function patchDirectoryItem(nextEntry) {
  if (!nextEntry?.name) return;
  const index = directory.items.value.findIndex((item) => item?.name === nextEntry.name);
  if (index < 0) return;
  directory.items.value.splice(index, 1, { ...directory.items.value[index], ...nextEntry });
  cachePanelState();
}

function getEditBlockedReason(record = {}) {
  if (Number(record?.size || 0) > INLINE_EDITOR_MAX_BYTES) {
    return `当前在线编辑仅支持 ${formatSize(INLINE_EDITOR_MAX_BYTES)} 以内的文本文件。请下载后编辑该大文件。`;
  }
  if (record?.editable !== false) return '';
  return '当前编辑器仅支持文本、代码和配置类文件。该文件类型不支持在线编辑，请下载后处理。';
}

function isDisconnectError(err) {
  const text = String(err || '').toLowerCase();
  return text.includes('session not found')
    || text.includes('session closed')
    || text.includes('disconnect')
    || text.includes('channel')
    || text.includes('sender dropped')
    || text.includes('senderror')
    || text.includes('recverror')
    || text.includes('broken pipe');
}

function isRecoverableSftpError(err) {
  const text = String(err || '').toLowerCase();
  return isDisconnectError(err)
    || text.includes('timeout')
    || text.includes('timed out')
    || text.includes('no connection')
    || text.includes('connection lost')
    || text.includes('connection reset')
    || text.includes('connection aborted')
    || text.includes('resource temporarily unavailable');
}

function throttle(fn, wait) {
  let pending = false;
  return (...args) => {
    if (pending) return;
    pending = true;
    setTimeout(() => {
      pending = false;
      fn(...args);
    }, wait);
  };
}

function cachePanelState() {
  cachePanelStateForSession(props.sessionId);
}

const cachePanelScrollState = throttle(() => {
  const state = panelStateCache.get(props.sessionId);
  if (!state) {
    cachePanelState();
    return;
  }
  state.scrollTop = bodyScrollRef.value?.scrollTop || 0;
}, 80);

function cachePanelStateForSession(sessionId) {
  if (!sessionId || !connected.value || initializing.value || directory.loading.value || netError.value) return;
  panelStateCache.set(sessionId, {
    path: currentPath.value,
    selected: Array.from(selection.selectedKeys.value),
    scrollTop: bodyScrollRef.value?.scrollTop || 0,
    items: (directory.items.value || []).map(item => ({ ...item })),
    followTerminalPath: followTerminalPath.value,
    lastObservedTerminalCwd: lastObservedTerminalCwd.value
  });
}

function syncListScrollTop(value = 0) {
  const nextScrollTop = listVirtual.setScrollTop(value);
  if (bodyScrollRef.value) {
    bodyScrollRef.value.scrollTop = nextScrollTop;
    listVirtual.setScrollTop(bodyScrollRef.value.scrollTop);
  }
}

async function restorePanelState() {
  if (!props.sessionId) return;
  const state = panelStateCache.get(props.sessionId);
  if (!state) return;
  currentPath.value = normalizeSftpPath(state.path);
  followTerminalPath.value = !!state.followTerminalPath;
  lastObservedTerminalCwd.value = state.lastObservedTerminalCwd || '';
  if (Array.isArray(state.items)) {
    directory.items.value = state.items.map(item => ({ ...item }));
  } else {
    await loadDirectory();
  }
  selection.clearSelection();
  const picked = new Set(state.selected || []);
  const next = new Set();
  listItems.value.forEach((item) => {
    if (picked.has(item.name)) next.add(item.name);
  });
  selection.selectedKeys.value = next;
  await nextTick();
  syncListScrollTop(state.scrollTop || 0);
}

async function getSftpDefaultDirectory(sessionId = props.sessionId) {
  if (!sessionId) return '/';
  const cached = defaultDirectoryCache.get(sessionId);
  if (cached) return cached;

  let defaultDirectory = '/';
  try {
    const result = await invokeCommand('sftp_default_directory', { sessionId });
    defaultDirectory = normalizeAbsoluteSftpPath(result);
    defaultDirectoryCache.set(sessionId, defaultDirectory);
  } catch (error) {
    console.warn('[SFTP] failed to resolve default directory, falling back to root:', error);
  }
  return defaultDirectory;
}

async function loadInitialDirectory(sessionId, generation) {
  const defaultDirectory = await getSftpDefaultDirectory(sessionId);
  if (!isCurrentSessionSync(sessionId, generation)) return false;
  currentPath.value = defaultDirectory;
  return loadDirectory();
}

async function initSftp(forceReconnect = false, options = {}) {
  const sessionId = options.sessionId || props.sessionId;
  const generation = options.generation ?? sessionSyncGeneration;
  if (!sessionId) return false;
  const session = sshStore.getSession(sessionId);
  if (!session) return false;

  if (session.status !== 'connected') {
    if (isCurrentSessionSync(sessionId, generation)) {
      connected.value = false;
      netError.value = session.status === 'connecting' ? '等待终端 SSH 会话建立...' : '终端会话未连接';
    }
    return false;
  }

  initializing.value = true;
  netError.value = '';
  try {
    // Every caller waits for the same backend initialization, including panel opens
    // racing with the terminal's connected event or a transfer's recovery.
    const pending = pendingSftpReconnect(sessionId);
    if (pending) {
      await pending;
    } else if (forceReconnect || !sshStore.isSftpConnected(sessionId)) {
      await reconnectSftpOnce(sessionId, async () => {
        const config = session.config || {};
        if (String(config.protocol || 'ssh').toLowerCase() !== 'ssh') {
          throw new Error('当前会话不是 SSH 协议，SFTP 仅支持 SSH 会话');
        }
        if (forceReconnect && !options.preserveTransfers) {
          await disconnectSftpSession(sessionId);
        }
        await invokeCommand('connect_sftp', {
          sessionId,
          config: { ...config, connect_timeout: config.connect_timeout ?? 10 }
        });
        sshStore.markSftpConnected(sessionId);
        return true;
      });
    }
    if (session.status !== 'connected') {
      sshStore.markSftpDisconnected(sessionId);
      return false;
    }
    const ready = sshStore.isSftpConnected(sessionId);
    if (isCurrentSessionSync(sessionId, generation)) connected.value = ready;
    return ready;
  } catch (err) {
    sshStore.markSftpDisconnected(sessionId);
    if (isCurrentSessionSync(sessionId, generation)) {
      connected.value = false;
      netError.value = `SFTP 连接失败：${String(err)}`;
    }
    return false;
  } finally {
    if (props.sessionId === sessionId) initializing.value = false;
  }
}

async function queryBackendSftpConnected(sessionId) {
  if (!sessionId) return false;
  try {
    return !!(await invokeCommand('sftp_is_connected', { sessionId }));
  } catch {
    return false;
  }
}

async function syncVisibleSessionState(options = {}) {
  if (!props.visible) return;
  const { restore = true, sessionId = props.sessionId, generation = sessionSyncGeneration } = options;

  if (!sessionId) {
    connected.value = false;
    netError.value = '暂无连接';
    return;
  }

  const session = sshStore.getSession(sessionId);
  if (!session) {
    connected.value = false;
    netError.value = '暂无连接';
    return;
  }

  if (session.status !== 'connected') {
    connected.value = false;
    netError.value = session.status === 'connecting' ? '等待终端 SSH 会话建立...' : '终端会话未连接';
    return;
  }

  let hasSftp = sshStore.isSftpConnected(sessionId);
  if (!hasSftp) {
    hasSftp = await queryBackendSftpConnected(sessionId);
    if (!isCurrentSessionSync(sessionId, generation)) return;
    if (hasSftp) {
      sshStore.markSftpConnected(sessionId);
    }
  }

  if (!hasSftp || pendingSftpReconnect(sessionId)) {
    await initSftp(false, { sessionId, generation });
    if (!isCurrentSessionSync(sessionId, generation)) return;
    hasSftp = sshStore.isSftpConnected(sessionId);
  }

  if (!isCurrentSessionSync(sessionId, generation)) return;
  connected.value = hasSftp;
  if (!hasSftp) {
    if (!netError.value) netError.value = 'SFTP 未连接';
    return;
  }
  netError.value = '';

  if (hasSftp && restore) {
    await restorePanelState();
    if (!isCurrentSessionSync(sessionId, generation)) return;
    if (!panelStateCache.get(props.sessionId)) {
      await loadInitialDirectory(sessionId, generation);
    }
  }
}

async function ensureSftpReady({ probe = true } = {}) {
  const sessionId = props.sessionId;
  if (!sessionId || activeSessionStatus.value !== 'connected') return false;
  const recover = async () => {
    reconnectingSftp.value = true;
    try {
      const ready = await initSftp(true, { sessionId, preserveTransfers: true });
      if (props.sessionId === sessionId) connected.value = ready;
      return ready;
    } finally { reconnectingSftp.value = false; }
  };
  if (pendingSftpReconnect(sessionId)) return recover();
  if (!connected.value || !sshStore.isSftpConnected(sessionId)) return recover();
  if (!probe) return true;
  try {
    await invokeCommand('sftp_exists', { sessionId, path: currentPath.value || '/' });
    return true;
  } catch (err) {
    if (!isRecoverableSftpError(err)) return false;
    return recover();
  }
}

async function loadDirectory({ retry = true } = {}) {
  const sessionId = props.sessionId;
  const generation = sessionSyncGeneration;
  const path = currentPath.value;
  syncListScrollTop(0);
  try {
    const loaded = await directory.load();
    if (loaded === false || props.sessionId !== sessionId || currentPath.value !== path) return false;
    netError.value = '';
    await nextTick();
    cachePanelState();
    return true;
  } catch (err) {
    if (!isCurrentSessionSync(sessionId, generation) || currentPath.value !== path) return false;
    if (retry && activeSessionStatus.value === 'connected' && isRecoverableSftpError(err)) {
      const ready = await initSftp(true, { sessionId, generation, preserveTransfers: true });
      if (!isCurrentSessionSync(sessionId, generation) || currentPath.value !== path) return false;
      if (!ready) return false;
      return loadDirectory({ retry: false });
    }
    netError.value = `文件列表加载失败：${String(err)}`;
    if (isDisconnectError(err)) {
      connected.value = false;
      sshStore.markSftpDisconnected(props.sessionId);
    }
    return false;
  }
}

function focusDraftFolderInput() {
  nextTick(() => {
    draftFolderInputRef.value?.focus?.();
    draftFolderInputRef.value?.select?.();
  });
}

function setDraftFolderInputRef(element) {
  draftFolderInputRef.value = element;
}

function cancelCreateFolderDraft() {
  if (draftFolderSubmitting.value) return;
  draftFolderVisible.value = false;
  draftFolderName.value = '';
}

function createFolder() {
  if (draftFolderVisible.value) {
    focusDraftFolderInput();
    return;
  }
  draftFolderVisible.value = true;
  draftFolderName.value = '新建文件夹';
  focusDraftFolderInput();
}

async function submitCreateFolderDraft(options = {}) {
  const { cancelIfEmpty = false } = options;
  if (draftFolderSubmitting.value) return;

  const name = String(draftFolderName.value || '').trim();
  if (!name) {
    if (cancelIfEmpty) {
      cancelCreateFolderDraft();
      return;
    }
    toast.warning('请输入文件夹名称');
    focusDraftFolderInput();
    return;
  }

  draftFolderSubmitting.value = true;
  try {
    await invokeCommand('sftp_mkdir', {
      sessionId: props.sessionId,
      path: joinRemotePath(currentPath.value, name)
    });
    draftFolderVisible.value = false;
    draftFolderName.value = '';
    await loadDirectory();
  } finally {
    draftFolderSubmitting.value = false;
  }
}

function onDraftFolderKeydown(event) {
  if (event.key === 'Enter') {
    event.preventDefault();
    submitCreateFolderDraft();
    return;
  }
  if (event.key === 'Escape') {
    event.preventDefault();
    cancelCreateFolderDraft();
  }
}

function isContextActionDisabled(action, record) {
  if (record.__draftFolder) {
    return true;
  }
  if (record.__parent) {
    return action === 'edit' || action === 'download' || action === 'prop';
  }
  if (action === 'edit') {
    return !!record.is_dir || record.editable === false;
  }
  return false;
}

function cancelPendingEditorRead() {
  const request = pendingEditorRead;
  pendingEditorRead = null;
  if (request) {
    // 读取可能已经完成，此时后端没有待取消的任务。
    void invokeCommand('sftp_cancel_transfer', request).catch(() => {});
  }
}

function closeEditorState() {
  cancelPendingEditorRead();
  editorOpenRequestId.value += 1;
  editorStatusRef.value?.setCursor?.({ line: 1, column: 1 });
  editorVisible.value = false;
  editorLoading.value = false;
  editorSaving.value = false;
  editorReadonly.value = false;
  editorDirty.value = false;
  editorReadFallback.value = false;
  editorRef.value = null;
  editorFilePath.value = '';
  editorContent.value = '';
  editorOriginalContent.value = '';
  editorCasToken.value = '';
  editorEncoding.value = 'utf-8';
  editorLineEnding.value = 'lf';
  editorCloseConfirmVisible.value = false;
}

function rowClass(record) {
  const classes = ['fm-row'];
  if (record.__parent) classes.push('fm-row-parent');
  if (record.__draftFolder) classes.push('fm-row-draft');
  if (!connected.value) classes.push('fm-row-disabled');
  if (selection.isSelected(record)) classes.push('fm-row-selected');
  if (
    nativeDropActive.value
    && nativeDropTargetPath.value
    && dropTargetPathForRecord(record) === nativeDropTargetPath.value
  ) {
    classes.push('fm-row-native-drop-target');
  }
  return classes.join(' ');
}

function handleRowClick(record, index, event) {
  if (record.__draftFolder) return;
  focusedFileIndex.value = index;
  bodyScrollRef.value?.focus({ preventScroll: true });
  if (record.__parent) {
    navigateTo('..');
    return;
  }
  selection.handleRowSelect(record, index, event);
  cachePanelState();
}

async function handleRowDoubleClick(record) {
  if (navigatingDir.value) return;
  if (record.__draftFolder) return;
  if (record.__parent) {
    await navigateTo('..');
    return;
  }
  if (record.is_dir) {
    await navigateTo(record.name);
    return;
  }
  await openEditor(record);
}

async function navigateTo(segment) {
  if (navigatingDir.value) return;
  cancelCreateFolderDraft();
  let nextPath = currentPath.value;
  const prevPath = currentPath.value;
  if (segment === '..') {
    if (nextPath === '/') return;
    const parts = nextPath.replace(/\/$/, '').split('/');
    parts.pop();
    nextPath = parts.join('/') || '/';
  } else {
    nextPath = joinRemotePath(nextPath, segment);
  }
  navigatingDir.value = true;
  try {
    currentPath.value = nextPath;
    focusedFileIndex.value = -1;
    selection.clearSelection();
    const loaded = await loadDirectory();
    if (!loaded) throw new Error(netError.value || '目录加载失败');
    cachePanelState();
  } catch (err) {
    currentPath.value = prevPath;
    toast.error(`进入目录失败：${String(err)}`);
  } finally {
    navigatingDir.value = false;
  }
}

function normalizeTerminalCwd(cwd) {
  const normalized = String(cwd || '').trim();
  return normalized.startsWith('/') || normalized === '~' || normalized.startsWith('~/')
    ? normalized
    : '';
}

function normalizeSftpPath(path) {
  return normalizeAbsoluteSftpPath(path);
}

async function resolveTerminalCwd(cwd, sessionId = props.sessionId) {
  const normalized = normalizeTerminalCwd(cwd);
  if (!normalized || normalized.startsWith('/')) return normalized;
  const defaultDirectory = await getSftpDefaultDirectory(sessionId);
  return resolveSftpPath(normalized, defaultDirectory);
}

async function followCurrentTerminalPath({ notifyIfMissing = false } = {}) {
  const observedCwd = normalizeTerminalCwd(followedTerminalSession.value?.cwd);
  if (!observedCwd) {
    if (notifyIfMissing) toast.info('暂未获取到终端当前路径，收到路径后将自动跟随');
    return;
  }

  const cwd = await resolveTerminalCwd(observedCwd);
  if (!cwd) {
    if (notifyIfMissing) toast.info('无法解析终端当前路径');
    return;
  }

  lastObservedTerminalCwd.value = observedCwd;
  if (cwd === currentPath.value || navigatingDir.value) return;

  const previousPath = currentPath.value;
  navigatingDir.value = true;
  try {
    currentPath.value = cwd;
    selection.clearSelection();
    const loaded = await loadDirectory();
    if (!loaded) {
      currentPath.value = previousPath;
      toast.error(`跟随终端路径失败：${netError.value || cwd}`);
    } else {
      cachePanelState();
    }
  } finally {
    navigatingDir.value = false;
  }
}

async function toggleFollowTerminalPath() {
  followTerminalPath.value = !followTerminalPath.value;
  cachePanelState();
  if (followTerminalPath.value) {
    await followCurrentTerminalPath({ notifyIfMissing: true });
  }
}

function goUp() {
  navigateTo('..');
}

async function retryConnection() {
  await syncVisibleSessionState();
}

async function manualRefresh() {
  if (!props.sessionId) return;
  cancelCreateFolderDraft();

  const backendConnected = await queryBackendSftpConnected(props.sessionId);
  if (!backendConnected || !sshStore.isSftpConnected(props.sessionId) || !connected.value) {
    await initSftp(true);
    if (!connected.value) return;
  }

  const enteredPath = String(currentPath.value || '').trim();
  if (enteredPath === '~' || enteredPath.startsWith('~/')) {
    const resolvedPath = await resolveTerminalCwd(enteredPath);
    if (!resolvedPath) {
      toast.error(`无法解析远端路径：${enteredPath}`);
      return;
    }
    currentPath.value = resolvedPath;
  }

  await loadDirectory();
}

async function prepareSftpUploadBatch({ sources, uploadDirectory, sessionId }) {
  const paths = normalizeLocalUploadPaths(sources);
  if (disposed || !sessionId || props.sessionId !== sessionId || !paths.length) return null;

  const entries = await invokeCommand('inspect_local_paths', { paths });
  if (disposed || props.sessionId !== sessionId) return null;
  const { files, errors, directoryCount, unsupportedCount } = classifyLocalUploadEntries(entries);
  if (directoryCount > 0) toast.info(`已忽略 ${directoryCount} 个文件夹，暂不支持文件夹上传`);
  if (unsupportedCount > 0) toast.info(`已忽略 ${unsupportedCount} 个不支持的本地项目`);
  if (!files.length && !errors.length) return null;

  // Publish every file before remote checks or an earlier batch's transfer finishes.
  const tasks = files.map((file) => createUploadTask(sessionId, file, joinRemotePath(uploadDirectory, file.name)));
  for (const file of errors) {
    const task = createUploadTask(sessionId, file, joinRemotePath(uploadDirectory, file.name));
    markUploadTaskFailed(task, file.error);
    tasks.push(task);
  }
  const completions = [];
  try {
    const ready = await ensureSftpReady();
    if (!ready) throw new Error('SFTP 会话不可用，请重试连接');
    for (const task of tasks) {
      if (task.status === 'cancelled' || task.status === 'failed') continue;
      if (disposed || props.sessionId !== sessionId) {
        markTransferTaskCancelled(task);
        continue;
      }
      completions.push(enqueueSftpTransfer(task, async () => {
        try {
          const exists = await invokeCommand('sftp_exists', { sessionId, path: task.remotePath });
          if (task.status === 'cancelled') return;
          if (exists && !await confirmOverwrite(task.remotePath)) {
            if (task.status !== 'cancelled') {
              task.status = 'skipped';
              task.error = '已跳过覆盖';
            }
            return;
          }
          if (task.status === 'cancelled') return;
          await runSingleUploadTask(task);
        } catch (error) {
          if (task.status === 'waiting') markUploadTaskFailed(task, error);
        }
      }));
    }
  } catch (error) {
    for (const task of tasks) {
      if (task.status === 'waiting') markUploadTaskFailed(task, error);
    }
  }
  // Do not await data transfer here: preparation of the next batch must stay available.
  return { tasks, finished: Promise.all(completions) };
}

function scheduleSftpUpload(sources, uploadDirectory = currentPath.value, sessionId = props.sessionId) {
  const request = { sources: normalizeLocalUploadPaths(sources), uploadDirectory, sessionId };
  preparingUploads.value += 1;
  const prepared = sftpUploadPreparationQueue.then(() => prepareSftpUploadBatch(request));
  sftpUploadPreparationQueue = prepared.then(() => {}, () => {});
  return prepared.finally(() => { preparingUploads.value -= 1; }).then(async (batch) => {
    if (!batch) return;
    await batch.finished;
    notifyTransferSummary('上传', batch.tasks);
    if (!disposed && props.sessionId === sessionId && currentPath.value === uploadDirectory) {
      await loadDirectory();
    }
  }).catch((error) => toast.error(`添加或刷新上传任务失败：${String(error)}`));
}

async function handleUpload() {
  const sessionId = props.sessionId;
  const uploadDirectory = currentPath.value;
  try {
    const selected = await withTransferFileDialog(() => open({ multiple: true, directory: false }));
    if (!selected || disposed || props.sessionId !== sessionId) return;
    await scheduleSftpUpload(selected, uploadDirectory, sessionId);
  } catch (error) {
    toast.error(`无法选择上传文件：${String(error)}`);
  }
}

function parentSftpPath(path) {
  const normalized = normalizeSftpPath(path).replace(/\/+$/, '') || '/';
  if (normalized === '/') return '/';
  const separator = normalized.lastIndexOf('/');
  return separator <= 0 ? '/' : normalized.slice(0, separator);
}

function dropTargetPathForRecord(record) {
  if (!record?.is_dir || record.__draftFolder) return '';
  if (record.__parent) return parentSftpPath(currentPath.value);
  return joinRemotePath(currentPath.value, record.name);
}

function resolveNativeDropTarget(position) {
  const root = fileManagerRef.value;
  if (!root || !nativeDropEnabled.value) return '';
  const element = document.elementFromPoint(position.x, position.y);
  if (!element || !root.contains(element)) return '';
  const directoryRow = element.closest?.('[data-sftp-drop-path]');
  return directoryRow?.dataset?.sftpDropPath || currentPath.value;
}

async function handleNativeFileDrop({ paths, targetPath }) {
  await scheduleSftpUpload(paths, targetPath);
}

async function handleDownload(records = selectedRecords.value) {
  try {
    await performDownload(records);
  } catch (error) {
    toast.error(`无法添加下载任务：${String(error)}`);
  }
}

async function performDownload(records) {
  const sessionId = props.sessionId;
  const downloadDirectory = currentPath.value;
  if (!sessionId || !connected.value) return;
  const targets = records.filter(item => !item.is_dir);
  if (!targets.length) {
    toast.warning('请选择文件');
    return;
  }

  if (targets.length === 1) {
    const output = await withTransferFileDialog(() => save({ defaultPath: targets[0].name }));
    if (!output) return;
    const targetPath = output.path || output;
    const task = createDownloadTask(
      sessionId,
      joinRemotePath(downloadDirectory, targets[0].name),
      targetPath,
      targets[0].name
    );
    await runDownloadTasksWithConcurrency([task]);
    if (task.status === 'success') {
      toast.success('下载成功');
    }
    return;
  }

  const folder = await withTransferFileDialog(() => open({ directory: true, multiple: false }));
  if (!folder) return;
  const base = typeof folder === 'string' ? folder : folder.path;

  const tasks = targets.map((item) => createDownloadTask(
    sessionId,
    joinRemotePath(downloadDirectory, item.name),
    `${base}\\${item.name}`,
    item.name
  ));
  await runDownloadTasksWithConcurrency(tasks);
  notifyTransferSummary('下载', tasks);
}

async function showProperties(record) {
  if (!record) return;
  const stat = await invokeCommand('sftp_stat', {
    sessionId: props.sessionId,
    path: joinRemotePath(currentPath.value, record.name)
  });

  confirm({
    title: `属性 - ${record.name}`,
    content: [
      record.is_dir ? '目录' : '文件',
      `大小: ${formatEntrySize(stat)}`,
      `修改时间: ${localTime(stat)}`,
      `权限: ${permissionText(stat)}`,
      `所属用户: ${stat.owner || '-'}`,
      `所属组: ${stat.group || '-'}`,
    ].join('\n'),
    okText: '关闭',
    cancelText: '',
  });
}

function requestEditorFile(command, payload, generation) {
  const { sessionId, path } = payload;
  const current = () => !disposed && generation === editorOpenRequestId.value
    && props.sessionId === sessionId && editorFilePath.value === path;
  const ready = () => ensureSftpReady({ probe: false });
  return runEditorRequest({
    ready, current, recoverable: isRecoverableSftpError,
    recover() {
      connected.value = false;
      sshStore.markSftpDisconnected(sessionId);
      return ready();
    },
    async execute() {
      const reqId = crypto.randomUUID();
      const reading = command === 'sftp_open_text_file';
      const token = { sessionId, reqId: `editor-${reqId}` };
      if (reading) pendingEditorRead = token;
      try {
        return await invokeCommand(command, { ...payload, reqId });
      } finally {
        if (pendingEditorRead === token) pendingEditorRead = null;
      }
    }
  }).catch(error => {
    const message = String(error);
    if (message.startsWith('[EDITOR_CONNECT]')) {
      throw new Error(message.replace('[EDITOR_CONNECT]', '编辑连接建立失败，'));
    }
    throw error;
  });
}

async function openEditor(record) {
  if (!record || record.is_dir) return;

  const blockedReason = getEditBlockedReason(record);
  if (blockedReason) {
    toast.warning(blockedReason);
    return;
  }

  if (editorSaving.value || editorDirty.value) return;
  cancelPendingEditorRead();
  // 在任何异步等待之前固定会话、路径和请求代次，连接恢复期间也可以关闭或切换。
  const sessionId = props.sessionId;
  const started = performance.now();
  const requestId = editorOpenRequestId.value + 1;
  editorOpenRequestId.value = requestId;
  editorFilePath.value = joinRemotePath(currentPath.value, record.name);
  editorLanguage.value = record.language || 'plaintext';
  editorReadonly.value = !hasWritePermission(record.permissions);
  editorReadFallback.value = false;
  editorVisible.value = true;
  editorDirty.value = false;
  editorStatusRef.value?.setCursor?.({ line: 1, column: 1 });
  editorContent.value = '';
  editorOriginalContent.value = '';
  editorCasToken.value = '';
  editorLoading.value = true;

  editorMeta.size = record.size || 0;
  editorMeta.modified = record.modified || 0;
  editorMeta.permissions = record.permissions || 0;
  editorMeta.owner = record.owner || '-';
  editorMeta.group = record.group || '-';

  try {
    const result = await requestEditorFile('sftp_open_text_file', {
      sessionId, path: editorFilePath.value, sizeHint: editorMeta.size
    }, requestId);
    if (!result || requestId !== editorOpenRequestId.value || sessionId !== props.sessionId) return;
    const file = result?.file || {};
    editorContent.value = result?.content || '';
    editorOriginalContent.value = editorContent.value;
    editorDirty.value = false;
    editorCasToken.value = String(result?.cas_token || '');
    editorEncoding.value = String(result?.encoding || 'utf-8');
    editorLineEnding.value = String(result?.line_ending || 'lf');
    editorLanguage.value = file?.language || editorLanguage.value;
    editorMeta.size = file?.size || 0;
    editorMeta.modified = file?.modified || 0;
    editorMeta.permissions = file?.permissions || 0;
    editorMeta.owner = file?.owner || '-';
    editorMeta.group = file?.group || '-';
    // 权限值 0 表示不可写，不能回退到目录中缓存的旧权限。
    editorReadonly.value = !hasWritePermission(file?.permissions ?? record.permissions);
    patchDirectoryItem(file);
  } catch (err) {
    if (requestId !== editorOpenRequestId.value) return;
    const text = String(err || '');
    toast.error(`读取文件失败：${text}`);
    closeEditorState();
  } finally {
    if (requestId === editorOpenRequestId.value) {
      editorLoading.value = false;
      await nextTick();
      if (requestId === editorOpenRequestId.value && editorVisible.value) {
        handleEditorReady();
        if (import.meta.env.DEV) console.debug('SFTP editor loaded (ms)', Math.round(performance.now() - started));
      }
    }
  }
}

function restoreEditorContent() {
  if (editorSaving.value || editorReadonly.value) return;
  editorRef.value?.setValue?.(editorOriginalContent.value, { clean: true });
  editorContent.value = editorOriginalContent.value;
  editorDirty.value = false;
  toast.info('已还原到上次保存内容');
}

function handleEditorDirtyChange(nextDirty) {
  editorDirty.value = !!nextDirty;
}

function handleEditorCursorChange(position) {
  editorStatusRef.value?.setCursor?.(position);
}

function handleEditorReady() {
  if (editorLoading.value) return;
  const generation = editorOpenRequestId.value;
  requestAnimationFrame(() => {
    if (!editorVisible.value || generation !== editorOpenRequestId.value) return;
    editorRef.value?.resize?.();
    editorRef.value?.focus?.();
  });
}

function handleEditorOpenAutoFocus(event) {
  event?.preventDefault?.();
}

async function confirmEmptyEditorSave() {
  try {
    await confirm({
      title: '保存为空文件？',
      content: '当前操作会把一个非空远程文件保存为空内容。此操作会覆盖服务器上的文件，请确认这是你想要的结果。',
      okText: '保存为空',
      cancelText: '取消',
      danger: true,
      zIndex: 2300
    });
    return true;
  } catch {
    return false;
  }
}

async function saveEditor(contentOverride) {
  if (!editorFilePath.value) return;
  if (editorLoading.value) {
    toast.warning('文件仍在读取中，请稍候...');
    return;
  }
  const blockedReason = getEditBlockedReason({ size: editorMeta.size, editable: true });
  if (blockedReason) {
    toast.warning(blockedReason);
    return;
  }
  if (editorReadonly.value) {
    toast.warning('当前文件为只读，无法保存');
    return;
  }
  if (editorSaving.value) return;

  const content = typeof contentOverride === 'string'
    ? contentOverride
    : (editorRef.value?.getValue?.() ?? editorContent.value);
  const saveGeneration = editorOpenRequestId.value;
  const saveSessionId = props.sessionId;
  const savePath = editorFilePath.value;

  if (content === editorOriginalContent.value) {
    editorDirty.value = false;
    editorRef.value?.markClean?.(content, { current: true });
    toast.info('内容未变化，无需保存');
    return;
  }

  editorSaving.value = true;
  const toastKey = `editor-save-${saveSessionId}-${saveGeneration}`;
  try {
    if (content.length === 0 && editorOriginalContent.value.length > 0) {
      if (!await confirmEmptyEditorSave()) return;
    }
    if (saveGeneration !== editorOpenRequestId.value || saveSessionId !== props.sessionId) return;
    const loadingId = toast.loading({ content: '保存中...', key: toastKey, duration: 0 });
    const result = await requestEditorFile('sftp_save_text_file', {
      sessionId: saveSessionId,
      path: savePath,
      content,
      expectedCasToken: editorCasToken.value,
      sizeHint: editorMeta.size
    }, saveGeneration);
    if (!result || saveGeneration !== editorOpenRequestId.value
      || saveSessionId !== props.sessionId || savePath !== editorFilePath.value) {
      toast.remove(loadingId);
      return;
    }

    const file = result?.file || {};
    const latestContent = editorRef.value?.getValue?.() ?? content;
    editorRef.value?.acknowledgeValue?.(latestContent);
    editorContent.value = latestContent;
    editorOriginalContent.value = content;
    if (latestContent === content) {
      editorDirty.value = false;
      editorRef.value?.markClean?.(content, { current: true });
    } else {
      editorDirty.value = true;
    }
    editorReadFallback.value = false;
    editorCasToken.value = String(result?.cas_token || '');
    editorEncoding.value = String(result?.encoding || editorEncoding.value);
    editorLineEnding.value = String(result?.line_ending || editorLineEnding.value);
    editorLanguage.value = file?.language || editorLanguage.value;
    editorMeta.size = file?.size || content.length;
    editorMeta.modified = file?.modified || 0;
    editorMeta.permissions = file?.permissions ?? editorMeta.permissions;
    editorMeta.owner = file?.owner || editorMeta.owner;
    editorMeta.group = file?.group || editorMeta.group;
    editorReadonly.value = !hasWritePermission(editorMeta.permissions);
    patchDirectoryItem(file);
    toast.success({ content: '保存成功', key: toastKey });
  } catch (err) {
    const stillOpen = saveGeneration === editorOpenRequestId.value && saveSessionId === props.sessionId;
    const message = stillOpen ? '保存失败，未保存内容已保留' : '先前编辑的文件保存失败';
    toast.error({ content: `${message}：${String(err)}`, key: toastKey, duration: 6000 });
  } finally {
    if (saveGeneration === editorOpenRequestId.value) editorSaving.value = false;
  }
}

function onEditorKeydown(event) {
  if (!editorVisible.value) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    handleEditorModalToggle(false);
    return;
  }
  const hitSave = (event.ctrlKey || event.metaKey) && String(event.key).toLowerCase() === 's';
  if (!hitSave) return;
  event.preventDefault();
  saveEditor();
}

function handleEditorModalToggle(nextOpen) {
  if (nextOpen) {
    editorVisible.value = true;
    return;
  }

  if (editorSaving.value) {
    toast.warning('正在保存中，请稍候...');
    return;
  }

  if (editorDirty.value) {
    editorCloseConfirmVisible.value = true;
    return;
  }

  closeEditorState();
}

function handleEditorModalCancel(event) {
  event?.preventDefault?.();
  handleEditorModalToggle(false);
}

function cancelEditorCloseConfirm() {
  editorCloseConfirmVisible.value = false;
}

function confirmEditorClose() {
  closeEditorState();
}

async function startRemoteFileDrag(record) {
  const sessionId = props.sessionId;
  if (!sessionId || !connected.value || record.is_dir) return;
  const remotePath = joinRemotePath(currentPath.value, record.name);
  const task = createDownloadTask(
    sessionId,
    remotePath,
    '系统拖放位置',
    record.name
  );

  try {
    const outcome = await startNativeSftpFileDrag({
      sessionId,
      remotePath,
      fileName: record.name,
      size: record.size,
      reqId: task.id
    });
    if (!outcome?.dropped && !['success', 'failed', 'cancelled'].includes(task.status)) {
      markTransferTaskCancelled(task);
    }
  } catch (error) {
    if (isCancelledTransfer(task, error)) {
      markTransferTaskCancelled(task);
      return;
    }
    markTransferTaskFailed(task, error, '拖动下载失败');
    toast.error(`拖动下载失败: ${record.name} - ${String(error)}`);
  }
}

let pendingFileDrag = null;

function clearPendingFileDrag(event) {
  const pointerId = pendingFileDrag?.pointerId;
  pendingFileDrag = null;
  if (
    event?.currentTarget
    && pointerId != null
    && event.currentTarget.hasPointerCapture?.(pointerId)
  ) {
    event.currentTarget.releasePointerCapture(pointerId);
  }
}

function onFilePointerDown(event, record) {
  if (
    event.button !== 0
    || record.__parent
    || record.__draftFolder
    || record.is_dir
    || nativeDragCapabilities.value?.remoteVirtualFiles === false
  ) return;

  pendingFileDrag = {
    pointerId: event.pointerId,
    startX: event.clientX,
    startY: event.clientY,
    record
  };
  event.currentTarget.setPointerCapture?.(event.pointerId);
}

function onFilePointerMove(event) {
  const pending = pendingFileDrag;
  if (!pending || pending.pointerId !== event.pointerId) return;
  if ((event.buttons & 1) === 0) {
    clearPendingFileDrag(event);
    return;
  }

  const distance = Math.hypot(
    event.clientX - pending.startX,
    event.clientY - pending.startY
  );
  const outsideWindow = (
    event.clientX <= 1
    || event.clientY <= 1
    || event.clientX >= window.innerWidth - 1
    || event.clientY >= window.innerHeight - 1
  );
  if (distance < 6 || !outsideWindow) return;

  const record = pending.record;
  clearPendingFileDrag(event);
  event.preventDefault();
  event.stopPropagation();
  void startRemoteFileDrag(record);
}

function onFilePointerEnd(event) {
  if (pendingFileDrag?.pointerId !== event.pointerId) return;
  clearPendingFileDrag(event);
}

function runContextAction(action, record) {
  if (isContextActionDisabled(action, record)) return;
  if (action === 'edit' && record) openEditor(record);
  if (action === 'download' && record) handleDownload([record]);
  if (action === 'upload') handleUpload();
  if (action === 'mkdir') createFolder();
  if (action === 'refresh') manualRefresh();
  if (action === 'prop' && record) showProperties(record);
}

async function disconnectSftpSession(sessionId) {
  if (!sessionId) return;
  defaultDirectoryCache.delete(sessionId);
  try {
    await invokeCommand('sftp_disconnect', { sessionId });
  } catch {
  }
  sshStore.markSftpDisconnected(sessionId);
}

async function handleClosePanel() {
  emit('close');
}

watch(() => props.sessionId, async (nextSessionId, prevSessionId) => {
  focusedFileIndex.value = -1;
  const generation = ++sessionSyncGeneration;
  initializing.value = false;
  if (prevSessionId && prevSessionId !== nextSessionId) {
    cachePanelStateForSession(prevSessionId);
  }
  directory.reset();
  syncListScrollTop(0);
  cancelCreateFolderDraft();
  ctxRecord.value = null;
  if (editorVisible.value) {
    closeEditorState();
  }
  selection.clearSelection();
  connected.value = false;
  const nextState = panelStateCache.get(nextSessionId);
  currentPath.value = normalizeSftpPath(nextState?.path);
  followTerminalPath.value = !!nextState?.followTerminalPath;
  lastObservedTerminalCwd.value = nextState?.lastObservedTerminalCwd || '';
  if (!props.visible) {
    netError.value = '';
    return;
  }
  await syncVisibleSessionState({ sessionId: nextSessionId, generation });
  if (!isCurrentSessionSync(nextSessionId, generation)) return;
  if (followTerminalPath.value) await followCurrentTerminalPath();
}, { immediate: true });

watch(() => props.visible, async (visible) => {
  if (!visible) hideRowTooltip();
  const sessionId = props.sessionId;
  if (!sessionId) return;
  if (!visible) {
    cachePanelStateForSession(sessionId);
    ++sessionSyncGeneration;
    return;
  }
  const generation = ++sessionSyncGeneration;
  await syncVisibleSessionState({ sessionId, generation });
  if (isCurrentSessionSync(sessionId, generation) && followTerminalPath.value) {
    await followCurrentTerminalPath();
  }
});

watch(() => props.followSessionId, () => {
  lastObservedTerminalCwd.value = normalizeTerminalCwd(followedTerminalSession.value?.cwd);
});

watch(() => followedTerminalSession.value?.cwd, async (cwd, previousCwd) => {
  if (!props.visible) return;
  const normalized = normalizeTerminalCwd(cwd);
  if (!followTerminalPath.value || !normalized || normalized === normalizeTerminalCwd(previousCwd)) return;
  if (normalized === lastObservedTerminalCwd.value) return;
  await followCurrentTerminalPath();
});

watch(activeSessionStatus, async (status, prevStatus) => {
  if (!props.visible) return;
  if (!props.sessionId) return;

  if (status !== 'connected') {
    connected.value = false;
    netError.value = status === 'connecting' ? '等待终端 SSH 会话建立...' : '终端会话未连接';
    if (sshStore.isSftpConnected(props.sessionId)) {
      await disconnectSftpSession(props.sessionId);
    }
    return;
  }

  if (prevStatus !== 'connected') {
    const generation = ++sessionSyncGeneration;
    await syncVisibleSessionState({ generation });
  }
});

watch([() => directory.items.value.length, () => connected.value], () => nextTick(() => {
  listVirtual.clampScroll();
  syncListScrollTop(listVirtual.scrollTop.value);
}));

let resizeHandler = null;
let resizeFrame = null;
let scheduleResizeHandler = null;
let activeSftpRefreshHandler = null;
let sftpLayoutRefreshHandler = null;
let sftpGoUpHandler = null;
let bodyResizeObserver = null;
onMounted(() => {
  getNativeFileDragCapabilities()
    .then((capabilities) => {
      nativeDragCapabilities.value = capabilities;
    })
    .catch((error) => {
      console.warn('[SFTP] native file drag unavailable:', error);
    });
  resizeHandler = () => {
    if (!props.visible) return;
    const height = bodyScrollRef.value?.clientHeight || viewportRef.value?.clientHeight || 400;
    listVirtual.setViewportHeight(height);
    syncListScrollTop(listVirtual.scrollTop.value);
  };
  scheduleResizeHandler = () => {
    if (resizeFrame) return;
    resizeFrame = requestAnimationFrame(() => {
      resizeFrame = null;
      resizeHandler?.();
    });
  };
  resizeHandler();
  activeSftpRefreshHandler = (event) => {
    const targetSessionId = event?.detail?.sessionId;
    if (!targetSessionId || targetSessionId !== props.sessionId) return;
    manualRefresh();
  };
  sftpLayoutRefreshHandler = () => nextTick(() => {
    resizeHandler?.();
  });
  sftpGoUpHandler = () => { if (props.visible) goUp(); };
  window.addEventListener('resize', scheduleResizeHandler);
  window.addEventListener('app:sftp-refresh-active', activeSftpRefreshHandler);
  window.addEventListener('app:sftp-layout-refresh', sftpLayoutRefreshHandler);
  window.addEventListener('app:sftp-go-up', sftpGoUpHandler);
  window.addEventListener('keydown', onEditorKeydown);

  // Track container width for auto-fit column widths
  if (viewportRef.value) {
    columnLayoutObserver = new ResizeObserver((entries) => {
      const w = entries[0]?.contentRect?.width;
      scheduleColumnLayout(w);
    });
    columnLayoutObserver.observe(viewportRef.value);
    scheduleColumnLayout(viewportRef.value.clientWidth);
  }
  if (bodyScrollRef.value) {
    bodyResizeObserver = new ResizeObserver(scheduleResizeHandler);
    bodyResizeObserver.observe(bodyScrollRef.value);
  }
});

onUnmounted(() => {
  disposed = true;
  closeEditorState();
  hideRowTooltip();
  pendingFileDrag = null;
  cachePanelState();
  cancelCreateFolderDraft();
  if (scheduleResizeHandler) {
    window.removeEventListener('resize', scheduleResizeHandler);
    scheduleResizeHandler = null;
  }
  if (resizeFrame) {
    cancelAnimationFrame(resizeFrame);
    resizeFrame = null;
  }
  if (activeSftpRefreshHandler) {
    window.removeEventListener('app:sftp-refresh-active', activeSftpRefreshHandler);
    activeSftpRefreshHandler = null;
  }
  if (sftpLayoutRefreshHandler) {
    window.removeEventListener('app:sftp-layout-refresh', sftpLayoutRefreshHandler);
    sftpLayoutRefreshHandler = null;
  }
  if (sftpGoUpHandler) {
    window.removeEventListener('app:sftp-go-up', sftpGoUpHandler);
    sftpGoUpHandler = null;
  }
  window.removeEventListener('keydown', onEditorKeydown);
  if (columnLayoutFrame) {
    cancelAnimationFrame(columnLayoutFrame);
    columnLayoutFrame = null;
  }
  if (columnLayoutObserver) { columnLayoutObserver.disconnect(); columnLayoutObserver = null; }
  if (bodyResizeObserver) { bodyResizeObserver.disconnect(); bodyResizeObserver = null; }
});
</script>

<template>
  <div ref="fileManagerRef" class="file-manager" :class="{ 'is-native-drop-active': nativeDropActive }"
    @click="showColumnSettings = false">
    <div v-if="nativeDropActive" class="fm-native-drop-banner">
      <Upload :size="16" />
      <span>释放以上传 {{ nativeDropPathCount ? `${nativeDropPathCount} 个项目` : '文件' }} 到 {{ nativeDropTargetPath }}</span>
    </div>
    <div class="fm-address fm-address-row">
      <div class="fm-panel-heading"><strong>文件管理</strong><span v-if="preparingUploads" class="ml-2 text-xs text-muted-foreground" role="status">正在添加文件…</span></div>
      <div class="fm-actions">
        <IconButton :icon="ArrowLeft" size="sm" :disabled="currentPath === '/'" aria-label="返回上级目录"
          :action="goUp" />
        <IconButton :icon="LocateFixed" size="sm" :active="followTerminalPath" aria-label="跟随终端当前路径"
          :action="toggleFollowTerminalPath" />
        <IconButton :icon="RefreshCw" size="sm" :disabled="directory.loading.value" aria-label="刷新"
          :action="manualRefresh" />
        <IconButton :icon="Upload" size="sm" aria-label="上传" :disabled="transferFileDialogOpen" :action="handleUpload" />
        <IconButton :icon="Download" size="sm" aria-label="下载" :action="() => handleDownload()" />
        <div class="fm-column-options" @click.stop>
          <IconButton :icon="SlidersHorizontal" size="sm" aria-label="设置显示列"
            :active="showColumnSettings" :action="() => { showColumnSettings = !showColumnSettings; }" />
          <div v-if="showColumnSettings" class="fm-column-menu">
            <strong>显示附加信息</strong>
            <label for="sftp-column-size">
              <Checkbox id="sftp-column-size" v-model="visibleColumns.size" class="fm-column-check" />
              <span>大小</span>
            </label>
            <label for="sftp-column-modified">
              <Checkbox id="sftp-column-modified" v-model="visibleColumns.modified" class="fm-column-check" />
              <span>修改时间</span>
            </label>
            <label for="sftp-column-permissions">
              <Checkbox id="sftp-column-permissions" v-model="visibleColumns.permissions" class="fm-column-check" />
              <span>权限</span>
            </label>
            <label for="sftp-column-owner">
              <Checkbox id="sftp-column-owner" v-model="visibleColumns.ownerGroup" class="fm-column-check" />
              <span>所有者</span>
            </label>
          </div>
        </div>
        <IconButton :icon="X" size="sm" aria-label="关闭面板" :action="handleClosePanel" />
      </div>
      <Input v-model="currentPath" @keyup.enter="manualRefresh" aria-label="远程目录路径" size="sm" class="fm-path font-mono" />
    </div>

    <ContextMenu :key="props.sessionId || 'sftp-context-menu'">
      <ContextMenuTrigger as-child>
        <div class="fm-content" ref="viewportRef" @contextmenu.capture="prepareContextMenu">
          <div v-if="!connected" class="fm-state">
            <div>{{ initializing ? '正在连接 SFTP...' : (netError || '暂无连接') }}</div>
            <Button v-if="!initializing && activeSessionStatus === 'connected'" size="sm" variant="outline" @click="retryConnection">重新连接</Button>
          </div>

          <div v-else class="fm-table">
            <div class="fm-table-header">
              <div class="fm-grid" :style="{ gridTemplateColumns: fileListColumns }">
                <div class="fm-cell fm-head">文件名</div>
                <div v-if="renderedColumns.size" class="fm-cell fm-head align-right">大小</div>
                <div v-if="renderedColumns.modified" class="fm-cell fm-head">修改时间</div>
                <div v-if="renderedColumns.permissions" class="fm-cell fm-head">权限</div>
                <div v-if="renderedColumns.ownerGroup" class="fm-cell fm-head">用户/组</div>
              </div>
            </div>

            <div class="fm-table-body" ref="bodyScrollRef" tabindex="0" role="listbox" aria-label="远程文件" aria-multiselectable="true"
              :aria-activedescendant="focusedFileIndex >= 0 ? `sftp-file-${focusedFileIndex}` : undefined"
              @keydown="handleFileListKeydown" @scroll="handleBodyScroll">
              <div v-if="navigatingDir || (directory.loading.value && listItems.length === 0)" class="fm-nav-loading-mask">
                <LoadingSpinner tip="正在加载目录..." />
              </div>
              <div v-else-if="netError" class="fm-list-state fm-list-error" role="alert">{{ netError }} <Button size="sm" variant="outline" @click="manualRefresh">重试</Button></div>
              <div v-else-if="!directory.loading.value && listItems.length === 0" class="fm-list-state">目录为空</div>
              <div class="fm-body-inner" :style="{ height: listVirtual.totalHeight.value + 'px' }">
                <div class="fm-virtual" :style="{ transform: `translateY(${listVirtual.translateY.value}px)` }">
                  <div v-for="row in visibleRows"
                    :key="row.item.__draftFolder ? '__draft-folder-row' : (row.item.name + '-' + row.index)"
                    :class="rowClass(row.item)" :style="{ gridTemplateColumns: fileListColumns }"
                    :id="`sftp-file-${row.index}`" role="option" :aria-selected="selection.isSelected(row.item)"
                    :data-sftp-context-index="row.index"
                    :data-sftp-drop-path="dropTargetPathForRecord(row.item) || null"
                    @pointerenter="(event) => showRowTooltip(event, row.item)"
                    @pointerleave="hideRowTooltip"
                    @pointerdown="(event) => handleRowPointerDown(event, row.item)"
                    @pointermove="onFilePointerMove"
                    @pointerup="onFilePointerEnd"
                    @pointercancel="(event) => { hideRowTooltip(); onFilePointerEnd(event) }"
                    @lostpointercapture="onFilePointerEnd"
                    @click="(e) => handleRowClick(row.item, row.index, e)"
                    @dblclick="() => handleRowDoubleClick(row.item)">
                    <div class="fm-cell">
                      <div class="fm-file-name">
                        <FileIcon :name="row.item.name" :path="joinRemotePath(currentPath, row.item.name)"
                          :is-directory="!!row.item.is_dir" :expanded="false" :size="16" />
                        <template v-if="row.item.__draftFolder">
                          <input :ref="setDraftFolderInputRef" v-model="draftFolderName" class="fm-inline-create-input"
                            type="text" spellcheck="false" maxlength="255" aria-label="新建文件夹名称"
                            @click.stop @keydown="onDraftFolderKeydown"
                            @blur="() => submitCreateFolderDraft({ cancelIfEmpty: true })" />
                        </template>
                        <span v-else class="fm-file-label">{{ row.item.__parent ? '..' : row.item.name }}</span>
                      </div>
                    </div>
                    <div v-if="renderedColumns.size" class="fm-cell align-right">
                      {{ row.item.__draftFolder ? '' : formatEntrySize(row.item) }}
                    </div>
                    <div v-if="renderedColumns.modified" class="fm-cell fm-modified">
                      {{ row.item.__draftFolder ? '' : localTime(row.item) }}
                    </div>
                    <div v-if="renderedColumns.permissions" class="fm-cell fm-mono">
                      {{ row.item.__draftFolder ? '' : permissionText(row.item) }}
                    </div>
                    <div v-if="renderedColumns.ownerGroup" class="fm-cell">
                      {{ row.item.__draftFolder ? '' : ((row.item.owner || '-') + '/' + (row.item.group || '-')) }}
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent v-if="ctxRecord">
        <ContextMenuItem :disabled="isContextActionDisabled('edit', ctxRecord)"
          @select="runContextAction('edit', ctxRecord)">编辑</ContextMenuItem>
        <ContextMenuItem :disabled="isContextActionDisabled('download', ctxRecord)"
          @select="runContextAction('download', ctxRecord)">下载</ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem :disabled="isContextActionDisabled('upload', ctxRecord)"
          @select="runContextAction('upload', ctxRecord)">上传</ContextMenuItem>
        <ContextMenuItem :disabled="isContextActionDisabled('mkdir', ctxRecord)"
          @select="runContextAction('mkdir', ctxRecord)">新建文件夹</ContextMenuItem>
        <ContextMenuItem :disabled="isContextActionDisabled('refresh', ctxRecord)"
          @select="runContextAction('refresh', ctxRecord)">刷新</ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem :disabled="isContextActionDisabled('prop', ctxRecord)"
          @select="runContextAction('prop', ctxRecord)">属性</ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>

    <div class="fm-selection-status" aria-live="polite">{{ directory.items.value.length }} 项 · 已选 {{ selectedRecords.length }} 项</div>

    <Teleport to="body">
      <div ref="rowTooltipRef" class="fm-row-tooltip" role="tooltip" aria-hidden="true">
        <strong ref="rowTooltipNameRef"></strong>
        <span ref="rowTooltipMetaRef"></span>
      </div>
    </Teleport>

    <Dialog :open="editorVisible" @update:open="(v) => { if (!v) handleEditorModalCancel(); }">
      <DialogContent :show-close-button="false"
        class="sftp-editor-dialog !max-w-[96vw] !w-[min(1120px,96vw)] !gap-0 !p-0 !bg-[var(--app-bg-dialog)]"
        @open-auto-focus="handleEditorOpenAutoFocus">
        <DialogHeader class="sr-only">
          <DialogTitle>{{ editorFilePath || '远程文件编辑' }}
          </DialogTitle>
        </DialogHeader>
        <div class="editor-shell">
          <div class="editor-toolbar">
            <div class="editor-title-block">
              <TooltipHint :text="editorFilePath || '远程文件编辑'">
                <div class="editor-modal-title">
                  {{ editorFilePath || '远程文件编辑' }}
                </div>
              </TooltipHint>
            </div>
            <div class="editor-toolbar-meta">
              <span class="editor-chip" v-if="editorReadonly">只读</span>
              <span class="editor-chip editor-chip-muted" v-if="plainEditor && editorLanguage !== 'plaintext'">已暂停语法高亮</span>
              <span class="editor-chip editor-chip-warning" v-if="editorDirty">未保存</span>
              <span class="editor-chip editor-chip-muted" v-if="editorSaving">保存中</span>
              <span class="editor-chip editor-chip-warning" v-if="editorConnectionLost">连接已断开，内容已保留</span>
              <span class="editor-chip editor-chip-muted" v-if="editorReadFallback">保护模式</span>
            </div>
            <div class="editor-toolbar-actions">
              <IconButton :icon="RotateCcw" size="sm" aria-label="还原到上次保存内容"
                :disabled="!editorDirty || editorSaving || editorReadonly || editorLoading"
                :action="restoreEditorContent" />
              <IconButton :icon="SaveIcon" size="sm" :aria-label="editorSaving ? '保存中' : '保存文件'"
                :disabled="!editorCanSave" :action="() => saveEditor()" />
              <IconButton :icon="X" size="sm" aria-label="关闭编辑弹窗" :action="handleEditorModalCancel" />
            </div>
          </div>
          <div v-if="editorLoading" class="big-file-loading">正在读取文件...</div>
          <div v-show="!editorLoading" class="editor-surface">
            <CodeEditor v-if="editorVisible" :key="editorOpenRequestId" ref="editorRef"
              :model-value="editorContent" :language="editorLanguage" :plain="plainEditor"
              :readonly="editorLoading || editorReadonly || editorSaving" class="editor-ace"
              @dirty-change="handleEditorDirtyChange" @cursor-change="handleEditorCursorChange"
              @ready="handleEditorReady" @save="saveEditor" />
          </div>
          <EditorStatusBar ref="editorStatusRef" :meta="editorMeta" :language="editorLanguage"
            :encoding="editorEncoding" :line-ending="editorLineEnding" :readonly="editorReadonly" />
        </div>
      </DialogContent>
    </Dialog>

    <Dialog :open="editorCloseConfirmVisible" @update:open="(v) => { if (!v) cancelEditorCloseConfirm(); }">
      <DialogContent class="max-w-md !bg-[var(--app-bg-dialog)]">
        <div class="editor-confirm-shell">
          <div class="editor-confirm-title">关闭未保存编辑？</div>
          <div class="editor-confirm-text">当前文件仍有未保存改动。关闭后，本次编辑内容将丢失。</div>
          <div class="editor-confirm-actions">
            <Button variant="ghost" @click="cancelEditorCloseConfirm">继续编辑</Button>
            <Button variant="destructive" @click="confirmEditorClose">仍然关闭</Button>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  </div>
</template>

<style scoped>
.fm-table-body:focus-visible { outline: 1px solid var(--app-focus-border); outline-offset: -1px; }
.fm-panel-heading { display: flex; align-items: center; align-self: start; min-height: 28px; white-space: nowrap; }
.fm-panel-heading strong { font-size: 13px; }
.fm-selection-status { flex-shrink: 0; padding: 6px 10px; border-top: 1px solid var(--app-panel-divider); color: var(--app-text-muted); font-size: var(--app-font-caption-size); }
.file-manager {
  position: relative;
  display: flex;
  flex-direction: column;
  height: 100%;
  min-height: 0;
  min-width: 0;
  background: transparent;
}

.file-manager.is-native-drop-active {
  box-shadow: inset 0 0 0 2px color-mix(in srgb, var(--color-primary) 72%, transparent);
}

.fm-native-drop-banner {
  position: absolute;
  top: 44px;
  left: 50%;
  z-index: 20;
  display: flex;
  max-width: calc(100% - 32px);
  align-items: center;
  gap: 7px;
  padding: 7px 12px;
  border: 1px solid color-mix(in srgb, var(--color-primary) 58%, transparent);
  border-radius: var(--niri-radius-control, 8px);
  background: color-mix(in srgb, var(--app-bg-dialog) 92%, var(--color-primary) 8%);
  color: var(--app-text);
  box-shadow: var(--niri-shadow-dialog);
  font-size: 12px;
  pointer-events: none;
  transform: translateX(-50%);
}

.fm-address {
  flex-shrink: 0;
  padding: 8px;
}

.fm-address-row {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  align-items: center;
  gap: 4px 8px;
  background: transparent;
}

.fm-address-row::before {
  content: '';
  grid-column: 1 / -1;
  grid-row: 2;
  border-bottom: 1px solid var(--app-panel-divider);
}

.fm-address-row > .fm-panel-heading,
.fm-address-row > .fm-actions {
  grid-row: 1;
}

.fm-path {
  grid-column: 1 / -1;
  grid-row: 3;
  width: 100%;
  min-width: 0;
}

.fm-actions {
  display: flex;
  min-width: 0;
  gap: 4px;
  align-items: center;
  justify-content: flex-end;
  flex-wrap: wrap;
}

.fm-column-options {
  position: relative;
  display: flex;
  align-items: center;
}

.fm-column-menu {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 30;
  display: flex;
  width: 156px;
  flex-direction: column;
  gap: 7px;
  padding: 10px;
  border: 1px solid var(--app-border-shadow);
  border-radius: 8px;
  background: color-mix(in srgb, var(--app-bg-dialog) 96%, transparent);
  box-shadow: var(--niri-shadow-dialog);
  color: var(--app-text);
  font-size: 11px;
}

.fm-column-menu strong {
  font-size: 11px;
}

.fm-column-menu label {
  display: flex;
  min-height: 20px;
  align-items: center;
  gap: 6px;
  line-height: var(--app-line-height-ui);
  cursor: pointer;
}

.fm-column-menu .fm-column-check {
  width: 13px;
  height: 13px;
  border-radius: 3px;
}

.fm-column-menu .fm-column-check :deep(svg) {
  width: 10px;
  height: 10px;
}

.fm-actions {
  display: flex;
  gap: 4px;
}

.fm-row-tooltip {
  position: fixed;
  top: 0;
  left: 0;
  z-index: 3200;
  display: flex;
  max-width: min(560px, calc(100vw - 16px));
  flex-direction: column;
  gap: 2px;
  padding: 6px 9px;
  border: 1px solid var(--app-border-shadow);
  border-radius: var(--niri-radius-sm, 4px);
  background: var(--app-bg-dialog);
  box-shadow: var(--niri-shadow-dialog);
  color: var(--app-text);
  font-family: var(--app-font-family);
  line-height: 1.35;
  opacity: 0;
  visibility: hidden;
  pointer-events: none;
  contain: layout paint style;
  transform: translate3d(-10000px, -10000px, 0);
}

.fm-row-tooltip.is-visible {
  opacity: 1;
  visibility: visible;
}

.fm-row-tooltip strong,
.fm-row-tooltip span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.fm-row-tooltip strong {
  font-size: 12px;
}

.fm-row-tooltip span {
  color: var(--app-text-secondary);
  font-size: 11px;
}

.fm-actions :deep(.icon-button) {
  --icon-btn-size: 28px;
  --icon-btn-color: color-mix(in srgb, var(--app-text) 70%, transparent);
  --icon-btn-hover-color: var(--app-text);
  --icon-btn-hover-bg: color-mix(in srgb, var(--app-text) 8%, transparent);
  --icon-btn-active-bg: color-mix(in srgb, var(--color-primary) 16%, transparent);
  --icon-btn-active-color: var(--app-text);
  border-radius: 7px;
  box-shadow: none;
}

.fm-actions :deep(.icon-button:focus-visible) {
  box-shadow: var(--app-focus-shadow);
}

.fm-actions :deep(.ant-btn) {
  width: 24px;
  min-width: 24px;
  height: 24px;
  padding: 0;
  color: color-mix(in srgb, var(--app-text) 82%, transparent);
  border: 1px solid transparent;
  border-radius: 6px;
  cursor: pointer;
  background: transparent !important;
  box-shadow: none !important;
}

.fm-actions :deep(.ant-btn-default),
.fm-actions :deep(.ant-btn-text) {
  background: transparent !important;
  box-shadow: none !important;
  border: 1px solid transparent !important;
}

.fm-actions :deep(.ant-btn::before) {
  display: none !important;
}

.fm-actions :deep(.ant-btn:hover),
.fm-actions :deep(.ant-btn:focus),
.fm-actions :deep(.ant-btn:active) {
  color: var(--app-text) !important;
  border-color: color-mix(in srgb, var(--app-text) 18%, transparent) !important;
  background: color-mix(in srgb, var(--app-text) 8%, transparent) !important;
  box-shadow: none !important;
}

.fm-content {
  flex: 1;
  min-height: 0;
  margin: 0 8px 8px;
  display: flex;
  background: transparent;
}

.fm-state {
  margin: auto;
  width: min(260px, 100%);
  min-width: 0;
  box-sizing: border-box;
  min-height: 92px;
  justify-content: center;
  display: flex;
  flex-direction: column;
  gap: 8px;
  align-items: center;
  border: 1px solid color-mix(in srgb, var(--app-border-light) 62%, transparent);
  border-radius: var(--niri-radius-lg, 14px);
  background: color-mix(in srgb, var(--app-bg-dialog) 30%, transparent);
  color: color-mix(in srgb, var(--app-text) 88%, transparent);
  font-weight: 650;
  backdrop-filter: blur(8px) saturate(110%);
  -webkit-backdrop-filter: blur(8px) saturate(110%);
}

.fm-table {
  width: 100%;
  display: flex;
  flex-direction: column;
  min-height: 0;
}

.fm-table-header {
  overflow: hidden;
  border-bottom: 1px solid var(--app-panel-divider);
  background: transparent;
}

.fm-grid,
.fm-row {
  display: grid;
  align-items: center;
  width: 100%;
}

.fm-head {
  color: var(--app-text);
  font-size: 13px;
  font-weight: 500;
  height: 28px;
}

.fm-table-body {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  overflow-x: hidden;
  background: transparent;
  scrollbar-width: thin;
  scrollbar-color: var(--app-btn-border) transparent;
}

.fm-list-state {
  position: absolute;
  inset: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
  color: var(--app-text-secondary);
  text-align: center;
  pointer-events: none;
}

.fm-list-error {
  color: var(--app-status-error, #ef4444);
}

.fm-nav-loading-mask {
  position: absolute;
  inset: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  justify-content: center;
  background: color-mix(in srgb, var(--app-bg-dialog) 34%, transparent);
  backdrop-filter: blur(4px);
  pointer-events: all;
}

.fm-body-inner {
  position: relative;
  width: 100%;
}

.fm-virtual {
  position: absolute;
  left: 0;
  right: 0;
  top: 0;
}

.fm-row {
  height: 32px;
  border-bottom: none;
  cursor: default;
  user-select: none;
  color: var(--app-input-text);
  font-size: 13px;
}

.fm-row:hover {
  background: color-mix(in srgb, var(--app-text) 7%, transparent);
  color: var(--app-text);
}

.fm-row-draft {
  background: color-mix(in srgb, var(--app-selection-bg) 68%, transparent);
}

.fm-row-draft:hover {
  background: color-mix(in srgb, var(--app-selection-bg) 78%, transparent);
}

.fm-row-selected {
  background: var(--app-selection-bg);
  color: var(--app-selection-text);
}

.fm-row-selected:hover {
  background: var(--app-selection-bg);
  color: var(--app-selection-text);
}

.fm-row-native-drop-target,
.fm-row-native-drop-target:hover {
  background: color-mix(in srgb, var(--color-primary) 24%, var(--app-selection-bg));
  color: var(--app-text);
  box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--color-primary) 68%, transparent);
}

.fm-row-disabled {
  opacity: .5;
}

.fm-row-parent {
  font-weight: 600;
}

.fm-cell {
  height: 32px;
  display: flex;
  align-items: center;
  padding: 0 8px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  min-width: 0;
}

.fm-row,
.fm-cell {
  transition: none;
}

.fm-mono {
  font-family: var(--font-mono);
}

.fm-modified {
  color: var(--app-text-secondary);
  font-size: var(--app-font-caption-size);
  font-variant-numeric: tabular-nums;
}

.align-right {
  justify-content: flex-end;
}

.fm-file-name {
  display: flex;
  width: 100%;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.fm-inline-create-input {
  width: 100%;
  min-width: 0;
  height: 26px;
  line-height: var(--app-line-height-ui);
  border: 1px solid color-mix(in srgb, var(--app-selection-bg) 72%, var(--app-border-shadow));
  border-radius: 6px;
  background: color-mix(in srgb, var(--app-input-bg) 92%, var(--app-bg-dialog));
  color: var(--app-text);
  padding: 0 8px;
  outline: none;
  box-shadow: 0 0 0 1px color-mix(in srgb, var(--app-selection-bg) 18%, transparent);
}

.fm-inline-create-input:focus {
  border-color: color-mix(in srgb, var(--color-primary) 82%, white);
  box-shadow: 0 0 0 3px color-mix(in srgb, var(--color-primary) 18%, transparent);
}

.fm-file-label {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.big-file-loading {
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--app-text-muted);
  font-size: 14px;
}

.editor-shell {
  height: min(76vh, 760px);
  min-height: min(620px, calc(100dvh - 36px));
  display: flex;
  flex-direction: column;
  gap: 0;
  padding: 0;
  overflow: hidden;
  contain: layout paint;
}

.editor-toolbar {
  min-height: 42px;
  padding: 6px 10px 6px 12px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
  border-bottom: 1px solid var(--app-border-shadow, rgba(255, 255, 255, 0.08));
  font-family: var(--app-font-family);
  background: color-mix(in srgb, var(--app-bg-dialog) 96%, var(--app-text));
}

.editor-title-block {
  min-width: 0;
  flex: 1 1 180px;
}

.editor-toolbar-meta,
.editor-toolbar-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.editor-toolbar-meta {
  flex: 0 1 auto;
  min-width: 0;
  flex-wrap: wrap;
  justify-content: flex-end;
}

.editor-toolbar-actions {
  flex: 0 0 auto;
  margin-left: 4px;
}

.editor-surface {
  flex: 1;
  min-height: 0;
  overflow: hidden;
}

.editor-ace {
  height: 100%;
}

.editor-ace :deep(.ace_editor) {
  background: var(--app-bg-dialog) !important;
}

.editor-ace :deep(.ace_gutter) {
  background: color-mix(in srgb, var(--app-bg-dialog) 96%, var(--app-text)) !important;
  color: var(--app-text-muted) !important;
}

.editor-ace :deep(.ace_gutter-active-line) {
  background: color-mix(in srgb, var(--app-text) 4%, transparent) !important;
}

.editor-ace :deep(.ace_scroller) {
  background: var(--app-bg-dialog) !important;
}

.editor-ace :deep(.ace_scrollbar-v) {
  background-color: var(--app-bg-dialog) !important;
}

.editor-ace :deep(.ace_scrollbar-h) {
  background-color: var(--app-bg-dialog) !important;
}

.editor-ace :deep(.ace_scroller::-webkit-scrollbar-corner) {
  background: var(--app-bg-dialog) !important;
}

.editor-modal-title {
  color: var(--app-text);
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.editor-chip,
.editor-tip,
.editor-meta-item {
  display: inline-flex;
  align-items: center;
  min-height: 24px;
  padding: 0 8px;
  border-radius: var(--niri-radius-sm, 4px);
  background: color-mix(in srgb, var(--app-text-muted, #ABB2BF) 10%, transparent);
  color: var(--app-text-muted);
  font-size: 11px;
}

.editor-chip {
  color: var(--app-text);
}

.editor-chip-warning {
  background: color-mix(in srgb, var(--color-warning) 18%, transparent);
  color: var(--color-warning);
}

.editor-chip-muted {
  background: color-mix(in srgb, var(--app-text-muted) 18%, transparent);
  color: var(--app-text-muted);
}

.editor-confirm-danger {
  border-radius: var(--niri-radius-md, 8px);
}

.editor-confirm-shell {
  display: flex;
  flex-direction: column;
  gap: 14px;
  padding: 4px 2px;
  color: var(--app-text);
  font-family: var(--app-font-family);
}

.editor-confirm-title {
  font-size: 16px;
  font-weight: 700;
}

.editor-confirm-text {
  color: var(--app-text-muted);
  font-size: 13px;
  line-height: 1.6;
}

.editor-confirm-actions {
  display: flex;
  justify-content: flex-end;
  gap: 10px;
}

/* removed local scrollbar rule to allow global scrollbar styling */
</style>

<!-- Portal-rendered dialog overrides (unscoped — must reach teleported shadcn DialogContent) -->
<style>
/* Editor dialog — border & shadow to match app theme */
[data-slot="dialog-content"].sftp-editor-dialog {
  border: 1px solid var(--app-border-shadow, rgba(255, 255, 255, 0.08));
  box-shadow: var(--niri-shadow-dialog);
}
</style>
