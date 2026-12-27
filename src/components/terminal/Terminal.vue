<script setup>
import Button from '@/components/ui/button/Button.vue';
import ContextMenu from '@/components/ui/context-menu/ContextMenu.vue';
import ContextMenuContent from '@/components/ui/context-menu/ContextMenuContent.vue';
import ContextMenuItem from '@/components/ui/context-menu/ContextMenuItem.vue';
import ContextMenuSeparator from '@/components/ui/context-menu/ContextMenuSeparator.vue';
import ContextMenuTrigger from '@/components/ui/context-menu/ContextMenuTrigger.vue';
import Dialog from '@/components/ui/dialog/Dialog.vue';
import DialogContent from '@/components/ui/dialog/DialogContent.vue';
import DialogFooter from '@/components/ui/dialog/DialogFooter.vue';
import DialogHeader from '@/components/ui/dialog/DialogHeader.vue';
import DialogTitle from '@/components/ui/dialog/DialogTitle.vue';
import Input from '@/components/ui/input/Input.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import { toast } from '@/composables/useToast';
import { open, save } from '@tauri-apps/plugin-dialog';
import { FitAddon } from '@xterm/addon-fit';
import { describeLargeTerminalPaste } from '@/utils/terminalPaste';
import { buildTerminalContext, supportsTerminalTextContext } from '@/utils/aiContext';
import { captureTerminalSnapshot } from '@/utils/terminalContextSnapshot';
import { registerTerminalContextReader } from '@/utils/terminalContextReaders';
import { TerminalSearch } from '@/utils/terminalSearch';
import { SemanticHighlightAddon } from '@/utils/terminalSemanticHighlight';
import { attachTerminalOutput, createTerminalOutput } from '@/utils/terminalOutput';
import { Unicode11Addon } from '@xterm/addon-unicode11';
import { WebLinksAddon } from '@xterm/addon-web-links';
import { Terminal } from '@xterm/xterm';
import {
  CaseSensitive,
  ChevronDown,
  ChevronUp,
  Regex,
  Search,
  WholeWord,
  X
} from '@lucide/vue';
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useTheme } from '@/composables/useTheme';
import { useCommandHistoryStore } from '@/stores/commandHistory';
import { canExecuteKnowledge, parameterNames, resolveTemplate } from '@/utils/knowledgeTemplate';
import IconButton from '@/components/common/IconButton.vue';
import { BookmarkPlus } from '@lucide/vue';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { useSecurityStore } from '@/stores/security';
import { useSshStore } from '@/stores/ssh';
import { useTransfersStore } from '@/stores/transfers';
import { invokeCommand, listenEvent, isTauriRuntime } from '@/utils/ipc';
import { getPreferenceDefaults, loadPreference } from '@/utils/preferences';
import { findMatchedCommandInPayload } from '@/utils/sensitiveCommand';
import { getSessionSyncBadgeState, SYNC_INPUT_CHANNELS_STORAGE_KEY } from '@/utils/syncInputChannels';
import {
  buildTerminalLineReplacementPayload,
  createTerminalInputState,
  isRecordableCommandHistory,
  isTerminalHistoryNavigation,
  isTerminalProtocolReport,
  readAnchoredTerminalInput,
  readTerminalLogicalLine,
  replaceTerminalInputState,
  updateTerminalInputState,
} from '@/utils/terminalCommandHistory';
import { buildTerminalFontFamily, getTerminalSemanticColors, getTerminalTheme, loadTerminalThemeSettings } from '@/utils/terminalTheme';

const props = defineProps({
  sessionId: {
    type: String,
    required: true
  },
  active: {
    type: Boolean,
    default: true
  },
  focused: {
    type: Boolean,
    default: true
  }
});

const terminalWrapperRef = ref(null);
const terminalContainer = ref(null);
const contextMenuOpen = ref(false);
let unregisterContextReader;
const reconnectingAfterDisconnect = ref(false);
const reconnectPromptShown = ref(false);
const sshStore = useSshStore();
const transferStore = useTransfersStore();
const commandHistoryStore = useCommandHistoryStore();
const commandKnowledgeStore = useCommandKnowledgeStore();
const securityStore = useSecurityStore();
const { isDark } = useTheme();
const QUICK_HINT_MAX_ITEMS = 24;
const QUICK_HINT_PANEL_MAX_HEIGHT_PX = 200;
const QUICK_HINT_PANEL_MIN_WIDTH_PX = 390;
const QUICK_HINT_PANEL_MARGIN_PX = 10;
const QUICK_HINT_PANEL_GAP_PX = 8;
const QUICK_HINT_HOLD_MS = 150;
const SHELL_ECHO_TIMEOUT_MS = 1000;
const HISTORY_ECHO_TIMEOUT_MS = 10000;
const defaultKeybindings = getPreferenceDefaults('keybindings');
const quickHintActivateBinding = ref(defaultKeybindings.selectTerminalSuggestion || 'Alt+ArrowDown');
const quickHintActivateLabel = computed(() => String(quickHintActivateBinding.value || '')
  .replace(/ArrowDown/gi, '↓')
  .replace(/ArrowUp/gi, '↑')
  .replace(/ArrowLeft/gi, '←')
  .replace(/ArrowRight/gi, '→'));

const refreshQuickHintActivateBinding = () => {
  try {
    const keybindings = loadPreference('keybindings');
    quickHintActivateBinding.value = String(
      keybindings.selectTerminalSuggestion ?? defaultKeybindings.selectTerminalSuggestion ?? ''
    ).trim();
  } catch (error) {
    quickHintActivateBinding.value = defaultKeybindings.selectTerminalSuggestion || 'Alt+ArrowDown';
  }
};
refreshQuickHintActivateBinding();
// --- Security Interceptor ---
const securityModalVisible = ref(false);
const blockedCommandContent = ref('');
const blockedCommandSeverity = ref('warning');
const blockedCommandUnverified = ref(false);
const pendingData = ref(null);
let pendingHistorySnapshot = null;
const confirmPassword = ref('');
const currentInputState = ref(createTerminalInputState());
const currentInputBuffer = computed(() => currentInputState.value.text);
let inputLineAnchor = null;
let lastSubmittedLine = null;
let lastVerifiedHistoryLine = null;
const quickHintVisible = ref(false);
const quickHintPending = ref(false);
const quickHintItems = ref([]);
const quickHintSelectedIndex = ref(0);
const quickHintFocused = ref(false);
const quickHintPanelRef = ref(null);
const quickHintPanelStyle = ref({});
let quickHintDismissedInput = '';
let quickHintHistoryNavigation = false;
let quickHintQuery = '';
let displayedQuickHintQuery = '';
let pendingKnowledgeUsageId = '';
const SERIAL_RECEIVE_VISIBLE_KEY_PREFIX = 'serial-receive-visible-v1:';
const SERIAL_CAPTURE_MAX_CHARS = 5 * 1024 * 1024;
const SERIAL_SAVE_IPC_CHUNK_BYTES = 128 * 1024;
const knowledgeSensitiveRules = computed(() => commandKnowledgeStore.sensitiveRules || []);

const resetCurrentInputState = () => {
  currentInputState.value = createTerminalInputState();
  inputLineAnchor?.marker.dispose();
  inputLineAnchor = null;
  quickHintHistoryNavigation = false;
  quickHintDismissedInput = '';
  cancelShellCompletionSync();
};

const captureInputLinePrefix = () => {
  if (inputLineAnchor && !inputLineAnchor.marker.isDisposed) return;
  const buffer = term?.buffer?.active;
  const line = readTerminalLogicalLine(buffer, term?.cols);
  if (!line?.beforeCursor) return;
  // The previous command can still be on screen when the next input arrives.
  if (lastSubmittedLine?.marker.line === line.startRow) return;
  const marker = term.registerMarker(line.startRow - buffer.baseY - buffer.cursorY);
  if (marker) inputLineAnchor = { prefix: line.beforeCursor, marker };
};

const syncBadgeState = ref({
  visible: false,
  channelId: '',
  channelName: '',
  connectedCount: 0,
  isPrimary: false,
  sourceMode: 'all',
  sendMode: 'realtime',
  broadcastEnabled: false,
});
const nonPrimaryInputWarnAt = ref(0);
const openSyncSettings = () => window.dispatchEvent(new CustomEvent('app:open-sync-input'));
const pauseSyncChannel = () => window.dispatchEvent(new CustomEvent('app:pause-sync-channel', {
  detail: { channelId: syncBadgeState.value.channelId },
}));
let terminalWriteErrorToastAt = 0;
const serialReceiveVisible = ref(true);
const serialRawReceiveChunks = ref([]);
const serialIoLogChunks = ref([]);
const serialPanelVisible = ref(true);
const serialPanelRef = ref(null);
const serialDisplayMode = ref('ascii');
const serialSendMode = ref('text');
const serialSendText = ref('');
const serialSendLineEnding = ref('none');
const serialPeriodicInterval = ref(1000);
const serialPeriodicSending = ref(false);
const serialPeriodicStarting = ref(false);
const serialDtrEnabled = ref(false);
const serialRtsEnabled = ref(false);
const serialBreakEnabled = ref(false);
const createSerialStatus = () => ({
  rxBytes: 0,
  txBytes: 0,
  rxRate: 0,
  txRate: 0,
  cts: null,
  dsr: null,
  ri: null,
  dcd: null,
  capturing: false,
  sendingFile: false
});
const serialStatus = ref(createSerialStatus());
let serialRawReceiveBytes = 0;
let serialIoLogChars = 0;
let serialPendingReceiveLogBytes = 0;
let serialRawCaptureTruncated = false;
let serialIoLogTruncated = false;
let serialHexColumn = 0;
let serialReceivePendingCr = false;
let serialReceivePendingCrTimer = null;
let serialPeriodicTimer = null;
let serialPeriodicWritePending = false;
let serialPeriodicGeneration = 0;
let serialAutoReconnectTimer = null;
let serialAutoReconnectAttempt = 0;
const serialTextEncoder = new TextEncoder();

const currentSession = computed(() => sshStore.sessions.find(s => s.id === props.sessionId) || null);
const sessionName = computed(() => currentSession.value?.name || 'Unknown');
const isSerialSession = computed(() => String(currentSession.value?.config?.protocol || '').toLowerCase() === 'serial');
const serialReady = computed(() => currentSession.value?.status === 'connected');
const serialCommandsDisabled = computed(() => !serialReady.value || serialStatus.value.sendingFile);
const isLocalSession = computed(() => String(currentSession.value?.config?.protocol || '').toLowerCase() === 'local');
const canShareContext = computed(() => !!currentSession.value && supportsTerminalTextContext(currentSession.value.config?.protocol));
function terminalContextSource() {
  const source = currentSession.value;
  return { id: props.sessionId, name: source?.name, protocol: source?.config?.protocol,
    shell: source?.config?.local_shell_name || source?.config?.local_profile };
}
const serialLocalEchoEnabled = computed(() => currentSession.value?.config?.serial_local_echo === true);
const serialReceiveLineEnding = computed(() => String(
  currentSession.value?.config?.serial_receive_line_ending || 'none'
).toLowerCase());
const terminalTransferOwned = computed(() => transferStore.isTerminalOwned(props.sessionId));

const serialPreferenceKey = () => {
  const config = currentSession.value?.config || {};
  const stableKey = config.id || config.serial_path || props.sessionId;
  return `${SERIAL_RECEIVE_VISIBLE_KEY_PREFIX}${stableKey}`;
};

const loadSerialReceivePreference = () => {
  if (!isSerialSession.value) return;
  try {
    serialReceiveVisible.value = localStorage.getItem(serialPreferenceKey()) !== '0';
  } catch {
    serialReceiveVisible.value = true;
  }
};

const persistSerialReceivePreference = () => {
  if (!isSerialSession.value) return;
  try {
    localStorage.setItem(serialPreferenceKey(), serialReceiveVisible.value ? '1' : '0');
  } catch { /* ignore */ }
};

const appendLimitedSerialText = (chunksRef, text, sizeGetter, sizeSetter) => {
  if (!text) return false;
  if (text.length >= SERIAL_CAPTURE_MAX_CHARS) {
    chunksRef.value = [text.slice(-SERIAL_CAPTURE_MAX_CHARS)];
    sizeSetter(SERIAL_CAPTURE_MAX_CHARS);
    return true;
  }
  let truncated = false;
  chunksRef.value.push(text);
  sizeSetter(sizeGetter() + text.length);
  while (sizeGetter() > SERIAL_CAPTURE_MAX_CHARS && chunksRef.value.length > 1) {
    const removed = chunksRef.value.shift() || '';
    sizeSetter(Math.max(0, sizeGetter() - removed.length));
    truncated = true;
  }
  return truncated;
};

const appendLimitedSerialBytes = (chunksRef, bytes) => {
  if (!bytes?.length) return;
  const chunk = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
  chunksRef.value.push(chunk);
  serialRawReceiveBytes += chunk.length;
  while (serialRawReceiveBytes > SERIAL_CAPTURE_MAX_CHARS && chunksRef.value.length > 1) {
    const removed = chunksRef.value.shift();
    serialRawReceiveBytes = Math.max(0, serialRawReceiveBytes - (removed?.length || 0));
    serialRawCaptureTruncated = true;
  }
};

const padSerialTime = (value, width = 2) => String(value).padStart(width, '0');

const formatSerialLogTimestamp = (date = new Date()) => (
  `${date.getFullYear()}-${padSerialTime(date.getMonth() + 1)}-${padSerialTime(date.getDate())} `
  + `${padSerialTime(date.getHours())}:${padSerialTime(date.getMinutes())}:${padSerialTime(date.getSeconds())}.`
  + `${padSerialTime(date.getMilliseconds(), 3)}`
);

const appendSerialReceiveRaw = (bytes) => {
  appendLimitedSerialBytes(serialRawReceiveChunks, bytes);
};

const appendSerialIoLog = (direction, text, byteLength) => {
  const marker = direction === 'SEND' ? '>>>' : '<<<';
  const entry = `[${formatSerialLogTimestamp()}]# ${direction} ASCII/${byteLength} ${marker}\n${text}\n\n`;
  const truncated = appendLimitedSerialText(
    serialIoLogChunks,
    entry,
    () => serialIoLogChars,
    (value) => { serialIoLogChars = value; }
  );
  if (truncated) serialIoLogTruncated = true;
};

const recordSerialReceive = (text, byteLength, rawBytes = null) => {
  if (!isSerialSession.value) return;
  const bytes = rawBytes || (text ? serialTextEncoder.encode(text) : null);
  if (bytes?.length) appendSerialReceiveRaw(bytes);
  serialPendingReceiveLogBytes += Math.max(0, Number(byteLength) || 0);
  if (text) {
    appendSerialIoLog('RECV', text, serialPendingReceiveLogBytes);
    serialPendingReceiveLogBytes = 0;
  }
};

const serialBytesToHex = (bytes) => Array.from(bytes || [])
  .map((byte) => Number(byte).toString(16).padStart(2, '0').toUpperCase())
  .join(' ');

const recordSerialSend = (text, byteLength = serialTextEncoder.encode(text).length, rawBytes = null) => {
  if (!isSerialSession.value || (!text && !rawBytes?.length)) return;
  appendSerialIoLog('SEND', text || `[HEX] ${serialBytesToHex(rawBytes)}`, byteLength);
};

const formatSerialHex = (bytes) => {
  let output = '';
  for (const byte of bytes || []) {
    if (serialHexColumn > 0) output += ' ';
    output += Number(byte).toString(16).padStart(2, '0').toUpperCase();
    serialHexColumn += 1;
    if (serialHexColumn >= 16) {
      output += '\r\n';
      serialHexColumn = 0;
    }
  }
  return output;
};

const clearSerialPendingCr = () => {
  if (serialReceivePendingCrTimer) clearTimeout(serialReceivePendingCrTimer);
  serialReceivePendingCrTimer = null;
  serialReceivePendingCr = false;
};

const flushSerialPendingCr = () => {
  if (!serialReceivePendingCr) return;
  clearSerialPendingCr();
  enqueueTerminalOutput('\r\n');
};

const normalizeSerialReceiveText = (text) => {
  const mode = serialReceiveLineEnding.value;
  if (mode === 'none') return text;
  if (mode === 'cr') return text.replace(/\r/g, '\r\n');
  if (mode === 'lf') return text.replace(/\n/g, '\r\n');
  if (mode !== 'auto') return text;

  if (serialReceivePendingCrTimer) clearTimeout(serialReceivePendingCrTimer);
  serialReceivePendingCrTimer = null;
  let value = `${serialReceivePendingCr ? '\r' : ''}${text}`;
  serialReceivePendingCr = value.endsWith('\r');
  if (serialReceivePendingCr) {
    value = value.slice(0, -1);
    serialReceivePendingCrTimer = setTimeout(() => {
      serialReceivePendingCrTimer = null;
      if (!serialReceivePendingCr) return;
      serialReceivePendingCr = false;
      enqueueTerminalOutput('\r\n');
    }, 30);
  }
  return value.replace(/\r\n|\r|\n/g, '\r\n');
};

const renderSerialReceive = (bytes, decoded) => (
  serialDisplayMode.value === 'hex'
    ? formatSerialHex(bytes)
    : normalizeSerialReceiveText(decoded)
);

const renderSerialLocalEcho = (bytes, decoded) => {
  if (!serialLocalEchoEnabled.value) return;
  const output = serialDisplayMode.value === 'hex'
    ? formatSerialHex(bytes)
    : decoded.replace(/\r\n|\r|\n/g, '\r\n');
  enqueueTerminalOutput(output);
};

const parseSerialHexInput = (value) => {
  const withoutPrefixes = String(value || '').replace(/0x/gi, '');
  const compact = withoutPrefixes.replace(/[\s,;:_-]+/g, '');
  if (!compact || /[^0-9a-f]/i.test(compact) || compact.length % 2 !== 0) {
    throw new Error('HEX 数据必须由完整字节组成，例如：01 03 00 00 00 02');
  }
  const bytes = [];
  for (let index = 0; index < compact.length; index += 2) {
    bytes.push(Number.parseInt(compact.slice(index, index + 2), 16));
  }
  return bytes;
};

const formatSerialByteCount = (value) => {
  const bytes = Math.max(0, Number(value) || 0);
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
};

const sendSerialPanelData = async () => {
  if (!isSerialSession.value) return;
  if (!serialReady.value) throw new Error('串口就绪后才能发送数据');
  if (!serialSendText.value) throw new Error('请输入要发送的数据');
  if (serialStatus.value.sendingFile) throw new Error('串口文件发送期间不能插入其他数据');
  if (serialSendMode.value === 'hex') {
    const bytes = parseSerialHexInput(serialSendText.value);
    await invokeCommand('serial_write_bytes', { sessionId: props.sessionId, data: bytes });
    return;
  }
  await invokeCommand('serial_write_text', {
    sessionId: props.sessionId,
    text: serialSendText.value,
    encoding: currentSession.value?.config?.encoding || 'UTF-8',
    lineEnding: serialSendLineEnding.value
  });
};

const handleSerialSendClick = async () => {
  try {
    await sendSerialPanelData();
  } catch (error) {
    toast.error(`发送失败：${error}`);
  }
};

const handleSerialSendShortcut = (event) => {
  if (event.isComposing) return;
  event.preventDefault();
  if (!event.repeat && !serialCommandsDisabled.value) void handleSerialSendClick();
};

watch(serialDisplayMode, () => {
  serialHexColumn = 0;
  clearSerialPendingCr();
});

const stopSerialPeriodicSend = () => {
  serialPeriodicGeneration += 1;
  if (serialPeriodicTimer) clearInterval(serialPeriodicTimer);
  serialPeriodicTimer = null;
  serialPeriodicSending.value = false;
  serialPeriodicStarting.value = false;
};

const toggleSerialPeriodicSend = async () => {
  if (serialPeriodicSending.value) {
    stopSerialPeriodicSend();
    return;
  }
  if (serialPeriodicStarting.value || serialCommandsDisabled.value) return;
  const interval = Math.max(20, Number(serialPeriodicInterval.value) || 1000);
  serialPeriodicInterval.value = interval;
  const generation = serialPeriodicGeneration;
  serialPeriodicStarting.value = true;
  try {
    await sendSerialPanelData();
    // 关闭或重连可能发生在首次发送完成之前，旧结果不能重新启动定时发送。
    if (generation !== serialPeriodicGeneration || terminalDisposed || !serialReady.value) return;
    serialPeriodicSending.value = true;
    serialPeriodicTimer = setInterval(() => {
      if (serialPeriodicWritePending) return;
      serialPeriodicWritePending = true;
      sendSerialPanelData()
        .catch((error) => {
          if (generation !== serialPeriodicGeneration) return;
          stopSerialPeriodicSend();
          toast.error(`周期发送已停止：${error}`);
        })
        .finally(() => { serialPeriodicWritePending = false; });
    }, interval);
  } catch (error) {
    if (generation === serialPeriodicGeneration) toast.error(`发送失败：${error}`);
  } finally {
    if (generation === serialPeriodicGeneration) serialPeriodicStarting.value = false;
  }
};

const sendSerialFile = async () => {
  if (serialStatus.value.sendingFile) {
    toast.info('已有串口文件正在发送');
    return;
  }
  const selected = await open({ multiple: false, directory: false });
  const path = selected?.path || selected;
  if (!path) return;
  try {
    await invokeCommand('serial_send_file', { sessionId: props.sessionId, path });
    serialStatus.value = { ...serialStatus.value, sendingFile: true };
    stopSerialPeriodicSend();
    toast.success('串口文件已开始发送');
  } catch (error) {
    toast.error(`文件发送失败：${error}`);
  }
};

const setSerialControlLine = async (line) => {
  const stateRef = line === 'dtr'
    ? serialDtrEnabled
    : line === 'rts'
      ? serialRtsEnabled
      : serialBreakEnabled;
  const next = !stateRef.value;
  try {
    await invokeCommand('serial_set_control_line', {
      sessionId: props.sessionId,
      line,
      enabled: next
    });
    stateRef.value = next;
  } catch (error) {
    toast.error(`${line.toUpperCase()} 设置失败：${error}`);
  }
};

const clearSerialBuffer = async (target = 'all') => {
  try {
    await invokeCommand('serial_clear_buffer', { sessionId: props.sessionId, target });
    toast.success('串口缓冲区已清理');
  } catch (error) {
    toast.error(`清理串口缓冲区失败：${error}`);
  }
};

const toggleSerialCapture = async () => {
  try {
    if (serialStatus.value.capturing) {
      await invokeCommand('serial_stop_capture', { sessionId: props.sessionId });
      serialStatus.value = { ...serialStatus.value, capturing: false };
      toast.success('串口直接抓取已停止');
      return;
    }
    const path = await save({
      title: '选择串口直接抓取文件',
      defaultPath: buildLogFilename('direct-capture', 'dat')
    });
    if (!path) return;
    await invokeCommand('serial_start_capture', { sessionId: props.sessionId, path, append: false });
    serialStatus.value = { ...serialStatus.value, capturing: true };
    toast.success('串口直接抓取已开始');
  } catch (error) {
    toast.error(`串口抓取操作失败：${error}`);
  }
};

const toggleSerialReceiveVisible = () => {
  serialReceiveVisible.value = !serialReceiveVisible.value;
  persistSerialReceivePreference();
  toast.info(serialReceiveVisible.value ? '串口接收数据显示已开启' : '串口接收数据显示已隐藏');
};

const openSecurityModal = (matched, data, historySnapshot = null, knowledgeUsageId = '') => {
  blockedCommandContent.value = matched.content;
  blockedCommandSeverity.value = matched.severity;
  blockedCommandUnverified.value = !!matched.unverified;
  pendingData.value = data;
  pendingHistorySnapshot = historySnapshot;
  pendingKnowledgeUsageId = knowledgeUsageId;
  confirmPassword.value = '';
  resetCurrentInputState();
  closeQuickHint();
  securityModalVisible.value = true;
};

// Development diagnostics contain timings and counters only, never input text.
const terminalPerf = import.meta.env.DEV ? {
  inputs: 0, lastInputAt: 0, inputDispatchMs: 0, inputToNextOutputMs: null,
} : null;
if (terminalPerf) {
  (globalThis.__dusktermTerminalPerformance ||= new Map()).set(props.sessionId, terminalPerf);
}
const pendingLargePaste = ref(null);
let processTerminalInput = null;
let terminalInputQueue = Promise.resolve();
const enqueueTerminalInput = (task) => {
  const operation = terminalInputQueue.then(() => terminalDisposed ? undefined : task());
  terminalInputQueue = operation.catch((error) => console.error('Terminal input failed:', error));
  return operation;
};
const cancelLargePaste = () => { pendingLargePaste.value = null; };
const confirmLargePaste = () => {
  const pending = pendingLargePaste.value;
  if (!pending || pending.info.tooLarge) return;
  pendingLargePaste.value = null;
  nextTick(() => enqueueTerminalInput(() => processTerminalInput?.(pending.data, { pasteConfirmed: true })));
};
const handlePasteDialogCloseFocus = (event) => {
  event.preventDefault();
  nextTick(() => {
    if (!securityModalVisible.value && !pendingLargePaste.value && !terminalDisposed) term?.focus();
  });
};
async function sendData(data) {
  if (terminalTransferOwned.value) return false;
  const session = currentSession.value;
  if (session && (session.status === 'connected' || session.status === 'connecting')) {
    if (session.cmdCwd && /[\r\n\x03]/.test(data)) session.cmdCwd = '';
    const command = session.isSplitChild ? 'write_ssh_shell_channel' : 'write_ssh';
    const payload = session.isSplitChild
      ? { rootSessionId: session.workspaceSessionId || session.parentId, channelId: props.sessionId, data }
      : { sessionId: props.sessionId, data };
    try {
      const started = performance.now();
      if (terminalPerf) { terminalPerf.inputs++; terminalPerf.lastInputAt = started; }
      await invokeCommand(command, payload);
      if (terminalPerf) terminalPerf.inputDispatchMs = performance.now() - started;
      return true;
    } catch (error) {
      console.error(error);
      const now = Date.now();
      if (now - terminalWriteErrorToastAt < 1500) return;
      terminalWriteErrorToastAt = now;
      toast.error(`${isSerialSession.value ? '串口发送失败' : '输入未发送'}：${error}`);
      return false;
    }
  }
  return false;
}

const formatCloseReason = (reason) => {
  const text = String(reason || '').trim();
  if (isLocalSession.value) {
    return text || '本地 Shell 已关闭。';
  }
  if (isSerialSession.value) {
    return text ? `串口已关闭（${text}）。` : '串口已关闭。';
  }
  return text ? `Connection closed by remote host (${text}).` : 'Connection closed by remote host.';
};

async function reconnectAfterDisconnect() {
  if (reconnectingAfterDisconnect.value) return;
  if (isSerialSession.value) clearSerialAutoReconnect();
  reconnectingAfterDisconnect.value = true;
  try {
    term?.write('\r\n\x1b[36m正在重连，请稍候...\x1b[0m\r\n');
    markSearchBufferChanged();
    const ok = await sshStore.reconnectSession(props.sessionId);
    if (terminalDisposed || (isSerialSession.value && !currentSession.value)) return;
    if (ok) {
      if (isSerialSession.value && currentSession.value?.status === 'disconnected') return;
      term?.write('\r\n\x1b[32m已重新连接。\x1b[0m\r\n');
      markSearchBufferChanged();
      resetCurrentInputState();
      closeQuickHint();
      reconnectPromptShown.value = false;
    } else {
      term?.write('\r\n\x1b[31m重连失败，请稍后再试。\x1b[0m\r\n');
      markSearchBufferChanged();
    }
  } finally {
    reconnectingAfterDisconnect.value = false;
    if (isSerialSession.value) scheduleSerialAutoReconnect();
  }
}

const clearSerialAutoReconnect = () => {
  if (serialAutoReconnectTimer) clearTimeout(serialAutoReconnectTimer);
  serialAutoReconnectTimer = null;
};

const scheduleSerialAutoReconnect = () => {
  if (terminalDisposed || !isSerialSession.value || currentSession.value?.status !== 'disconnected'
    || currentSession.value.config?.serial_auto_reconnect === false) return;
  if (serialAutoReconnectTimer || reconnectingAfterDisconnect.value) return;
  const delay = 1000 * (2 ** Math.min(serialAutoReconnectAttempt, 3));
  serialAutoReconnectTimer = setTimeout(async () => {
    serialAutoReconnectTimer = null;
    const session = sshStore.sessions.find((item) => item.id === props.sessionId);
    if (terminalDisposed || session?.status !== 'disconnected' || session.config?.serial_auto_reconnect === false) return;
    serialAutoReconnectAttempt += 1;
    const ok = await sshStore.reconnectSession(props.sessionId, { silent: true });
    if (!ok) scheduleSerialAutoReconnect();
  }, delay);
};

const isCurrentSessionSyncSource = () => {
  const state = syncBadgeState.value || {};
  if (!state.visible || !state.broadcastEnabled) return false;
  if (state.sourceMode === 'primary') {
    return !!state.isPrimary;
  }
  return true;
};

const shouldLockInputByPrimaryMode = () => {
  const state = syncBadgeState.value || {};
  if (!state.visible || !state.broadcastEnabled) return false;
  if (state.sourceMode !== 'primary') return false;
  return !state.isPrimary;
};

const notifyPrimaryLockIfNeeded = () => {
  const now = Date.now();
  if (now - nonPrimaryInputWarnAt.value < 1000) return;
  nonPrimaryInputWarnAt.value = now;
  toast.info('当前为同步输入主控模式，请在主控会话中输入');
};

const forwardTerminalInput = async (data, executedCommand = null) => {
  const detail = {
    panelId: props.sessionId,
    payload: data,
    executedCommand,
    handledByRouter: false,
    respond: null
  };

  let resolved = false;
  let routeResult = { handled: false, sent: false };
  const waitHandled = new Promise((resolve) => {
    detail.respond = (result) => {
      if (resolved) return;
      resolved = true;
      routeResult = {
        handled: !!result?.handled,
        sent: !!result?.sent,
      };
      resolve(routeResult);
    };
  });

  window.dispatchEvent(new CustomEvent('terminal-input-route', { detail }));

  if (detail.handledByRouter) {
    await waitHandled;
    if (routeResult.handled) return routeResult.sent;
  }

  return sendData(data);
};

const onSyncInputChanged = (event) => {
  const detail = event?.detail || {};
  syncBadgeState.value = getSessionSyncBadgeState(detail.syncChannels || [], props.sessionId);
};

const loadSyncInputState = () => {
  try {
    const raw = localStorage.getItem(SYNC_INPUT_CHANNELS_STORAGE_KEY);
    if (!raw) {
      syncBadgeState.value = getSessionSyncBadgeState([], props.sessionId);
      return;
    }

    const parsed = JSON.parse(raw) || {};
    syncBadgeState.value = getSessionSyncBadgeState(parsed.channels || [], props.sessionId);
  } catch {
    syncBadgeState.value = getSessionSyncBadgeState([], props.sessionId);
  }
};

const getSecurityModalContainer = () => {
  try {
    const doc = globalThis?.document;
    if (doc?.body) {
      return doc.body;
    }
  } catch (error) {
    console.error('Resolve modal container failed:', error);
  }
  return false;
};

async function handleSecurityConfirm() {
  if (blockedCommandSeverity.value === 'critical' && securityStore.hasPassword) {
    if (!confirmPassword.value) {
      toast.error('请输入密码');
      return;
    }
    if (!(await securityStore.verifyPassword(confirmPassword.value))) {
      toast.error('密码错误');
      return;
    }
  }

  if (pendingData.value) {
    const sent = await forwardTerminalInput(pendingData.value, pendingHistorySnapshot?.command || null);
    if (!sent) return;
    if (pendingHistorySnapshot) {
      rememberSubmittedLine(pendingHistorySnapshot.anchor);
      scheduleSubmittedCommandRecord(pendingHistorySnapshot);
    } else {
      disposeHistorySnapshot(pendingHistorySnapshot);
    }
    if (sent && pendingKnowledgeUsageId) {
      recordKnowledgeUsage(pendingKnowledgeUsageId);
    }
  }
  pendingData.value = null;
  pendingHistorySnapshot = null;
  pendingKnowledgeUsageId = '';
  securityModalVisible.value = false;
  confirmPassword.value = '';
  resetCurrentInputState();
  term?.focus();
}

function handleSecurityCancel() {
  pendingData.value = null;
  disposeHistorySnapshot(pendingHistorySnapshot);
  pendingHistorySnapshot = null;
  pendingKnowledgeUsageId = '';
  securityModalVisible.value = false;
  confirmPassword.value = '';
  resetCurrentInputState();
  sendData('\x03');
  term?.focus();
}

function openSettings() {
  pendingData.value = null;
  disposeHistorySnapshot(pendingHistorySnapshot);
  pendingHistorySnapshot = null;
  pendingKnowledgeUsageId = '';
  confirmPassword.value = '';
  resetCurrentInputState();
  sendData('\x03');
  securityModalVisible.value = false;
  window.dispatchEvent(new CustomEvent('app:open-settings'));
}

const terminalCache = globalThis.__sshTerminalCache || (globalThis.__sshTerminalCache = new Map());

let term = null;
let fitAddon = null;
let unicode11Addon = null;
let unlistenData = null;
let unlistenDebug = null;
let unlistenConnected = null;
let unlistenClosed = null;
let unlistenError = null;
let unlistenSerialDataSent = null;
let unlistenSerialStatus = null;
let unlistenSerialOperationError = null;
let resizeObserver = null;
let textDecoder = new TextDecoder('utf-8'); // Default
let serialSendLogDecoder = new TextDecoder('utf-8');
let quickCommandHandler = null;
let terminalFocusHandler = null;
let shellCompletionSyncPending = null;
const shellCompletionWaiters = new Set();
const pendingHistoryRecords = new Set();
let quickHintPositionRafId = null;
let quickHintSearchToken = 0;
let quickHintHoldTimer = null;
let quickHintPlacement = null;
let isLayoutDragging = false;
const layoutDragSources = new Map();
let dragFitRafId = null;
let dragFitTimerId = null;
let lastDragFitAt = 0;
let lastFittedContainerWidth = 0;
let lastFittedContainerHeight = 0;
let lastFitAt = 0;
let deferLayoutFit = false;
let lastProposedCols = 0;
let lastProposedRows = 0;
let lastSentCols = 0;
let lastSentRows = 0;
const DRAG_FIT_MIN_INTERVAL = 30;
const SEARCH_INPUT_DEBOUNCE_MS = 100;
const SEARCH_REFRESH_MS = 250;
const SEARCH_SELECTION_MAX_LENGTH = 512;
const terminalThemeSettings = ref(loadTerminalThemeSettings());
const TERMINAL_MIN_CONTRAST_RATIO = 4.5;
const ZOOM_STEP = 2;
const ZOOM_INTERVAL_MS = 80;
const WHEEL_ZOOM_THRESHOLD_PX = 40;
let baseFontSize = 14;
let pendingFontSize = null;
let zoomTimer = null;
let lastZoomAt = -Infinity;
let wheelZoomPixels = 0;
let lastWheelZoomAt = -Infinity;
let selectingWithMouse = false;

const focusTerminalSurface = () => {
  if (!term || !props.focused) return;
  searchFocusToken++;
  requestAnimationFrame(() => {
    if (props.focused) focusTerminalUnlessSerialPanelActive();
  });
};

function focusTerminalUnlessSerialPanelActive() {
  // 会话激活或重连可能延迟触发终端聚焦，此时保留操作区控件的焦点。
  if (!terminalDisposed && !serialPanelRef.value?.contains(document.activeElement)) term?.focus();
}

let termTitleDisposable = null;
let termDataDisposable = null;
let termResizeDisposable = null;
let termCursorMoveDisposable = null;
let termScrollDisposable = null;

// ── Trackpad gesture detection ──
let gestureDeltaX = 0;
let gestureTimerX = null;
let gestureCooldown = 0;
const GESTURE_WINDOW_MS = 350;
const GESTURE_COOLDOWN_MS = 1200;
const SWIPE_THRESHOLD_X = 100;

const resetGestureX = () => {
  clearTimeout(gestureTimerX);
  gestureTimerX = null;
  gestureDeltaX = 0;
};

const isGestureCooldown = () => {
  return Date.now() - gestureCooldown < GESTURE_COOLDOWN_MS;
};

const handleTerminalWheel = (e) => {
  if (e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) return;
  const absX = Math.abs(e.deltaX);

  // Horizontal trackpad gestures switch sessions. Vertical wheel input remains terminal scroll only.
  if (absX > 2 && !isGestureCooldown()) {
    gestureDeltaX += e.deltaX;
    if (gestureTimerX) clearTimeout(gestureTimerX);
    gestureTimerX = setTimeout(resetGestureX, GESTURE_WINDOW_MS);

    if (gestureDeltaX > SWIPE_THRESHOLD_X) {
      window.dispatchEvent(new CustomEvent('terminal-gesture-next'));
      gestureCooldown = Date.now();
      resetGestureX();
      return;
    }
    if (gestureDeltaX < -SWIPE_THRESHOLD_X) {
      window.dispatchEvent(new CustomEvent('terminal-gesture-prev'));
      gestureCooldown = Date.now();
      resetGestureX();
      return;
    }
  }
};

const safeUnlisten = (unlisten) => {
  try {
    if (typeof unlisten === 'function') unlisten();
  } catch (error) {
    console.error('Terminal event cleanup failed:', error);
  }
};

async function listenTerminalEvent(event, handler) {
  if (terminalDisposed) return null;
  const unlisten = await listenEvent(event, handler);
  if (!terminalDisposed) return unlisten;
  safeUnlisten(unlisten);
  return null;
}

const resolveCssColor = (value, fallback) => {
  if (typeof document === 'undefined') return fallback;
  const probe = document.createElement('span');
  probe.style.color = value;
  probe.style.position = 'absolute';
  probe.style.pointerEvents = 'none';
  probe.style.visibility = 'hidden';
  (terminalWrapperRef.value || document.body || document.documentElement).appendChild(probe);
  const resolved = getComputedStyle(probe).color;
  probe.remove();
  return resolved || fallback;
};

const applyTerminalTheme = () => {
  if (!term) return;
  const themeKey = terminalThemeSettings.value.theme;
  const baseTheme = getTerminalTheme(themeKey, isDark.value);
  const appShell = terminalWrapperRef.value?.closest('.app-shell');
  const hasGlobalBackground = !!appShell?.classList.contains('has-global-background');
  const opaqueThemeBackground = resolveCssColor(
    'var(--app-panel-bg)',
    baseTheme.background || '#1e1e1e'
  );
  // Keep the panel's RGB channels even when its alpha is zero: xterm uses
  // the RGB color to calculate contrast while the global background remains visible.
  const themeBackground = hasGlobalBackground ? `${baseTheme.background}00` : opaqueThemeBackground;
  const selectionBackground = resolveCssColor(
    baseTheme.selectionBackground || 'var(--app-selection-bg)',
    'rgba(192,132,47,0.46)'
  );
  const theme = {
    ...baseTheme,
    background: themeBackground,
    foreground: resolveCssColor('var(--app-text)', baseTheme.foreground),
    cursorAccent: opaqueThemeBackground,
    selectionBackground,
    selectionInactiveBackground: baseTheme.selectionInactiveBackground || selectionBackground
  };
  term.options.minimumContrastRatio = TERMINAL_MIN_CONTRAST_RATIO;
  term.options.theme = theme;
  semanticHighlightAddon?.setColors(getTerminalSemanticColors(themeKey, isDark.value));

  const wrapper = terminalWrapperRef.value;
  if (wrapper) {
    wrapper.style.setProperty('--terminal-theme-bg', themeBackground);
    wrapper.style.setProperty('--terminal-cursor-color', theme.cursor || theme.foreground);
  }

  if (typeof term.refresh === 'function' && term.rows > 0) {
    term.refresh(0, term.rows - 1);
  }
};

const handleTerminalThemeChanged = (event) => {
  terminalThemeSettings.value = event?.detail?.settings
    ? { ...event.detail.settings }
    : loadTerminalThemeSettings();
  applyTerminalTheme();
};

const handleGlobalBackgroundAvailabilityChanged = () => requestAnimationFrame(applyTerminalTheme);

watch(isDark, applyTerminalTheme, { flush: 'post' });

const recordCommandHistory = (command, source = 'terminal') => {
  const session = currentSession.value;
  void commandHistoryStore.record(command, {
    source,
    protocol: session?.config?.protocol || 'ssh',
    host: session?.config?.host || null,
    username: session?.config?.username || null,
  });
};

const readCurrentTerminalInput = () => readAnchoredTerminalInput(
  term?.buffer?.active, term?.cols, inputLineAnchor,
);

// A new prompt can arrive after input has already been sent. Re-anchor only
// when the entire locally tracked line is visible at the actual cursor.
const reconcileInputAnchor = () => {
  const state = currentInputState.value;
  if (!state.reliable || !state.text || /[\r\n]/.test(state.text)) return;
  if (readCurrentTerminalInput()) return;
  const buffer = term?.buffer?.active;
  const line = readTerminalLogicalLine(buffer, term?.cols);
  if (!line?.beforeCursor || !line.text.trimEnd().endsWith(state.text.trimEnd())) return;
  if (lastSubmittedLine?.marker.line === line.startRow) return;
  const expectedCursorText = Array.from(state.text).slice(0, state.cursor).join('');
  const prefix = line.text.trimEnd().slice(0, -state.text.trimEnd().length);
  if (!prefix || line.beforeCursor !== prefix + expectedCursorText) return;
  const marker = term.registerMarker(line.startRow - buffer.baseY - buffer.cursorY);
  if (!marker) return;
  inputLineAnchor?.marker.dispose();
  inputLineAnchor = { prefix, marker };
};

const cloneInputMarker = (anchor) => {
  if (!anchor || anchor.marker.isDisposed || term?.buffer?.active?.type !== 'normal') return null;
  const buffer = term.buffer.active;
  const marker = term.registerMarker(anchor.marker.line - buffer.baseY - buffer.cursorY);
  return marker ? { prefix: anchor.prefix, marker } : null;
};

const rememberSubmittedLine = (inputAnchor = inputLineAnchor) => {
  if (!inputAnchor || inputAnchor.after) return;
  const anchor = cloneInputMarker(inputAnchor);
  lastSubmittedLine?.marker.dispose();
  lastSubmittedLine = anchor;
};

const createHistorySnapshot = (text, source = 'terminal', unresolved = false) => {
  const command = String(text || '').trim();
  if (!command && !unresolved) return null;
  const snapshot = { command, echoedText: String(text).trimEnd(), source, anchor: null, verified: false,
    unresolved, revision: commandHistoryStore.revision };
  if ((!unresolved && !isRecordableCommandHistory(command)) || !commandHistoryStore.enabled) return snapshot;

  const echoed = readCurrentTerminalInput();
  snapshot.verified = !unresolved && echoed?.text.trimEnd() === snapshot.echoedText;
  snapshot.anchor = cloneInputMarker(inputLineAnchor);
  if (!snapshot.anchor && !unresolved) {
    // A rapidly queued command may be echoed at the next prompt. Search only
    // forward from the previous submission and use the known prompt prefix.
    snapshot.anchor = cloneInputMarker(lastSubmittedLine);
    if (snapshot.anchor) snapshot.anchor.after = true;
  }
  return snapshot;
};

const disposeHistorySnapshot = (snapshot) => {
  snapshot?.anchor?.marker.dispose();
};

const finishHistoryRecord = (record, verified, row = record.snapshot.anchor?.marker.line) => {
  clearTimeout(record.timer);
  pendingHistoryRecords.delete(record);
  if (verified && row >= 0 && term?.buffer?.active?.type === 'normal') {
    const buffer = term.buffer.active;
    if (row > (lastVerifiedHistoryLine?.line ?? -1)) {
      lastVerifiedHistoryLine?.dispose();
      lastVerifiedHistoryLine = term.registerMarker(row - buffer.baseY - buffer.cursorY);
    }
  }
  disposeHistorySnapshot(record.snapshot);
  if (verified && record.snapshot.revision === commandHistoryStore.revision) {
    recordCommandHistory(record.snapshot.command, record.snapshot.source);
  }
};

const verifyHistoryRecord = (record) => {
  const snapshot = record.snapshot;
  if (snapshot.anchor.marker.isDisposed || snapshot.revision !== commandHistoryStore.revision) {
    finishHistoryRecord(record, false);
    return;
  }
  const buffer = term?.buffer?.normal;
  if (!buffer) return;
  if (snapshot.anchor.after) {
    let row = Math.max(snapshot.anchor.marker.line + 1, (lastVerifiedHistoryLine?.line ?? -1) + 1);
    const cursorRow = buffer.baseY + buffer.cursorY;
    while (row <= cursorRow) {
      const line = readTerminalLogicalLine(buffer, term.cols, row);
      if (!line) break;
      if (line.startRow === row && line.text.trimEnd() === `${snapshot.anchor.prefix}${snapshot.echoedText}`.trimEnd()) {
        finishHistoryRecord(record, true, row);
        return;
      }
      row = line.endRow + 1;
    }
    return;
  }
  const echoed = readAnchoredTerminalInput(buffer, term?.cols, snapshot.anchor, { atCursor: false });
  if (snapshot.unresolved && echoed && buffer.baseY + buffer.cursorY > echoed.endRow) {
    snapshot.command = echoed.text.trim();
    finishHistoryRecord(record, isRecordableCommandHistory(snapshot.command));
  } else if (!snapshot.unresolved && echoed?.text.trimEnd() === snapshot.echoedText) {
    finishHistoryRecord(record, true);
  }
};

const scheduleSubmittedCommandRecord = (snapshot) => {
  if (!snapshot || (!snapshot.unresolved && !isRecordableCommandHistory(snapshot.command))
    || !commandHistoryStore.enabled || snapshot.revision !== commandHistoryStore.revision) {
    disposeHistorySnapshot(snapshot);
    return;
  }
  if (snapshot.verified) {
    finishHistoryRecord({ snapshot }, true);
    return;
  }
  if (!snapshot.anchor || terminalDisposed) {
    disposeHistorySnapshot(snapshot);
    return;
  }
  const record = { snapshot, timer: null };
  record.timer = setTimeout(() => finishHistoryRecord(record, false), HISTORY_ECHO_TIMEOUT_MS);
  pendingHistoryRecords.add(record);
  verifyHistoryRecord(record);
};

const cancelShellCompletionSync = () => {
  shellCompletionSyncPending = null;
  for (const resolve of shellCompletionWaiters) resolve(false);
  shellCompletionWaiters.clear();
};

const beginShellCompletionSync = (before = readCurrentTerminalInput(), expected = null) => {
  shellCompletionSyncPending = { before, expected };
};

const syncInputBufferFromTerminal = () => {
  if (!shellCompletionSyncPending) return false;
  let extracted = readCurrentTerminalInput();
  let redrawn = false;
  if (!extracted && inputLineAnchor && !inputLineAnchor.marker.isDisposed) {
    // Tab can print a list and then redraw the same prompt on a new row.
    // The old marker is no longer the editing location in that case.
    const buffer = term.buffer.active;
    const line = readTerminalLogicalLine(buffer, term.cols);
    if (line && line.startRow > inputLineAnchor.marker.line
      && line.beforeCursor?.startsWith(inputLineAnchor.prefix)) {
      const marker = term.registerMarker(line.startRow - buffer.baseY - buffer.cursorY);
      if (marker) {
        const anchor = { prefix: inputLineAnchor.prefix, marker };
        extracted = readAnchoredTerminalInput(buffer, term.cols, anchor);
        if (extracted) {
          inputLineAnchor.marker.dispose();
          inputLineAnchor = anchor;
          redrawn = true;
        } else marker.dispose();
      }
    }
  }
  if (!extracted) return false;
  const before = shellCompletionSyncPending.before;
  const expected = shellCompletionSyncPending.expected;
  // A parsed frame containing the old line is not proof that the Shell has
  // handled a history or completion key yet.
  if (expected !== null && extracted.text.trimEnd() !== expected.trimEnd()) return false;
  if (expected === null && !redrawn && before && before.text === extracted.text && before.cursor === extracted.cursor) return false;
  currentInputState.value = { text: extracted.text, cursor: extracted.cursor, reliable: true };
  shellCompletionSyncPending = null;
  for (const resolve of shellCompletionWaiters) resolve(true);
  shellCompletionWaiters.clear();
  return true;
};

const waitForShellCompletion = () => {
  if (!shellCompletionSyncPending) return Promise.resolve(currentInputState.value.reliable);
  return new Promise((resolve) => {
    const finish = (result) => {
      clearTimeout(timer);
      shellCompletionWaiters.delete(finish);
      resolve(result);
    };
    const timer = setTimeout(() => finish(false), SHELL_ECHO_TIMEOUT_MS);
    shellCompletionWaiters.add(finish);
  });
};

const waitForTrackedInputEcho = async () => {
  const echoed = readCurrentTerminalInput();
  const needsEcho = !shellCompletionSyncPending && currentInputState.value.reliable && !!currentInputBuffer.value
    && !!inputLineAnchor && !/[\r\n]/.test(currentInputBuffer.value)
    && echoed?.text.trimEnd() !== currentInputBuffer.value.trimEnd();
  if (needsEcho) beginShellCompletionSync(echoed, currentInputBuffer.value);
  const synchronized = await waitForShellCompletion();
  if (!synchronized && needsEcho) cancelShellCompletionSync();
  return synchronized;
};

const handleTerminalOutputParsed = () => {
  if (terminalDisposed || isSerialSession.value) return;
  for (const record of pendingHistoryRecords) verifyHistoryRecord(record);
  if (term?.buffer?.active?.type !== 'normal') {
    resetCurrentInputState();
    closeQuickHint();
    return;
  }
  // 纯输出场景已经完成历史校验，无需逐批读取光标所在逻辑行或触发提示搜索。
  if (!shellCompletionSyncPending && !currentInputBuffer.value && !inputLineAnchor
    && !quickHintQuery && !quickHintVisible.value && !quickHintPending.value) return;
  syncInputBufferFromTerminal();
  reconcileInputAnchor();
  const echoed = readCurrentTerminalInput();
  if (currentInputState.value.reliable && echoed?.text === currentInputBuffer.value
    && echoed.cursor !== currentInputState.value.cursor) {
    currentInputState.value = { ...currentInputState.value, cursor: echoed.cursor };
  }
  scheduleQuickHintUpdate(currentInputBuffer.value);
};

const hideQuickHintPanel = () => {
  displayedQuickHintQuery = '';
  quickHintVisible.value = false;
  quickHintPending.value = false;
  quickHintItems.value = [];
  quickHintSelectedIndex.value = 0;
  quickHintFocused.value = false;
  quickHintPanelStyle.value = {};
  quickHintPlacement = null;
};

const cancelQuickHintHold = () => {
  if (quickHintHoldTimer === null) return;
  clearTimeout(quickHintHoldTimer);
  quickHintHoldTimer = null;
};

const closeQuickHint = () => {
  if (!quickHintQuery && !quickHintVisible.value && !displayedQuickHintQuery && !quickHintPending.value) return;
  quickHintSearchToken += 1;
  quickHintQuery = '';
  quickHintPending.value = false;
  cancelQuickHintHold();
  hideQuickHintPanel();
};

// Keep the displayed suggestions briefly while the newest keystroke is being
// echoed and matched. Only the current, verified result can be selected.
const holdQuickHint = ({ invalidate = false } = {}) => {
  if (invalidate && quickHintQuery) {
    quickHintSearchToken += 1;
    quickHintQuery = '';
  }
  quickHintPending.value = true;
  quickHintFocused.value = false;
  if (quickHintVisible.value && quickHintHoldTimer === null) {
    quickHintHoldTimer = setTimeout(() => {
      quickHintHoldTimer = null;
      hideQuickHintPanel();
    }, QUICK_HINT_HOLD_MS);
  }
};

const cancelQuickHintPositionUpdate = () => {
  if (!quickHintPositionRafId) return;
  cancelAnimationFrame(quickHintPositionRafId);
  quickHintPositionRafId = null;
};

const ensureQuickHintItemVisible = () => {
  nextTick(() => {
    const panel = quickHintPanelRef.value;
    if (!panel) return;
    const list = panel.querySelector('.quick-hint-list');
    const current = panel.querySelector(`.quick-hint-item[data-index="${quickHintSelectedIndex.value}"]`);
    if (!list || !current) return;
    const listRect = list.getBoundingClientRect();
    const itemRect = current.getBoundingClientRect();
    if (itemRect.top < listRect.top) list.scrollTop -= listRect.top - itemRect.top;
    else if (itemRect.bottom > listRect.bottom) list.scrollTop += itemRect.bottom - listRect.bottom;
  });
};

const updateQuickHintPosition = () => {
  if (!quickHintVisible.value) return;
  const wrapper = terminalWrapperRef.value;
  const container = terminalContainer.value;
  if (!wrapper || !container || !term?.textarea) return;

  const panel = quickHintPanelRef.value;
  if (!panel) return;
  const wrapperRect = wrapper.getBoundingClientRect();
  const containerRect = container.getBoundingClientRect();
  const caretRect = term.textarea.getBoundingClientRect();

  const availableWidth = Math.max(0, containerRect.width - QUICK_HINT_PANEL_MARGIN_PX * 2);
  const targetWidth = Math.floor(containerRect.width / 2);
  const panelWidth = Math.min(availableWidth, Math.max(QUICK_HINT_PANEL_MIN_WIDTH_PX, targetWidth));
  const list = panel?.querySelector('.quick-hint-list');
  const guide = panel?.querySelector('.quick-hint-guide');
  const desiredHeight = Math.min(QUICK_HINT_PANEL_MAX_HEIGHT_PX,
    (list?.scrollHeight || 0) + (guide?.offsetHeight || 0) + 2);
  const spaceBelow = Math.max(0, containerRect.bottom - caretRect.bottom - QUICK_HINT_PANEL_MARGIN_PX - QUICK_HINT_PANEL_GAP_PX);
  const spaceAbove = Math.max(0, caretRect.top - containerRect.top - QUICK_HINT_PANEL_MARGIN_PX - QUICK_HINT_PANEL_GAP_PX);
  const selected = list?.querySelector(`[data-index="${quickHintSelectedIndex.value}"]`);
  const minimumHeight = (guide?.offsetHeight || 0) + (selected?.offsetHeight || 0) + 2;
  const previousSpace = quickHintPlacement === 'above' ? spaceAbove : spaceBelow;
  const placeAbove = quickHintPlacement && previousSpace >= minimumHeight
    ? quickHintPlacement === 'above'
    : spaceBelow < desiredHeight && spaceAbove > spaceBelow;
  quickHintPlacement = placeAbove ? 'above' : 'below';
  const preferredHeight = Math.min(desiredHeight, placeAbove ? spaceAbove : spaceBelow);
  const panelHeight = preferredHeight < minimumHeight
    ? Math.min(desiredHeight, Math.max(0, containerRect.height - QUICK_HINT_PANEL_MARGIN_PX * 2))
    : preferredHeight;

  const previousLeft = Number.parseFloat(quickHintPanelStyle.value.left);
  let left = Number.isFinite(previousLeft) ? previousLeft : caretRect.left - wrapperRect.left;
  left = Math.max(
    containerRect.left - wrapperRect.left + QUICK_HINT_PANEL_MARGIN_PX,
    Math.min(
      left,
      containerRect.right - wrapperRect.left - panelWidth - QUICK_HINT_PANEL_MARGIN_PX
    )
  );

  const preferredTop = placeAbove
    ? caretRect.top - wrapperRect.top - panelHeight - QUICK_HINT_PANEL_GAP_PX
    : caretRect.bottom - wrapperRect.top + QUICK_HINT_PANEL_GAP_PX;
  const top = Math.max(containerRect.top - wrapperRect.top + QUICK_HINT_PANEL_MARGIN_PX,
    Math.min(preferredTop, containerRect.bottom - wrapperRect.top - panelHeight - QUICK_HINT_PANEL_MARGIN_PX));

  const style = {
    left: `${Math.round(left)}px`,
    top: `${Math.round(top)}px`,
    width: `${Math.round(panelWidth)}px`,
    maxHeight: `${Math.floor(panelHeight)}px`,
  };
  if (Object.keys(style).some((key) => style[key] !== quickHintPanelStyle.value[key])) {
    quickHintPanelStyle.value = style;
  }
  ensureQuickHintItemVisible();
};

const scheduleQuickHintPositionUpdate = () => {
  if (!quickHintVisible.value) return;
  if (quickHintPositionRafId) return;
  quickHintPositionRafId = requestAnimationFrame(() => {
    quickHintPositionRafId = null;
    updateQuickHintPosition();
  });
};

const moveQuickHintSelection = (offset) => {
  if (!canSelectQuickHint()) return;
  const size = quickHintItems.value.length;
  const next = (quickHintSelectedIndex.value + offset + size) % size;
  quickHintSelectedIndex.value = next;
  ensureQuickHintItemVisible();
};

const areQuickHintItemsSame = (nextItems) => {
  const prev = quickHintItems.value || [];
  if (prev.length !== nextItems.length) return false;
  for (let index = 0; index < prev.length; index += 1) {
    const prevItem = prev[index] || {};
    const nextItem = nextItems[index] || {};
    if (
      String(prevItem.id || '') !== String(nextItem.id || '') ||
      String(prevItem.title || prevItem.name || '') !== String(nextItem.title || nextItem.name || '') ||
      String(prevItem.command || '') !== String(nextItem.command || '')
    ) {
      return false;
    }
  }
  return true;
};

const normalizeQuickHintQuery = (rawInput) => String(rawInput ?? '').trim().toLowerCase();

const canSelectQuickHint = () => quickHintVisible.value && !quickHintPending.value
  && quickHintItems.value.length > 0
  && displayedQuickHintQuery === normalizeQuickHintQuery(currentInputBuffer.value);

const collectQuickHintMatchesAsync = async (query, token) => {
  await Promise.all([
    // 损坏的知识库由用户在面板重试，避免每次键入都重新读盘并提示。
    commandKnowledgeStore.loaded || commandKnowledgeStore.lastError ? null : commandKnowledgeStore.loadEntries(),
    commandHistoryStore.enabled && !commandHistoryStore.loaded ? commandHistoryStore.loadEntries() : null,
  ]);
  if (token !== quickHintSearchToken) return null;
  const knowledgeItems = commandKnowledgeStore.matchTriggers(query, QUICK_HINT_MAX_ITEMS)
    .map((entry) => ({
      ...entry,
      _source: 'knowledge',
      name: entry.title,
    }));

  const seenCmds = new Set(knowledgeItems.map(item => String(item.command || '')));
  const historyItems = query.length >= 1
    ? commandHistoryStore.matches(query, {
      excludedCommands: seenCmds,
      limit: 10,
    })
    : [];

  return { knowledgeItems, historyItems };
};

const updateQuickHintMatches = async (rawInput) => {
  if (quickHintHistoryNavigation || !props.active || !props.focused || securityModalVisible.value || terminalTransferOwned.value) {
    closeQuickHint();
    return;
  }
  const query = normalizeQuickHintQuery(rawInput);
  if (!query) {
    closeQuickHint();
    return;
  }
  if (!inputLineAnchor || currentInputState.value.reliable === false || /[\r\n]/.test(rawInput)) {
    closeQuickHint();
    return;
  }
  const echoed = readCurrentTerminalInput();
  if (!echoed || echoed.text.trimEnd() !== currentInputBuffer.value.trimEnd()) {
    holdQuickHint({ invalidate: true });
    return;
  }

  if (displayedQuickHintQuery !== query) holdQuickHint();
  quickHintQuery = query;
  const token = ++quickHintSearchToken;
  const result = await collectQuickHintMatchesAsync(query, token);
  if (!result || token !== quickHintSearchToken || query !== normalizeQuickHintQuery(currentInputBuffer.value)) return;

  const { knowledgeItems, historyItems } = result;

  // Build items: knowledge trigger matches first, then history
  const histItems = historyItems.map((entry) => ({
    id: `hist-${entry.cmd}`,
    command: entry.cmd,
    _source: 'history'
  }));
  const nextItems = [...knowledgeItems, ...histItems];

  if (nextItems.length === 0) {
    if (quickHintVisible.value) holdQuickHint();
    else quickHintPending.value = false;
    return;
  }

  const changedQuery = displayedQuickHintQuery !== query;
  const sameItems = areQuickHintItemsSame(nextItems);
  if (!sameItems) {
    const selectedId = quickHintItems.value[quickHintSelectedIndex.value]?.id;
    quickHintItems.value = nextItems;
    const selectedIndex = changedQuery ? -1 : nextItems.findIndex((item) => item.id === selectedId);
    quickHintSelectedIndex.value = selectedIndex < 0 ? 0 : selectedIndex;
  }

  cancelQuickHintHold();
  quickHintPending.value = false;
  quickHintVisible.value = true;
  if (changedQuery) quickHintFocused.value = false;
  displayedQuickHintQuery = query;
  scheduleQuickHintPositionUpdate();
  if (!sameItems) {
    ensureQuickHintItemVisible();
  }
};

const scheduleQuickHintUpdate = (rawInput, { refresh = false } = {}) => {
  if (quickHintHistoryNavigation) {
    closeQuickHint();
    return;
  }
  const input = String(rawInput ?? '');
  if (quickHintDismissedInput) {
    if (input === quickHintDismissedInput) {
      closeQuickHint();
      return;
    }
    quickHintDismissedInput = '';
  }
  const query = normalizeQuickHintQuery(rawInput);
  if (!query || input.length > 4096 || !currentInputState.value.reliable) {
    closeQuickHint();
    return;
  }
  const echoed = readCurrentTerminalInput();
  if (!echoed || echoed.text.trimEnd() !== currentInputBuffer.value.trimEnd()) {
    holdQuickHint({ invalidate: true });
    return;
  }
  if (!refresh && query === quickHintQuery) return;
  if (refresh && quickHintVisible.value) holdQuickHint();
  quickHintQuery = query;
  updateQuickHintMatches(rawInput).catch((error) => {
    console.error('Quick hint async match failed:', error);
  });
};

const activateQuickHintSelection = async () => {
  if (isSerialSession.value || securityModalVisible.value) return false;

  quickHintHistoryNavigation = false;
  quickHintDismissedInput = '';
  if (canSelectQuickHint()) {
    quickHintFocused.value = true;
    quickHintSelectedIndex.value = Math.min(
      quickHintSelectedIndex.value,
      quickHintItems.value.length - 1,
    );
    ensureQuickHintItemVisible();
    return true;
  }

  captureInputLinePrefix();
  reconcileInputAnchor();
  if (!await waitForTrackedInputEcho()) return false;
  const input = currentInputBuffer.value;
  if (!normalizeQuickHintQuery(input)) return false;

  await updateQuickHintMatches(input);
  if (!canSelectQuickHint()) return false;
  quickHintFocused.value = true;
  quickHintSelectedIndex.value = Math.min(
    quickHintSelectedIndex.value,
    quickHintItems.value.length - 1,
  );
  ensureQuickHintItemVisible();
  return true;
};

const terminalReplacementOptions = () => ({
  applicationCursor: !!term?.modes.applicationCursorKeysMode,
  // Windows ConPTY can consume the paste markers and deliver the line breaks
  // directly to the local Shell. Sync peers may also use different modes.
  bracketedPaste: !isLocalSession.value && !isCurrentSessionSyncSource() && !!term?.modes.bracketedPasteMode,
});

const prepareTerminalReplacement = async (command, { execute = false } = {}) => {
  if (isSerialSession.value || terminalTransferOwned.value || securityModalVisible.value
    || currentSession.value?.status !== 'connected' || term?.buffer?.active?.type !== 'normal') return null;
  if (shouldLockInputByPrimaryMode()) {
    notifyPrimaryLockIfNeeded();
    return null;
  }
  captureInputLinePrefix();
  if (!await waitForTrackedInputEcho()) {
    toast.warning('终端当前输入尚未同步，请稍后重试');
    return null;
  }
  reconcileInputAnchor();
  if (!inputLineAnchor) {
    toast.warning('终端输入位置尚未确认，请等待 Shell 提示符');
    return null;
  }
  const text = String(command || '').trim();
  if (!text) return null;
  const currentInput = currentInputBuffer.value;
  if (currentInput && readCurrentTerminalInput()?.text.trimEnd() !== currentInput.trimEnd()) {
    toast.warning('终端当前输入尚未同步，请稍后重试');
    return null;
  }
  const payload = buildTerminalLineReplacementPayload(text, currentInput, { ...terminalReplacementOptions(), execute });
  if (payload === null) {
    toast.warning(/[\r\n]/.test(text) ? '当前终端无法安全填入多行命令' : '命令包含无法填入的控制字符');
    return null;
  }
  return { text, payload };
};

const replaceCurrentTerminalLine = async (command) => {
  const replacement = await prepareTerminalReplacement(command);
  if (!replacement) return false;
  const { text, payload } = replacement;
  quickHintHistoryNavigation = false;
  quickHintDismissedInput = text;
  closeQuickHint();
  const previous = currentInputState.value;
  const before = readCurrentTerminalInput();
  currentInputState.value = replaceTerminalInputState(text);
  if (!/[\r\n]/.test(text) && inputLineAnchor && before?.text.trimEnd() !== text.trimEnd()) {
    beginShellCompletionSync(before, text);
  }
  const sent = await forwardTerminalInput(payload);
  if (!sent) {
    currentInputState.value = previous;
    cancelShellCompletionSync();
    quickHintDismissedInput = '';
  }
  term?.focus();
  return sent;
};

const recordKnowledgeUsage = (id) => {
  if (!id) return;
  void commandKnowledgeStore.recordUsage(id).catch((error) => {
    console.error('Record command knowledge usage failed:', error);
  });
};

function openKnowledge(detail) {
  closeQuickHint();
  window.dispatchEvent(new CustomEvent('app:knowledge-request', {
    detail: { ...detail, sessionId: props.sessionId },
  }));
}
function collectTerminalSelection() {
  collectCommand(term?.getSelection() || currentInputBuffer.value);
}

function collectCommand(command) {
  const text = String(command || '').trim();
  if (!text) return toast.info('请先选中命令或输入命令');
  if (!isRecordableCommandHistory(text)) return toast.warning('请选取不含凭据的单行命令');
  openKnowledge({ command: text });
}

const applyQuickHintSelection = async () => {
  if (!canSelectQuickHint()) return false;
  const selected = quickHintItems.value[quickHintSelectedIndex.value];
  const command = String(selected?.command || '').trim();
  if (!command) {
    closeQuickHint();
    return false;
  }

  if (selected?._source === 'knowledge' && parameterNames(selected).length) {
    openKnowledge({ entryId: selected.id });
    return true;
  }
  const sent = await replaceCurrentTerminalLine(command);
  if (!sent) return false;
  if (selected?._source === 'knowledge' && selected?.id) {
    recordKnowledgeUsage(selected.id);
  }
  return true;
};

const handleQuickHintPointerDown = (event) => {
  if (!quickHintVisible.value) return;
  const panel = quickHintPanelRef.value;
  if (!panel) return;
  if (panel?.contains(event.target)) return;
  closeQuickHint();
};

const handleQuickHintItemClick = (index) => {
  if (!canSelectQuickHint()) return;
  const id = quickHintItems.value[index]?.id;
  const query = displayedQuickHintQuery;
  void enqueueTerminalInput(() => {
    if (!canSelectQuickHint() || query !== displayedQuickHintQuery) return false;
    const selection = quickHintItems.value.findIndex((item) => item.id === id);
    if (selection < 0) return false;
    quickHintSelectedIndex.value = selection;
    return applyQuickHintSelection();
  });
};

function scheduleTerminalZoom() {
  if (pendingFontSize === null || selectingWithMouse || zoomTimer !== null) return;
  const delay = ZOOM_INTERVAL_MS - (performance.now() - lastZoomAt);
  if (delay > 0) {
    zoomTimer = setTimeout(() => {
      zoomTimer = null;
      scheduleTerminalZoom();
    }, delay);
    return;
  }
  const fontSize = pendingFontSize;
  pendingFontSize = null;
  if (!props.active || !term || term.options.fontSize === fontSize) return;
  term.options.fontSize = fontSize;
  if (!webglLoading && !layoutFitRafId && !(isLayoutDragging && deferLayoutFit)) {
    doFit({ force: true });
  } else {
    scheduleLayoutFit(true);
  }
  lastZoomAt = performance.now();
}

function zoomTerminal(action) {
  if (!props.active || !term) return;
  const current = pendingFontSize ?? term.options.fontSize;
  const next = current + (action === 'in' ? ZOOM_STEP : -ZOOM_STEP);
  pendingFontSize = action === 'reset' ? baseFontSize
    : Math.max(Math.min(10, baseFontSize), Math.min(Math.max(32, baseFontSize), next));
  scheduleTerminalZoom();
}

function handleMenuZoom(event) {
  if (event.detail?.sessionId !== props.sessionId) return;
  if (['in', 'out', 'reset'].includes(event.detail.action)) zoomTerminal(event.detail.action);
}

function handleZoomWheel(event) {
  if (!props.active || !event.ctrlKey || event.shiftKey || event.altKey || event.metaKey) return;
  const mode = event.deltaMode;
  const delta = event.deltaY;
  if (!delta || Math.abs(delta) < Math.abs(event.deltaX)) return;
  event.preventDefault();
  event.stopPropagation();
  resetGestureX();
  if (mode === 0) {
    const now = performance.now();
    if (now - lastWheelZoomAt > 160 || Math.sign(delta) !== Math.sign(wheelZoomPixels)) wheelZoomPixels = 0;
    lastWheelZoomAt = now;
    wheelZoomPixels += delta;
    if (Math.abs(wheelZoomPixels) < WHEEL_ZOOM_THRESHOLD_PX) return;
    wheelZoomPixels = 0;
  }
  zoomTerminal(delta < 0 ? 'in' : 'out');
}

function stopTerminalSelectionGesture() {
  selectingWithMouse = false;
  window.removeEventListener('mouseup', stopTerminalSelectionGesture, true);
  window.removeEventListener('blur', stopTerminalSelectionGesture);
  if (pendingFontSize !== null) queueMicrotask(scheduleTerminalZoom);
}

function startTerminalSelectionGesture(event) {
  searchFocusToken++;
  if (event.button !== 0 || selectingWithMouse) return;
  selectingWithMouse = true;
  window.addEventListener('mouseup', stopTerminalSelectionGesture, true);
  window.addEventListener('blur', stopTerminalSelectionGesture);
}

function cancelTerminalZoom() {
  clearTimeout(zoomTimer);
  zoomTimer = null;
  pendingFontSize = null;
  wheelZoomPixels = 0;
  lastWheelZoomAt = -Infinity;
  stopTerminalSelectionGesture();
}

// --- Menu Handlers ---
async function copyTerminalText(text) {
  const selection = String(text || '');
  if (selection) {
    try {
      await navigator.clipboard.writeText(selection);
      toast.success('已复制');
    } catch {
      const textarea = document.createElement('textarea');
      textarea.value = selection;
      textarea.setAttribute('readonly', 'true');
      textarea.style.position = 'fixed';
      textarea.style.opacity = '0';
      textarea.style.pointerEvents = 'none';
      document.body.appendChild(textarea);
      try {
        textarea.select();
        if (!document.execCommand('copy')) {
          toast.error('复制失败');
          return false;
        }
        toast.success('已复制');
      } catch {
        toast.error('复制失败');
        return false;
      } finally {
        textarea.remove();
      }
    }
    return true;
  }
  return false;
}

async function handleCopy() {
  if (!term) return;
  await copyTerminalText(term.getSelection());
}

function handleTerminalContextMenu(event) {
  // Shift + 右键保留菜单入口，普通右键仍使用用户选择的智能复制。
  if (event.shiftKey || terminalThemeSettings.value.rightClickBehavior !== 'smart-copy') return;
  const selection = term?.getSelection?.() || '';
  if (!selection) return;

  event.preventDefault();
  event.stopImmediatePropagation();
  void handleCopyAndSafeInsert(selection);
}

async function handlePaste() {
  if (!term) return;
  const text = await navigator.clipboard.readText();
  term.paste(text);
}

async function handleCopyAndSafeInsert(selection) {
  const targetTerm = term;
  if (!targetTerm || !(await copyTerminalText(selection)) || term !== targetTerm) return;

  // Do not forward Enter or any terminal control sequence from a right-click insert.
  targetTerm.paste(String(selection).replace(/[\u0000-\u001F\u007F-\u009F\u2028\u2029]/g, ' '));
}
function handleSelectAll() {
  term?.selectAll();
}
function handleClear() {
  if (!term) return;
  term.write('\x1b[2J\x1b[H');
  markSearchBufferChanged();
  term.scrollToBottom();

}

function clearScrollback() {
  if (!term) return;
  term.write('\x1b[3J\x1b[2J\x1b[H');
  term.clear();
  markSearchBufferChanged();
  term.scrollToBottom();

  // Send empty newline to trigger shell to redraw the prompt
  sendData('\r');
}

function buildLogFilename(suffix = '', extension = 'log') {
  const now = new Date();
  const pad = (n) => String(n).padStart(2, '0');
  const timestamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}_${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  const rawName = sessionName.value || 'terminal';
  const safeName = rawName.replace(/[\\/:*?"<>|\s]+/g, '_');
  const suffixPart = suffix ? `_${suffix}` : '';
  return `${safeName}${suffixPart}_${timestamp}.${extension}`;
}

async function saveTerminalOutput() {
  if (!term) return;
  const path = await save({
    title: '保存终端输出',
    defaultPath: buildLogFilename()
  });
  if (!path) return;

  const buffer = term.buffer.active;
  const lines = [];
  for (let i = 0; i < buffer.length; i += 1) {
    const line = buffer.getLine(i);
    lines.push(line ? line.translateToString(true) : '');
  }
  const content = lines.join('\n');
  try {
    await invokeCommand('save_text_file', { path, content });
    toast.success('终端输出已保存');
  } catch (e) {
    toast.error(`保存失败: ${e}`);
  }
}

async function saveSerialReceiveData() {
  if (!isSerialSession.value) return;
  if (!serialRawReceiveBytes || serialRawReceiveChunks.value.length === 0) {
    toast.info('暂无串口接收数据');
    return;
  }
  const captureChunks = serialRawReceiveChunks.value.slice();
  const captureByteLength = captureChunks.reduce((total, chunk) => total + chunk.length, 0);
  const path = await save({
    title: '保存串口接收数据',
    defaultPath: buildLogFilename('recv-data', 'dat')
  });
  if (!path) return;
  try {
    const buffer = new Uint8Array(Math.min(SERIAL_SAVE_IPC_CHUNK_BYTES, captureByteLength));
    let bufferLength = 0;
    let isFirstChunk = true;

    const flushBuffer = async () => {
      if (bufferLength === 0) return;
      const command = isFirstChunk ? 'save_binary_file' : 'append_binary_file';
      const content = Array.from(buffer.subarray(0, bufferLength));
      await invokeCommand(command, { path, content });
      isFirstChunk = false;
      bufferLength = 0;
    };

    for (const sourceChunk of captureChunks) {
      let sourceOffset = 0;
      while (sourceOffset < sourceChunk.length) {
        const copyLength = Math.min(buffer.length - bufferLength, sourceChunk.length - sourceOffset);
        buffer.set(sourceChunk.subarray(sourceOffset, sourceOffset + copyLength), bufferLength);
        bufferLength += copyLength;
        sourceOffset += copyLength;
        if (bufferLength === buffer.length) {
          await flushBuffer();
        }
      }
    }
    await flushBuffer();
    toast.success(serialRawCaptureTruncated ? '串口接收数据已保存（仅包含最近 5 MB）' : '串口接收数据已保存');
  } catch (e) {
    toast.error(`保存失败: ${e}`);
  }
}

async function saveSerialIoLog() {
  if (!isSerialSession.value) return;
  const content = serialIoLogChunks.value.join('');
  if (!content) {
    toast.info('暂无串口收发日志');
    return;
  }
  const path = await save({
    title: '保存串口收发日志',
    defaultPath: buildLogFilename('io-log', 'log')
  });
  if (!path) return;
  try {
    await invokeCommand('save_text_file', { path, content });
    toast.success(serialIoLogTruncated ? '串口收发日志已保存（较早记录已被淘汰）' : '串口收发日志已保存');
  } catch (e) {
    toast.error(`保存失败: ${e}`);
  }
}

// Search calculations and exact counts share one worker result index.
const searchVisible = ref(false);
const searchText = ref('');
const searchOptions = ref({ matchCase: false, regex: false, wholeWord: false, incremental: true });
const searchInput = ref(null);
const searchBarRef = ref(null);
const searchInputFocused = ref(false);
const searchMatchCount = ref(0);
const searchCurrentMatch = ref(0);
const searchResultsPending = ref(false);
const searchError = ref('');
let searchInputDebounceTimer = null;
let searchRefreshTimer = null;
let searchUiToken = 0;
let searchRevealToken = null;
let searchFocusToken = 0;
let searchAddon = null;
let semanticHighlightAddon = null;
const searchDecorations = {
  matchBackground: '#38516c',
  activeMatchBackground: '#65568d',
};
const hasValidSearchKeyword = () => String(searchText.value ?? '').trim().length > 0;
const searchCountLabel = computed(() => searchError.value || (
  searchResultsPending.value
    ? `${searchCurrentMatch.value > 0 ? searchCurrentMatch.value : '…'}/…`
    : `${searchCurrentMatch.value}/${searchMatchCount.value}`
));
const resetSearchStats = () => {
  searchMatchCount.value = 0;
  searchCurrentMatch.value = 0;
  searchResultsPending.value = false;
  searchError.value = '';
};
const cancelSearchInputDebounce = () => {
  clearTimeout(searchInputDebounceTimer);
  searchInputDebounceTimer = null;
};
const cancelSearchScheduling = () => {
  cancelSearchInputDebounce();
  clearTimeout(searchRefreshTimer);
  searchRefreshTimer = null;
  searchUiToken++;
  searchRevealToken = null;
};
const scheduleSearchRefresh = () => {
  if (!props.active || !searchVisible.value || !hasValidSearchKeyword()) return;
  searchResultsPending.value = true;
  // Throttle rather than waiting indefinitely for a continuously printing shell.
  if (searchRefreshTimer) return;
  searchRefreshTimer = setTimeout(() => {
    searchRefreshTimer = null;
    if (searchInputDebounceTimer || searchRevealToken !== null) {
      scheduleSearchRefresh();
      return;
    }
    void performSearch(0, { reveal: false });
  }, SEARCH_REFRESH_MS);
};
const markSearchBufferChanged = () => searchAddon?.invalidate(true);
const scheduleSearchFromInput = () => {
  cancelSearchScheduling();
  searchAddon?.clearDecorations();
  resetSearchStats();
  if (!hasValidSearchKeyword()) return;
  searchResultsPending.value = true;
  searchInputDebounceTimer = setTimeout(() => {
    searchInputDebounceTimer = null;
    void performSearch();
  }, SEARCH_INPUT_DEBOUNCE_MS);
};
const normalizeSearchSelection = (selection) => {
  const text = String(selection || '')
    .replace(/\r\n?/g, '\n')
    .split('\n')
    .map((line) => line.trim())
    .filter(Boolean)
    .join(' ')
    .trim();
  if (!text) return '';
  return text.slice(0, SEARCH_SELECTION_MAX_LENGTH);
};

const getSearchTextFromSelection = () => {
  if (term?.hasSelection && !term.hasSelection()) return '';
  return normalizeSearchSelection(term?.getSelection?.());
};

const seedSearchTextFromSelection = () => {
  const selectedText = getSearchTextFromSelection();
  if (!selectedText) return false;
  if (searchText.value !== selectedText) {
    searchText.value = selectedText;
    resetSearchStats();
  }
  return true;
};

let webglAddon = null;
function releaseWebglRenderer() {
  if (!webglAddon) return;
  const canvases = [...(term?.element?.querySelectorAll('.xterm-screen canvas') || [])];
  const addon = webglAddon;
  webglAddon = null;
  addon.dispose();
  for (const canvas of canvases) {
    if (!canvas.isConnected) canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext();
  }
}
let webglLoading = false;
let webglUnavailable = false;
async function setTerminalRenderer(active) {
  if (!active) { releaseWebglRenderer(); return; }
  if (!term?.element || webglAddon || webglLoading || webglUnavailable || terminalDisposed) return;
  webglLoading = true;
  let addon;
  try {
    const { WebglAddon } = await import('@xterm/addon-webgl');
    if (!props.active || terminalDisposed || !term) return;
    addon = new WebglAddon();
    addon.onContextLoss(() => {
      webglUnavailable = true;
      if (webglAddon === addon) releaseWebglRenderer();
      scheduleLayoutFit(true, true);
    });
    term.loadAddon(addon);
    webglAddon = addon;
  } catch (error) {
    webglUnavailable = true;
    try { addon?.dispose(); } catch { /* Keep the default renderer. */ }
    console.debug('Terminal uses DOM rendering:', error);
  } finally {
    webglLoading = false;
    scheduleLayoutFit(true, true);
  }
}

let outputWriter = null;
let detachBinaryOutput = null;
let terminalDisposed = false;
const enqueueTerminalOutput = (chunk) => {
  if (!term || terminalDisposed || !chunk) return;
  if (!outputWriter) {
    outputWriter = createTerminalOutput({
      write: (text, done) => term.write(text, done),
      onParsed: handleTerminalOutputParsed,
    });
    if (terminalPerf) terminalPerf.output = outputWriter.stats;
  }
  outputWriter.enqueue(chunk);
};

function focusSearchInputSoon({ selectText = false } = {}) {
  const token = ++searchFocusToken;
  const previousFocus = document.activeElement;
  nextTick(() => {
    requestAnimationFrame(() => {
      if (token !== searchFocusToken || !searchVisible.value || !props.active) return;
      const currentFocus = document.activeElement;
      if (currentFocus !== previousFocus && currentFocus !== searchInput.value && currentFocus !== document.body) return;
      searchInput.value?.focus({ preventScroll: true });
      if (selectText) searchInput.value?.select?.();
    });
  });
}

function openSearch({ seedFromSelection = true } = {}) {
  const wasVisible = searchVisible.value;
  const seeded = seedFromSelection ? seedSearchTextFromSelection() : false;
  searchVisible.value = true;
  searchInputFocused.value = true;
  focusSearchInputSoon({ selectText: seeded });
  if (hasValidSearchKeyword()) scheduleSearchFromInput();
  else resetSearchStats();
  if (!wasVisible) {
    setTimeout(() => handleResize(), 100);
  }
}

function openSearchFromMenu(event) {
  const targetSessionId = event?.detail?.sessionId;
  if (targetSessionId && targetSessionId !== props.sessionId) return;
  openSearch();
}

function closeSearch() {
  searchFocusToken++;
  cancelSearchScheduling();
  searchInputFocused.value = false;
  searchInput.value?.blur();
  searchVisible.value = false;
  searchAddon?.clearDecorations();
  resetSearchStats();
  nextTick(() => {
    requestAnimationFrame(() => term?.focus());
  });
  setTimeout(() => handleResize(), 100);
}

function handleSearchInputFocus() {
  searchInputFocused.value = true;
}

function handleSearchInputBlur() {
  searchFocusToken++;
  searchInputFocused.value = false;
}

function handleSearchInput() {
  if (!hasValidSearchKeyword()) {
    cancelSearchScheduling();
    searchAddon?.clearDecorations();
    resetSearchStats();
    return;
  }
  if (searchOptions.value.incremental) {
    scheduleSearchFromInput();
  }
}

function toggleSearchOption(optionKey) {
  searchOptions.value[optionKey] = !searchOptions.value[optionKey];
  if (searchVisible.value && hasValidSearchKeyword()) {
    scheduleSearchFromInput();
  }
}

async function performSearch(direction = 0, { reveal = true } = {}) {
  if (!searchAddon || !hasValidSearchKeyword()) return;
  const token = ++searchUiToken;
  if (reveal) searchRevealToken = token;
  searchResultsPending.value = true;
  searchError.value = '';
  const canReveal = () => reveal && token === searchUiToken && props.active && searchVisible.value
    && !!searchBarRef.value?.contains(document.activeElement);
  const keyword = searchText.value;
  const options = {
    caseSensitive: searchOptions.value.matchCase,
    regex: searchOptions.value.regex,
    wholeWord: searchOptions.value.wholeWord,
    decorations: searchDecorations,
    reveal: canReveal,
  };
  try {
    let result = await searchAddon.find(keyword, options, direction);
    // A resize can cancel the worker query while the search bar still owns focus.
    while (!result && canReveal()) result = await searchAddon.find(keyword, options, direction);
    if (token !== searchUiToken || !searchVisible.value) return;
    if (!result) { scheduleSearchRefresh(); return; }
    searchMatchCount.value = result.count;
    searchCurrentMatch.value = result.current;
    searchResultsPending.value = !!result.stale;
    if (result.stale) scheduleSearchRefresh();
  } catch (error) {
    if (token !== searchUiToken) return;
    resetSearchStats();
    searchError.value = error.message === 'invalid-regex' ? '正则无效' : error.message;
  } finally {
    if (searchRevealToken === token) searchRevealToken = null;
  }
}
function findNext() { cancelSearchInputDebounce(); void performSearch(1); }
function findPrev() { cancelSearchInputDebounce(); void performSearch(-1); }

function handleSearchKeydown(e) {
  if (e.isComposing) return;

  const key = String(e.key || '').toLowerCase();
  if (key === 'enter') {
    e.preventDefault();
    findNext();
    return;
  }

  if (e.key === 'Escape') {
    e.preventDefault();
    closeSearch();
    return;
  }

  if (e.shiftKey && key === 'j') {
    e.preventDefault();
    findPrev();
    return;
  }

  if (e.shiftKey && key === 'k') {
    e.preventDefault();
    findNext();
  }
}

function isSearchInputActive() {
  return !!searchInput.value && document.activeElement === searchInput.value;
}

function isTerminalFocused() {
  const activeElement = document.activeElement;
  return !!activeElement && !!terminalContainer.value?.contains(activeElement);
}

function normalizeTerminalShortcutEvent(event) {
  const parts = [];
  if (event.ctrlKey) parts.push('Ctrl');
  if (event.shiftKey) parts.push('Shift');
  if (event.altKey) parts.push('Alt');
  if (event.metaKey) parts.push('Meta');

  if (['Control', 'Shift', 'Alt', 'Meta'].includes(event.key)) return '';
  let key = event.key === ' ' ? 'Space' : String(event.key || '');
  if (key === 'Esc') key = 'Escape';
  if (key.length === 1) key = key.toUpperCase();
  parts.push(key);
  return parts.join('+');
}

function matchesTerminalShortcut(event, binding) {
  const expected = String(binding || '').trim().replace(/\s+/g, '').toLowerCase();
  if (!expected) return false;
  return normalizeTerminalShortcutEvent(event).replace(/\s+/g, '').toLowerCase() === expected;
}

function handleTerminalCustomKeyEvent(event) {
  if (event.type !== 'keydown' || event.isComposing) return true;

  if (matchesTerminalShortcut(event, quickHintActivateBinding.value)) {
    event.preventDefault();
    event.stopPropagation();
    void enqueueTerminalInput(activateQuickHintSelection).catch((error) => {
      console.error('Activate terminal suggestion failed:', error);
    });
    return false;
  }

  if (props.active && event.ctrlKey && !event.altKey && !event.metaKey) {
    const key = event.key;
    const action = key === '+' || (!event.shiftKey && key === '=') ? 'in'
      : !event.shiftKey && key === '-' ? 'out'
      : !event.shiftKey && key === '0' ? 'reset' : null;
    if (action) {
      event.preventDefault();
      event.stopPropagation();
      zoomTerminal(action);
      return false;
    }
  }

  const key = String(event.key || '').toLowerCase();
  if (event.ctrlKey && event.shiftKey && key === 'c') {
    event.preventDefault();
    event.stopPropagation();
    void handleCopy();
    return false;
  }

  return true;
}

function handleKeydown(e) {
  const searchInputActive = isSearchInputActive();
  const terminalFocused = isTerminalFocused();
  const ownsKeyboardContext = searchInputActive || terminalFocused || contextMenuOpen.value;

  if (!ownsKeyboardContext) return;

  if (e.ctrlKey && e.shiftKey && (e.key === 'c' || e.key === 'C') && terminalFocused && !searchInputActive) {
    e.preventDefault();
    e.stopPropagation();
    void handleCopy();
    return;
  }

  // Ctrl+Shift+F to toggle search
  if (e.ctrlKey && e.shiftKey && (e.key === 'F' || e.key === 'f')) {
    e.preventDefault();
    openSearch();
  }
  else if (e.key === 'Escape' && searchVisible.value) {
    e.preventDefault();
    closeSearch();
  }
}

function sendResizeIfNeeded(cols, rows) {
  if (cols < 2 || rows < 2) return;
  const session = sshStore.sessions.find(s => s.id === props.sessionId);
  if (session?.status !== 'connected') return;
  if (cols === lastSentCols && rows === lastSentRows) return;
  lastSentCols = cols;
  lastSentRows = rows;
  const command = session.isSplitChild ? 'resize_ssh_shell_channel' : 'resize_ssh';
  const payload = session.isSplitChild
    ? { rootSessionId: session.workspaceSessionId || session.parentId, channelId: props.sessionId, cols, rows }
    : { sessionId: props.sessionId, cols, rows };
  invokeCommand(command, payload).catch(() => { });
}

let resizeTimeout = null;
let layoutFitRafId = null;
let forceLayoutFit = false;
let waitForLayoutPaint = false;
function doFit(options = {}) {
  if (fitAddon && term?.element) {
    if (terminalContainer.value && terminalContainer.value.clientHeight > 2 && terminalContainer.value.clientWidth > 2) {
      try {
        const force = options.force === true;
        const now = performance.now();
        const width = terminalContainer.value.clientWidth;
        const height = terminalContainer.value.clientHeight;
        if (
          !force &&
          width === lastFittedContainerWidth &&
          height === lastFittedContainerHeight &&
          now - lastFitAt < 120
        ) {
          return;
        }

        const dims = fitAddon.proposeDimensions();
        if (!dims || dims.rows <= 1 || dims.cols <= 1) return;

        if (
          !force &&
          dims.cols === lastProposedCols &&
          dims.rows === lastProposedRows &&
          dims.cols === term.cols &&
          dims.rows === term.rows
        ) {
          lastFittedContainerWidth = width;
          lastFittedContainerHeight = height;
          lastFitAt = now;

          scheduleQuickHintPositionUpdate();
          return;
        }

        lastFittedContainerWidth = width;
        lastFittedContainerHeight = height;
        lastFitAt = now;
        lastProposedCols = dims.cols;
        lastProposedRows = dims.rows;

        if (dims.cols !== term.cols || dims.rows !== term.rows) {
          // Old selection coordinates no longer identify the same text after reflow.
          if (dims.cols !== term.cols && dims.rows === term.rows && term.hasSelection()) term.clearSelection();
          fitAddon.fit();
        }
        if (options.sync !== false) sendResizeIfNeeded(term.cols, term.rows);


        scheduleQuickHintPositionUpdate();
      } catch (e) {
        console.error('Fit error:', e);
      }
    }
  }
}

function runDragFit() {
  lastDragFitAt = performance.now();
  doFit();
}

function scheduleDragFit() {
  if (dragFitRafId) return;

  dragFitRafId = requestAnimationFrame(() => {
    dragFitRafId = null;
    const now = performance.now();
    const elapsed = now - lastDragFitAt;

    if (elapsed >= DRAG_FIT_MIN_INTERVAL) {
      runDragFit();
      return;
    }

    const wait = DRAG_FIT_MIN_INTERVAL - elapsed;
    if (dragFitTimerId) clearTimeout(dragFitTimerId);
    dragFitTimerId = setTimeout(() => {
      dragFitTimerId = null;
      runDragFit();
    }, wait);
  });
}

function handleResize() {
  if (!props.active || webglLoading) return;
  if (resizeTimeout) clearTimeout(resizeTimeout);
  if (isLayoutDragging) {
    if (deferLayoutFit) {
      return;
    }
    scheduleDragFit();
    return;
  }
  resizeTimeout = setTimeout(() => {
    resizeTimeout = null;
    scheduleLayoutFit();
  }, 80);
}

function scheduleLayoutFit(force = false, waitForPaint = false) {
  if (!props.active || terminalDisposed) return;
  forceLayoutFit ||= force;
  waitForLayoutPaint ||= waitForPaint;
  if (webglLoading || (isLayoutDragging && deferLayoutFit)) return;
  if (resizeTimeout) {
    clearTimeout(resizeTimeout);
    resizeTimeout = null;
  }
  if (layoutFitRafId) return;
  layoutFitRafId = requestAnimationFrame(() => {
    layoutFitRafId = null;
    if (!props.active || webglLoading || (isLayoutDragging && deferLayoutFit)) return;
    if (waitForLayoutPaint) {
      waitForLayoutPaint = false;
      scheduleLayoutFit();
      return;
    }
    const force = forceLayoutFit;
    forceLayoutFit = false;
    doFit({ force });
  });
}

function handleLayoutResize(event) {
  const displayScaleChanged = event?.detail?.force === true;
  scheduleLayoutFit(displayScaleChanged, displayScaleChanged);
}

function handleLayoutDragging(event) {
  const source = event?.detail?.source || 'layout';
  if (event?.detail?.dragging) {
    layoutDragSources.set(source, event?.detail?.deferFit !== false);
  } else {
    layoutDragSources.delete(source);
  }
  isLayoutDragging = layoutDragSources.size > 0;
  deferLayoutFit = isLayoutDragging && [...layoutDragSources.values()].some(Boolean);
  if (isLayoutDragging && deferLayoutFit) {
    // A resize callback queued before the gesture must not reflow the terminal mid-drag.
    if (resizeTimeout) clearTimeout(resizeTimeout);
    resizeTimeout = null;
    if (layoutFitRafId) cancelAnimationFrame(layoutFitRafId);
    layoutFitRafId = null;
    if (dragFitRafId) cancelAnimationFrame(dragFitRafId);
    dragFitRafId = null;
    if (dragFitTimerId) clearTimeout(dragFitTimerId);
    dragFitTimerId = null;
  }
  if (!isLayoutDragging) {
    deferLayoutFit = false;
    if (dragFitRafId) {
      cancelAnimationFrame(dragFitRafId);
      dragFitRafId = null;
    }
    if (dragFitTimerId) {
      clearTimeout(dragFitTimerId);
      dragFitTimerId = null;
    }
    if (forceLayoutFit) scheduleLayoutFit();
  }
}

watch(() => props.active, (active) => {
  void setTerminalRenderer(active);
  semanticHighlightAddon?.setActive(active);
  if (active) {
    scheduleSearchRefresh();
    searchAddon?.scheduleDecorations();
    scheduleLayoutFit(true);
    return;
  }
  cancelTerminalZoom();
  closeQuickHint();
  clearTimeout(resizeTimeout);
  resizeTimeout = null;
});

watch(() => props.focused, (focused) => {
  if (!focused) closeQuickHint();
});

watch(() => [commandHistoryStore.enabled, commandHistoryStore.entries, commandKnowledgeStore.entries], () => {
  if (currentInputBuffer.value) scheduleQuickHintUpdate(currentInputBuffer.value, { refresh: true });
});

// --- Context Menu ---
const handleMenuSelect = async (key) => {
  switch (key) {
    case 'copy': await handleCopy(); break;
    case 'paste': await handlePaste(); break;
    case 'select-all': handleSelectAll(); break;
    case 'find': openSearch(); break;
    case 'clear': handleClear(); break;
    case 'clear-scrollback': clearScrollback(); break;
    case 'save-log': await saveTerminalOutput(); break;
    case 'serial-toggle-receive': toggleSerialReceiveVisible(); break;
    case 'serial-save-data': await saveSerialReceiveData(); break;
    case 'serial-save-log': await saveSerialIoLog(); break;
  }
  // Re-focus terminal after menu closes (except find which opens search bar)
  if (key !== 'find') {
    requestAnimationFrame(() => { term?.focus(); });
  }
};

async function executeKnowledgeCommand(detail, command) {
  const text = String(command || '').trim();
  if (!text) return;
  let payload = '\r';
  if (/[\r\n]/.test(text)) {
    const replacement = await prepareTerminalReplacement(text, { execute: true });
    if (!replacement) return;
    payload = replacement.payload;
  } else {
    if (!await replaceCurrentTerminalLine(text)) return;
    if (!await waitForShellCompletion()) {
      toast.warning('填入结果尚未确认，请核对终端内容后再执行');
      return;
    }
  }
  const historySnapshot = createHistorySnapshot(text, 'knowledge');

  closeQuickHint();

  const matched = findMatchedCommandInPayload(text, knowledgeSensitiveRules.value);
  const requiresTerminalConfirmation = matched
    && (!detail?.securityConfirmed || matched.severity === 'critical');
  if (requiresTerminalConfirmation) {
    openSecurityModal(matched, payload, historySnapshot, detail?.id);
    return;
  }

  const sent = await forwardTerminalInput(payload, text);
  if (sent) {
    rememberSubmittedLine();
    resetCurrentInputState();
    scheduleSubmittedCommandRecord(historySnapshot);
    recordKnowledgeUsage(detail?.id);
  } else disposeHistorySnapshot(historySnapshot);
  term?.focus();
}

function handleKnowledgeCommandEvent(event) {
  const detail = event?.detail;
  if (detail?.sessionId && detail.sessionId !== props.sessionId) return;

  const command = detail?.command;
  if (typeof command !== 'string' || !command || !commandKnowledgeStore.loaded) return;
  // 面板确认或切换会话后，按当前条目再次核验，不允许旧事件执行已变更的命令。
  const entry = commandKnowledgeStore.entries.find(item => item.id === detail.id);
  if (!entry || entry.ruleKind || detail.sessionId !== props.sessionId) return;
  const resolved = resolveTemplate(entry, detail.parameters);
  if (!resolved.ready || resolved.command !== command) return;
  if (detail.execute && (!canExecuteKnowledge(entry) || !detail.securityConfirmed)) return;

  if (detail?.execute) {
    void enqueueTerminalInput(() => executeKnowledgeCommand(detail, command));
    return;
  }

  void enqueueTerminalInput(async () => {
    if (await replaceCurrentTerminalLine(command)) recordKnowledgeUsage(detail?.id);
  });
}

onMounted(async () => {
  loadSyncInputState();
  void commandKnowledgeStore.loadEntries();
  void commandHistoryStore.loadEntries();
  loadSerialReceivePreference();

  const cacheKey = props.sessionId;
  const cached = terminalCache.get(cacheKey);
  const session = sshStore.sessions.find(s => s.id === props.sessionId);
  const config = session?.config || {};
  const configuredFontSize = Number(config.font_size);
  baseFontSize = Number.isFinite(configuredFontSize) && configuredFontSize > 0 ? configuredFontSize : 14;
  const fontFamily = buildTerminalFontFamily(config.font_family);

  if (cached) {
    safeUnlisten(cached.unlistenTerminalTransferRequest);
    term = cached.term;
    fitAddon = cached.fitAddon;
    searchAddon = cached.searchAddon;
    termTitleDisposable = cached.termTitleDisposable || null;
    termDataDisposable = cached.termDataDisposable || null;
    termResizeDisposable = cached.termResizeDisposable || null;
    termCursorMoveDisposable = cached.termCursorMoveDisposable || null;
    termScrollDisposable = cached.termScrollDisposable || null;
    unlistenData = cached.unlistenData;
    unlistenDebug = cached.unlistenDebug;
    unlistenConnected = cached.unlistenConnected;
    unlistenClosed = cached.unlistenClosed;
    unlistenError = cached.unlistenError;
    unlistenSerialDataSent = cached.unlistenSerialDataSent;
    unlistenSerialStatus = cached.unlistenSerialStatus;
    unlistenSerialOperationError = cached.unlistenSerialOperationError;
    textDecoder = cached.textDecoder || textDecoder;
    serialSendLogDecoder = cached.serialSendLogDecoder || serialSendLogDecoder;

    if (terminalContainer.value) {
      terminalContainer.value.innerHTML = '';
      if (term?.element) {
        terminalContainer.value.appendChild(term.element);
      } else {
        term.open(terminalContainer.value);
      }
    }

    term.options.fontFamily = fontFamily;
    applyTerminalTheme();
    term?.attachCustomKeyEventHandler?.(handleTerminalCustomKeyEvent);

  }

  const isCached = !!cached;

  if (!isCached) {
    // 2. Configure Decoder
    if (config.encoding && config.encoding !== 'UTF-8') {
      try {
        textDecoder = new TextDecoder(config.encoding);
        serialSendLogDecoder = new TextDecoder(config.encoding);
      } catch (e) {
        console.error('Invalid encoding:', config.encoding);
        toast.warn(`编码 '${config.encoding}' 不受支持，已使用 UTF-8`);
      }
    }

    // 3. Initialize Terminal with Config
    term = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      cursorWidth: 2,
      cursorInactiveStyle: 'outline',
      fontSize: baseFontSize,
      fontFamily,
      fontWeight: 'normal',
      fontWeightBold: 'bold',
      lineHeight: 1.0,
      letterSpacing: 0,
      customGlyphs: true,
      theme: getTerminalTheme(terminalThemeSettings.value.theme, isDark.value),
      allowProposedApi: true,
      // 只在创建时应用，调低偏好不能截断其他已打开终端的历史。
      scrollback: terminalThemeSettings.value.scrollback,
      cols: 120,
      rows: 40,
      // iGPU optimizations: skip transparency blending, skip bold-bright conversion
      allowTransparency: true,
      drawBoldTextInBrightColors: false,
      minimumContrastRatio: TERMINAL_MIN_CONTRAST_RATIO
    });

    fitAddon = new FitAddon();
    unicode11Addon = new Unicode11Addon();
    searchAddon = new TerminalSearch({
      onInvalidate: scheduleSearchRefresh,
      visible: () => props.active && searchVisible.value,
    });

    term.loadAddon(fitAddon);
    term.loadAddon(unicode11Addon);
    term.unicode.activeVersion = '11';
    term.loadAddon(searchAddon);
    term.loadAddon(new WebLinksAddon());

    term.attachCustomKeyEventHandler(handleTerminalCustomKeyEvent);

    if (config.protocol === 'local' && config.local_profile === 'cmd') {
      term.parser.registerOscHandler(9, payload => {
        if (!payload.startsWith('9;')) return false;
        const directory = payload.slice(2);
        const session = sshStore.getSession(props.sessionId);
        if (session && (session.status === 'connected' || session.status === 'connecting')) {
          session.cmdCwd = /^[a-z]:[\\/]/i.test(directory) && directory.length <= 4096
            && !/[\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/.test(directory) ? directory : '';
        }
        return true;
      });
    }

    // Intercept Title Changes for Directory Tracking
    termTitleDisposable = term.onTitleChange((title) => {
      // Heuristic: Many shells set title to "user@host: /path" or just "/path"
      // We look for a pattern starting with / or ~
      // Also handle "root@host:~" where path is ~
      let path = '';
      if (title.startsWith('/')) {
        path = title;
      } else if (title.includes(':')) {
        // Try extracting after colon
        const parts = title.split(':');
        const last = parts[parts.length - 1].trim();
        // Check for common path indicators
        if (last.startsWith('/') || last.startsWith('~')) {
          path = last;
        } else if (last === 'root') {
          // Edge case: some configs just set title to user?
        }
      }

      // Fix: Normalize path via simple string ops if needed
      if (path && path.includes(' ')) {
        // Sometimes title includes other info? Assume path is first valid token?
        // Actually, paths can have spaces. Let's trust the title for now.
      }

      if (path) {
        sshStore.updateSessionCwd(props.sessionId, path);
      }
    });

    term.open(terminalContainer.value);
    // Size the empty grid before WebGL allocates a framebuffer for it.
    if (props.active) doFit({ force: true, sync: false });
    focusTerminalSurface();
    applyTerminalTheme();

    // Handle user input
    processTerminalInput = async (data, { pasteConfirmed = false } = {}) => {
      try {
        if (terminalTransferOwned.value) return;
        const session = sshStore.sessions.find(s => s.id === props.sessionId);
        const isConnected = session?.status === 'connected';

        if (!isConnected) {
          if (isSerialSession.value && session?.status === 'connecting') return;
          if (session?.status === 'connecting' && session?.isSplitChild) {
            sendData(data);
            return;
          }
          const isEnter = data === '\r' || data === '\n';
          if (isEnter) {
            reconnectAfterDisconnect();
            return;
          }
          if (!reconnectPromptShown.value) {
            term.write('\r\n\x1b[33m当前会话已断开，按 Enter 键重连。\x1b[0m\r\n');
            markSearchBufferChanged();
            reconnectPromptShown.value = true;
          }

          return;
        }

        if (shouldLockInputByPrimaryMode()) {
          notifyPrimaryLockIfNeeded();
          return;
        }

        if (isSerialSession.value) {
          closeQuickHint();
          resetCurrentInputState();
          await forwardTerminalInput(data);
          return;
        }

        if (securityModalVisible.value || pendingLargePaste.value) {
          return;
        }

        if (!pasteConfirmed) {
          const info = describeLargeTerminalPaste(data);
          if (info) {
            closeQuickHint();
            pendingLargePaste.value = { data, info };
            return;
          }
        }

        if (term?.buffer?.active?.type === 'alternate') {
          closeQuickHint();
          resetCurrentInputState();
          const matched = data.length > 1 && /[\r\n]/.test(data) && !isCurrentSessionSyncSource()
            ? findMatchedCommandInPayload(data, knowledgeSensitiveRules.value)
            : null;
          if (matched) openSecurityModal(matched, data);
          else await forwardTerminalInput(data);
          return;
        }

        if (quickHintVisible.value && quickHintFocused.value) {
          if (data === '\x1b[A' || data === '\x1bOA') {
            moveQuickHintSelection(-1);
            return;
          }
          if (data === '\x1b[B' || data === '\x1bOB') {
            moveQuickHintSelection(1);
            return;
          }
          if (data === '\x1b') {
            quickHintDismissedInput = currentInputBuffer.value;
            closeQuickHint();
            return;
          }
          if (data === '\r' || data === '\n' || data === '\t') {
            await applyQuickHintSelection();
            return;
          }

          // 继续编辑时退出选择模式，让同一个弹层随匹配结果更新。
          quickHintFocused.value = false;
        } else if (quickHintVisible.value && data === '\x1b') {
          quickHintDismissedInput = currentInputBuffer.value;
          closeQuickHint();
          return;
        }

        if (isTerminalHistoryNavigation(data)) {
          // 未通过快捷键进入选择模式时，方向键始终属于 shell history。
          quickHintHistoryNavigation = true;
          closeQuickHint();
        }

        const isEnter = data === '\r' || data === '\n';
        const bracketedPaste = data.startsWith('\x1b[200~') && data.endsWith('\x1b[201~');
        const isPasteWithNewline = (!bracketedPaste || !terminalReplacementOptions().bracketedPaste)
          && data.length > 1 && /[\r\n]/.test(data);
        const routedBySync = isCurrentSessionSyncSource();

        if (routedBySync && isPasteWithNewline) {
          resetCurrentInputState();
          closeQuickHint();
          await forwardTerminalInput(data);
          return;
        }

        if (!routedBySync && isPasteWithNewline) {
          const matched = findMatchedCommandInPayload(data, knowledgeSensitiveRules.value);
          if (matched) {
            openSecurityModal(matched, data);
            return;
          }
          resetCurrentInputState();
          closeQuickHint();
          await forwardTerminalInput(data);
          return;
        }

        if (isEnter) {
          const synchronized = await waitForShellCompletion();
          if (terminalDisposed || terminalTransferOwned.value || currentSession.value?.status !== 'connected') return;
          if (!synchronized && shellCompletionSyncPending?.expected !== null && shellCompletionSyncPending?.expected !== undefined) {
            const actual = readCurrentTerminalInput();
            if (actual) currentInputState.value = { text: actual.text, cursor: actual.cursor, reliable: true };
            else currentInputState.value = { text: '', cursor: 0, reliable: false };
            cancelShellCompletionSync();
            toast.warning('填入结果尚未确认，请核对终端内容后再按 Enter');
            return;
          }
          reconcileInputAnchor();
          const command = synchronized ? currentInputBuffer.value : '';
          const historySnapshot = createHistorySnapshot(command, 'terminal', !synchronized && !!readCurrentTerminalInput());
          if (!synchronized && shellCompletionSyncPending && inputLineAnchor && knowledgeSensitiveRules.value.length) {
            const critical = knowledgeSensitiveRules.value.some((rule) => rule.severity === 'critical');
            openSecurityModal({
              content: 'Shell 尚未回显最新输入，无法核对命令内容。请确认终端中的命令。',
              severity: critical ? 'critical' : 'warning',
              unverified: true,
            }, data, historySnapshot);
            return;
          }
          const matched = findMatchedCommandInPayload(command, knowledgeSensitiveRules.value);
          if (matched && !routedBySync) {
            openSecurityModal(matched, data, historySnapshot);
            return;
          }
          quickHintDismissedInput = currentInputBuffer.value;
          closeQuickHint();
          const sent = await forwardTerminalInput(data, command || null);
          if (sent) {
            rememberSubmittedLine();
            resetCurrentInputState();
            scheduleSubmittedCommandRecord(historySnapshot);
          } else disposeHistorySnapshot(historySnapshot);
          return;
        }

        if (data === '\u0003') {
          cancelShellCompletionSync();
          resetCurrentInputState();
          closeQuickHint();
          await forwardTerminalInput(data);
          return;
        }

        const isControlSequence = data.startsWith('\x1b') || /^[\u0000-\u001F\u007F]$/.test(data);
        if (!isControlSequence || bracketedPaste || data === '\u007f' || data === '\b') {
          quickHintHistoryNavigation = false;
        }
        captureInputLinePrefix();
        const previous = currentInputState.value;
        currentInputState.value = updateTerminalInputState(previous, data);
        if (isLocalSession.value && currentSession.value?.config?.local_profile === 'cmd'
          && ['\u0001', '\u0005', '\u000b', '\u0015', '\u0017'].includes(data)) {
          currentInputState.value = { ...previous, reliable: false };
        }
        if (bracketedPaste && /[\r\n]/.test(data)) {
          const inserted = data.slice(6, -6).replace(/\r\n|\r/g, '\n');
          const characters = Array.from(previous.text);
          const text = characters.slice(0, previous.cursor).join('') + inserted + characters.slice(previous.cursor).join('');
          currentInputState.value = { text, cursor: previous.cursor + Array.from(inserted).length, reliable: previous.reliable };
        }
        if (!currentInputState.value.reliable && inputLineAnchor) {
          beginShellCompletionSync(previous.reliable ? previous : readCurrentTerminalInput());
        } else if (shellCompletionSyncPending?.expected != null) {
          shellCompletionSyncPending.expected = currentInputBuffer.value;
        }
        scheduleQuickHintUpdate(currentInputBuffer.value);
        if (!await forwardTerminalInput(data)) {
          currentInputState.value = previous;
          cancelShellCompletionSync();
          closeQuickHint();
        }
      } catch (error) {
        console.error('Security interceptor fallback:', error);
        closeQuickHint();
        resetCurrentInputState();
      }
    };
    termDataDisposable = term.onData(data => {
      if (!isSerialSession.value && isTerminalProtocolReport(data)) void sendData(data);
      else if (isSerialSession.value) void processTerminalInput?.(data);
      else void enqueueTerminalInput(() => processTerminalInput?.(data));
    });

    // Handle resize
    termResizeDisposable = term.onResize(({ cols, rows }) => {
      if (cols < 2 || rows < 2) return; // Ignore invalid sizes

      sendResizeIfNeeded(cols, rows);
      scheduleQuickHintPositionUpdate();
    });

    termCursorMoveDisposable = term.onCursorMove(() => {
      scheduleQuickHintPositionUpdate();
    });

    termScrollDisposable = term.onScroll(() => {
      scheduleQuickHintPositionUpdate();
    });

    // Listen for backend data
    const receiveData = (payload) => {
      if (terminalDisposed) return;
      if (terminalPerf?.lastInputAt) {
        // The next output is a latency hint, not proof of a specific key echo.
        terminalPerf.inputToNextOutputMs = performance.now() - terminalPerf.lastInputAt;
        terminalPerf.lastInputAt = 0;
      }
      // console.log('Terminal Data:', payload);
      if (Array.isArray(payload) || payload instanceof Uint8Array) {
        const rawBytes = payload instanceof Uint8Array ? payload : new Uint8Array(payload);
        const decoded = textDecoder.decode(rawBytes, { stream: true });
        recordSerialReceive(decoded, payload.length, rawBytes);
        if (!isSerialSession.value || serialReceiveVisible.value) {
          enqueueTerminalOutput(isSerialSession.value ? renderSerialReceive(rawBytes, decoded) : decoded);
        }
      } else if (typeof payload === 'string') {
        const rawBytes = serialTextEncoder.encode(payload);
        recordSerialReceive(payload, rawBytes.length, rawBytes);
        if (!isSerialSession.value || serialReceiveVisible.value) {
          enqueueTerminalOutput(isSerialSession.value ? renderSerialReceive(rawBytes, payload) : payload);
        }
      }
    };
    unlistenData = await listenTerminalEvent(`ssh-data-${props.sessionId}`, receiveData);
    if (terminalDisposed) return;
    if ((isLocalSession.value || !config.protocol || config.protocol.toLowerCase() === 'ssh') && isTauriRuntime()) {
      const detach = await attachTerminalOutput({
        sessionId: props.sessionId, invoke: invokeCommand, listen: listenEvent,
        onError: (error) => {
          if (!terminalDisposed) toast.error('终端输出暂时中断，请检查会话状态');
          console.error('Terminal output failed:', error);
        },
        consume: async (bytes) => {
          receiveData(bytes);
          await outputWriter?.idle();
        },
      });
      if (terminalDisposed) {
        void detach();
        safeUnlisten(unlistenData);
        return;
      }
      detachBinaryOutput = detach;
    }

    // Debug listener
    unlistenDebug = await listenTerminalEvent(`ssh-debug-${props.sessionId}`, (msg) => {
      console.log(`[SSH-DEBUG]`, msg);
    });

    unlistenConnected = await listenTerminalEvent(`ssh-connected-${props.sessionId}`, () => {
      clearSerialAutoReconnect();
      serialAutoReconnectAttempt = 0;
      sshStore.setSessionStatus(props.sessionId, 'connected');
      lastSentCols = 0;
      lastSentRows = 0;
      if (props.active) scheduleLayoutFit(true);
      else if (term) sendResizeIfNeeded(term.cols, term.rows);
      focusTerminalSurface();
    });

    unlistenClosed = await listenTerminalEvent(`ssh-closed-${props.sessionId}`, async (reason) => {
      flushSerialPendingCr();
      stopSerialPeriodicSend();
      const applicationClosed = reason === 'closed by application';
      if (isSerialSession.value) {
        serialStatus.value = createSerialStatus();
        serialDtrEnabled.value = false;
        serialRtsEnabled.value = false;
        serialBreakEnabled.value = false;
        // 主动重连会先关掉旧句柄，其关闭事件不能覆盖新一轮的连接状态。
        if (applicationClosed && currentSession.value?.status === 'connecting') return;
      }
      sshStore.setSessionStatus(props.sessionId, 'disconnected');
      reconnectPromptShown.value = false;
      if (isSerialSession.value && !applicationClosed) scheduleSerialAutoReconnect();
      await detachBinaryOutput?.flush();
      await outputWriter?.idle();
      if (terminalDisposed || !term || (isSerialSession.value && currentSession.value?.status !== 'disconnected')) return;
      resetCurrentInputState();
      closeQuickHint();
      lastSubmittedLine?.marker.dispose();
      lastSubmittedLine = null;
      lastVerifiedHistoryLine?.dispose();
      lastVerifiedHistoryLine = null;
      for (const record of pendingHistoryRecords) finishHistoryRecord(record, false);
      term.write(`\r\n\x1b[31m${formatCloseReason(reason)}\x1b[0m\r\n`);
      term.write(`\x1b[33m按 Enter 键尝试${isLocalSession.value ? '重新启动' : '重连'}。\x1b[0m\r\n`);
      markSearchBufferChanged();
    });

    // Listen for errors
    unlistenError = await listenTerminalEvent(`ssh-error-${props.sessionId}`, (err) => {
      // A rejected input is not a transport close. Only ssh-closed may end an
      // established session; startup errors still update a connecting session.
      if (currentSession.value?.status === 'connected') {
        toast.error(`终端提示：${err}`);
        return;
      }
      flushSerialPendingCr();
      stopSerialPeriodicSend();
      serialStatus.value = { ...serialStatus.value, rxRate: 0, txRate: 0, capturing: false, sendingFile: false };
      sshStore.setSessionStatus(props.sessionId, 'disconnected');
      reconnectPromptShown.value = false;
      term.write(`\r\n\x1b[31mError: ${err}\x1b[0m\r\n`);
      term.write('\x1b[33m按 Enter 键尝试重连。\x1b[0m\r\n');
      markSearchBufferChanged();
      toast.error(`会话错误：${err}`);

      scheduleSerialAutoReconnect();
    });

    unlistenSerialDataSent = await listenTerminalEvent(`serial-data-sent-${props.sessionId}`, (payload) => {
      if (Array.isArray(payload)) {
        const bytes = new Uint8Array(payload);
        const decoded = serialSendLogDecoder.decode(bytes, { stream: true });
        recordSerialSend(decoded, payload.length, bytes);
        renderSerialLocalEcho(bytes, decoded);
      } else if (typeof payload === 'string') {
        recordSerialSend(payload, serialTextEncoder.encode(payload).length);
        renderSerialLocalEcho(serialTextEncoder.encode(payload), payload);
      }
    });

    unlistenSerialStatus = await listenTerminalEvent(`serial-status-${props.sessionId}`, (payload) => {
      if (!payload || typeof payload !== 'object') return;
      serialStatus.value = { ...serialStatus.value, ...payload };
      if (payload.sendingFile) stopSerialPeriodicSend();
    });

    unlistenSerialOperationError = await listenTerminalEvent(`serial-operation-error-${props.sessionId}`, (error) => {
      toast.error(`串口后台操作失败：${error}`);
    });

    // Listen for Global Menu Global Events
    if (terminalDisposed) return;
    window.addEventListener('term:copy', handleCopy);
    window.addEventListener('term:paste', handlePaste);
    window.addEventListener('term:select-all', handleSelectAll);

    // Focus this terminal when session becomes active
    terminalFocusHandler = (e) => {
      if (e?.detail?.sessionId === props.sessionId) {
        nextTick(() => {
          requestAnimationFrame(() => {
            focusTerminalUnlessSerialPanelActive();
            // Double-tap: some browsers need a second focus after paint
            requestAnimationFrame(focusTerminalUnlessSerialPanelActive);
          });
        });
      }
    };
    window.addEventListener('terminal:focus', terminalFocusHandler);
    window.addEventListener('term:clear', handleClear);
    window.addEventListener('term:find', openSearchFromMenu);

    terminalCache.set(cacheKey, {
      term,
      fitAddon,
      searchAddon,
      termTitleDisposable,
      termDataDisposable,
      termResizeDisposable,
      termCursorMoveDisposable,
      termScrollDisposable,
      unlistenData,
      unlistenDebug,
      unlistenConnected,
      unlistenClosed,
      unlistenError,
      unlistenSerialDataSent,
      unlistenSerialStatus,
      unlistenSerialOperationError,
      textDecoder,
      serialSendLogDecoder
    });
  }

  if (!isSerialSession.value) {
    semanticHighlightAddon = new SemanticHighlightAddon({
      active: props.active,
      colors: getTerminalSemanticColors(terminalThemeSettings.value.theme, isDark.value),
    });
    term.loadAddon(semanticHighlightAddon);
  }

  unregisterContextReader = registerTerminalContextReader(props.sessionId, async ({ mode, lines, signal }) => {
    const targetTerm = term;
    const source = terminalContextSource();
    const status = currentSession.value?.status;
    await new Promise(resolve => setTimeout(resolve, 0));
    if (signal?.aborted) throw new DOMException('带入已取消', 'AbortError');
    if (terminalDisposed || !props.active || targetTerm !== term || status !== currentSession.value?.status
      || !canShareContext.value || securityStore.isLocked) throw new Error('活动终端已变化，请重新采集');
    if (mode === 'selection') return buildTerminalContext(targetTerm.getSelection(), source);
    const snapshot = captureTerminalSnapshot(targetTerm, { mode, lines });
    return buildTerminalContext(snapshot.text, source, snapshot.capturedAt, snapshot.range);
  });
  window.addEventListener('keydown', handleKeydown);
  window.addEventListener('term:zoom', handleMenuZoom);
  quickCommandHandler = handleKnowledgeCommandEvent;
  window.addEventListener('command-knowledge-insert', quickCommandHandler);
  window.addEventListener('terminal-theme-changed', handleTerminalThemeChanged);
  window.addEventListener('global-background-availability-changed', handleGlobalBackgroundAvailabilityChanged);
  window.addEventListener('terminal-layout-resize', handleLayoutResize);
  window.addEventListener('terminal-layout-dragging', handleLayoutDragging);
  window.addEventListener('keybindings-changed', refreshQuickHintActivateBinding);
  window.addEventListener('mousedown', handleQuickHintPointerDown, true);
  window.addEventListener('sync-input-changed', onSyncInputChanged);

  if (resizeObserver) resizeObserver.disconnect();
  resizeObserver = new ResizeObserver(() => handleResize());
  if (terminalContainer.value) {
    resizeObserver.observe(terminalContainer.value);
  }

  // Use the final renderer to determine the initial size passed to the connection.
  await setTerminalRenderer(props.active);
  if (terminalDisposed) return;
  if (props.active) scheduleLayoutFit(true);
  else doFit({ force: true });
  const readyDimensions = fitAddon?.proposeDimensions?.();
  window.dispatchEvent(
    new CustomEvent('terminal-ready', {
      detail: {
        sessionId: props.sessionId,
        cols: readyDimensions?.cols || term?.cols || 80,
        rows: readyDimensions?.rows || term?.rows || 24
      }
    })
  );
});

onUnmounted(() => {
  unregisterContextReader?.();
  terminalDisposed = true;
  semanticHighlightAddon?.dispose();
  semanticHighlightAddon = null;
  cancelTerminalZoom();
  pendingLargePaste.value = null;
  processTerminalInput = null;
  globalThis.__dusktermTerminalPerformance?.delete(props.sessionId);
  releaseWebglRenderer();
  outputWriter?.dispose();
  if (detachBinaryOutput) void detachBinaryOutput().catch(console.error);
  stopSerialPeriodicSend();
  clearSerialAutoReconnect();
  clearSerialPendingCr();
  // Clean up listeners
  window.removeEventListener('term:zoom', handleMenuZoom);
  window.removeEventListener('term:copy', handleCopy);
  window.removeEventListener('term:paste', handlePaste);
  window.removeEventListener('term:select-all', handleSelectAll);
  window.removeEventListener('term:clear', handleClear);
  window.removeEventListener('term:find', openSearchFromMenu);
  if (quickCommandHandler) {
    window.removeEventListener('command-knowledge-insert', quickCommandHandler);
    quickCommandHandler = null;
  }
  if (terminalFocusHandler) {
    window.removeEventListener('terminal:focus', terminalFocusHandler);
    terminalFocusHandler = null;
  }

  if (resizeObserver) resizeObserver.disconnect();
  clearTimeout(resizeTimeout);
  layoutDragSources.clear();
  isLayoutDragging = false;
  deferLayoutFit = false;
  if (layoutFitRafId) {
    cancelAnimationFrame(layoutFitRafId);
    layoutFitRafId = null;
  }
  if (dragFitRafId) {
    cancelAnimationFrame(dragFitRafId);
    dragFitRafId = null;
  }
  if (dragFitTimerId) {
    clearTimeout(dragFitTimerId);
    dragFitTimerId = null;
  }
  cancelSearchScheduling();
  cancelQuickHintPositionUpdate();
  lastSentCols = 0;
  lastSentRows = 0;
  lastProposedCols = 0;
  lastProposedRows = 0;
  if (termTitleDisposable) {
    termTitleDisposable.dispose();
    termTitleDisposable = null;
  }
  if (termDataDisposable) {
    termDataDisposable.dispose();
    termDataDisposable = null;
  }
  if (termResizeDisposable) {
    termResizeDisposable.dispose();
    termResizeDisposable = null;
  }
  if (termCursorMoveDisposable) {
    termCursorMoveDisposable.dispose();
    termCursorMoveDisposable = null;
  }
  if (termScrollDisposable) {
    termScrollDisposable.dispose();
    termScrollDisposable = null;
  }
  safeUnlisten(unlistenData);
  safeUnlisten(unlistenDebug);
  safeUnlisten(unlistenConnected);
  safeUnlisten(unlistenClosed);
  safeUnlisten(unlistenError);
  safeUnlisten(unlistenSerialDataSent);
  safeUnlisten(unlistenSerialStatus);
  safeUnlisten(unlistenSerialOperationError);
  unlistenData = null;
  unlistenDebug = null;
  unlistenConnected = null;
  unlistenClosed = null;
  unlistenError = null;
  unlistenSerialDataSent = null;
  unlistenSerialStatus = null;
  unlistenSerialOperationError = null;
  // Always clear cache on unmount so next mount creates fresh bindings.
  // KeepAlive page switches use onDeactivated/onActivated, not onUnmounted.
  terminalCache.delete(props.sessionId);
  window.removeEventListener('keydown', handleKeydown);
  window.removeEventListener('terminal-theme-changed', handleTerminalThemeChanged);
  window.removeEventListener('global-background-availability-changed', handleGlobalBackgroundAvailabilityChanged);
  window.removeEventListener('terminal-layout-resize', handleLayoutResize);
  window.removeEventListener('terminal-layout-dragging', handleLayoutDragging);
  window.removeEventListener('keybindings-changed', refreshQuickHintActivateBinding);
  window.removeEventListener('mousedown', handleQuickHintPointerDown, true);
  window.removeEventListener('sync-input-changed', onSyncInputChanged);

  cancelShellCompletionSync();
  resetCurrentInputState();
  lastSubmittedLine?.marker.dispose();
  lastVerifiedHistoryLine?.dispose();
  disposeHistorySnapshot(pendingHistorySnapshot);
  for (const record of pendingHistoryRecords) finishHistoryRecord(record, false);
  closeQuickHint();
  resetGestureX();

  if (term) {
    term.dispose();
    term = null;
  }
  fitAddon = null;
  unicode11Addon = null;
  searchAddon = null;

});

</script>

<template>
  <div ref="terminalWrapperRef" class="terminal-wrapper" @wheel.passive="handleTerminalWheel">
    <div v-if="syncBadgeState.visible" class="terminal-sync-status" :class="{ broadcasting: syncBadgeState.broadcastEnabled }">
      <button type="button" class="sync-status-label" @click="openSyncSettings">
        {{ syncBadgeState.channelName }} · {{ syncBadgeState.broadcastEnabled ? '同步中' : '已暂停' }} · {{ syncBadgeState.connectedCount }} 个终端
        <span v-if="syncBadgeState.sourceMode === 'primary'"> · {{ syncBadgeState.isPrimary ? '主控' : '受控' }}</span>
      </button>
      <button v-if="syncBadgeState.broadcastEnabled" type="button" @click="pauseSyncChannel">暂停同步</button>
    </div>
    <div class="terminal-main">
        <div v-if="terminalTransferOwned" class="terminal-transfer-overlay">
          ZMODEM 传输中 · 终端输入已暂停
        </div>
      <ContextMenu @update:open="contextMenuOpen = $event">
        <ContextMenuTrigger class="terminal-container-wrap">
          <div ref="terminalContainer" class="terminal-container" @mousedown.capture="startTerminalSelectionGesture"
            @wheel.capture="handleZoomWheel"
            @contextmenu.capture="handleTerminalContextMenu"></div>
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem @select="handleMenuSelect('copy')">复制</ContextMenuItem>
          <ContextMenuItem @select="handleMenuSelect('paste')">粘贴</ContextMenuItem>
          <ContextMenuItem @select="handleMenuSelect('select-all')">全选</ContextMenuItem>
          <ContextMenuItem v-if="!isSerialSession" @select="collectTerminalSelection">添加到知识库</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem @select="handleMenuSelect('find')">查找</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem @select="handleMenuSelect('clear')">清屏</ContextMenuItem>
          <ContextMenuItem @select="handleMenuSelect('clear-scrollback')">清空滚动缓冲区</ContextMenuItem>
          <ContextMenuItem @select="handleMenuSelect('save-log')">保存终端输出...</ContextMenuItem>
          <template v-if="isSerialSession">
            <ContextMenuSeparator />
            <ContextMenuItem @select="handleMenuSelect('serial-toggle-receive')">
              {{ serialReceiveVisible ? '隐藏接收数据' : '显示接收数据' }}
            </ContextMenuItem>
            <ContextMenuItem @select="handleMenuSelect('serial-save-data')">保存接收数据...</ContextMenuItem>
            <ContextMenuItem @select="handleMenuSelect('serial-save-log')">保存收发日志...</ContextMenuItem>
          </template>
        </ContextMenuContent>
      </ContextMenu>
    </div>

    <div v-if="isSerialSession" ref="serialPanelRef" class="serial-console-panel" @mousedown.stop>
      <div class="serial-status-row">
        <div class="serial-status-indicators">
          <span>RX {{ formatSerialByteCount(serialStatus.rxBytes) }} · {{ formatSerialByteCount(serialStatus.rxRate) }}/s</span>
          <span>TX {{ formatSerialByteCount(serialStatus.txBytes) }} · {{ formatSerialByteCount(serialStatus.txRate) }}/s</span>
          <span class="serial-modem-status">
            <span :class="{ active: serialStatus.cts }">CTS</span>
            <span :class="{ active: serialStatus.dsr }">DSR</span>
            <span :class="{ active: serialStatus.ri }">RI</span>
            <span :class="{ active: serialStatus.dcd }">DCD</span>
          </span>
          <span v-if="serialReady">{{ serialLocalEchoEnabled ? '本地回显' : '设备回显' }}</span>
          <span v-else role="status">{{ currentSession?.status === 'connecting' ? '串口连接中' : '串口已断开' }}</span>
        </div>
        <div class="serial-controls">
          <label class="serial-controls">
            <span>接收显示</span>
            <select v-model="serialDisplayMode" class="serial-compact-select">
              <option value="ascii">文本</option>
              <option value="hex">HEX</option>
            </select>
          </label>
          <Button type="button" variant="ghost" size="sm" :aria-expanded="serialPanelVisible"
            @click="serialPanelVisible = !serialPanelVisible">
            {{ serialPanelVisible ? '收起发送区' : '展开发送区' }}
          </Button>
        </div>
      </div>
      <div v-show="serialPanelVisible" class="serial-send-area">
        <div class="serial-compose" role="group" aria-label="发送">
          <textarea v-model="serialSendText" class="serial-send-input" rows="2" aria-label="串口发送内容"
            :placeholder="serialSendMode === 'hex' ? '01 03 00 00 00 02' : '输入要发送的文本，Ctrl+Enter 发送'"
            @keydown.ctrl.enter="handleSerialSendShortcut"></textarea>
          <div class="serial-controls serial-primary-controls">
            <select v-model="serialSendMode" class="serial-compact-select" aria-label="发送格式">
              <option value="text">文本</option>
              <option value="hex">HEX</option>
            </select>
            <select v-model="serialSendLineEnding" class="serial-compact-select" aria-label="发送行尾"
              :disabled="serialSendMode === 'hex'">
              <option value="none">无行尾</option>
              <option value="cr">CR</option>
              <option value="lf">LF</option>
              <option value="crlf">CRLF</option>
            </select>
            <Button type="button" size="sm" :disabled="serialCommandsDisabled" @click="handleSerialSendClick">发送</Button>
            <Button type="button" variant="outline" size="sm" :disabled="serialCommandsDisabled" @click="sendSerialFile">
              {{ serialStatus.sendingFile ? '文件发送中' : '发送文件' }}
            </Button>
          </div>
        </div>
        <div class="serial-tools">
          <div class="serial-tool-group" role="group" aria-label="周期发送">
            <label class="serial-controls">
              <Input v-model="serialPeriodicInterval" class="serial-interval-input" inputmode="numeric"
                aria-label="周期发送间隔（毫秒）" />
              <span class="serial-unit">ms</span>
            </label>
            <Button type="button" :variant="serialPeriodicSending ? 'destructive' : 'outline'" size="sm"
              :disabled="serialCommandsDisabled || serialPeriodicStarting"
              @click="toggleSerialPeriodicSend">{{ serialPeriodicSending ? '停止周期' : '周期发送' }}</Button>
          </div>
          <div class="serial-tool-group" role="group" aria-label="控制线">
            <span class="serial-group-label">控制线</span>
            <Button type="button" :variant="serialDtrEnabled ? 'default' : 'outline'" size="sm"
              :disabled="serialCommandsDisabled" :aria-pressed="serialDtrEnabled" @click="setSerialControlLine('dtr')">DTR</Button>
            <Button type="button" :variant="serialRtsEnabled ? 'default' : 'outline'" size="sm"
              :disabled="serialCommandsDisabled" :aria-pressed="serialRtsEnabled" @click="setSerialControlLine('rts')">RTS</Button>
            <Button type="button" :variant="serialBreakEnabled ? 'destructive' : 'outline'" size="sm"
              :disabled="serialCommandsDisabled" :aria-pressed="serialBreakEnabled" @click="setSerialControlLine('break')">BREAK</Button>
          </div>
          <div class="serial-tool-group" role="group" aria-label="缓冲与抓取">
            <span class="serial-group-label">缓冲与抓取</span>
            <Button type="button" variant="outline" size="sm" :disabled="serialCommandsDisabled"
              @click="clearSerialBuffer('input')">清 RX</Button>
            <Button type="button" variant="outline" size="sm" :disabled="serialCommandsDisabled"
              @click="clearSerialBuffer('output')">清 TX</Button>
            <Button type="button" :variant="serialStatus.capturing ? 'destructive' : 'outline'" size="sm"
              :disabled="serialCommandsDisabled" @click="toggleSerialCapture">
              {{ serialStatus.capturing ? '停止抓取' : '直接抓取' }}
            </Button>
          </div>
        </div>
      </div>
    </div>

    <!-- Search Bar -->
    <div v-show="searchVisible" ref="searchBarRef" class="search-bar" @mousedown.stop>
      <div class="search-input-wrapper">
        <Search class="search-icon" />
        <input ref="searchInput" v-model="searchText" type="text" placeholder="查找..."
          class="terminal-search-input" autocomplete="off" spellcheck="false" @click.stop
          @input="handleSearchInput" @focus="handleSearchInputFocus" @blur="handleSearchInputBlur"
          @keydown="handleSearchKeydown" />
      </div>
      <span class="search-count"
        :class="{ empty: !searchResultsPending && !searchError && searchMatchCount === 0 }">
        {{ searchCountLabel }}
      </span>
      <TooltipHint text="区分大小写" side="bottom">
        <button type="button" class="terminal-find-button terminal-find-icon-button option-button"
          :class="{ active: searchOptions.matchCase }" aria-label="区分大小写"
          :aria-pressed="searchOptions.matchCase"
          @click="toggleSearchOption('matchCase')">
          <CaseSensitive :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
      <TooltipHint text="全词匹配" side="bottom">
        <button type="button" class="terminal-find-button terminal-find-icon-button option-button"
          :class="{ active: searchOptions.wholeWord }" aria-label="全词匹配"
          :aria-pressed="searchOptions.wholeWord"
          @click="toggleSearchOption('wholeWord')">
          <WholeWord :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
      <TooltipHint text="正则表达式" side="bottom">
        <button type="button" class="terminal-find-button terminal-find-icon-button option-button"
          :class="{ active: searchOptions.regex }" aria-label="正则表达式"
          :aria-pressed="searchOptions.regex"
          @click="toggleSearchOption('regex')">
          <Regex :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
      <span class="terminal-find-divider"></span>
      <TooltipHint text="上一个匹配（Shift+J）" side="bottom">
        <button type="button" class="terminal-find-button terminal-find-icon-button"
          aria-label="上一个匹配" @click="findPrev">
          <ChevronUp :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
      <TooltipHint text="下一个匹配（Enter / Shift+K）" side="bottom">
        <button type="button" class="terminal-find-button terminal-find-icon-button"
          aria-label="下一个匹配" @click="findNext">
          <ChevronDown :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
      <TooltipHint text="关闭查找（Esc）" side="bottom">
        <button type="button" class="terminal-find-close terminal-find-icon-button"
          aria-label="关闭查找" @click="closeSearch">
          <X :size="15" stroke-width="1.9" />
        </button>
      </TooltipHint>
    </div>

    <Dialog :open="!!pendingLargePaste" @update:open="(open) => { if (!open) cancelLargePaste(); }">
      <DialogContent class="max-w-lg" @close-auto-focus="handlePasteDialogCloseFocus">
        <DialogHeader>
          <DialogTitle>{{ pendingLargePaste?.info.tooLarge ? '粘贴内容过大' : '确认粘贴大量内容' }}</DialogTitle>
        </DialogHeader>
        <div v-if="pendingLargePaste" class="min-h-0 space-y-3 text-sm">
          <p>将向当前终端粘贴约 {{ (pendingLargePaste.info.bytes / 1024).toFixed(1) }} KiB、{{ pendingLargePaste.info.lines }} 行内容。</p>
          <p v-if="pendingLargePaste.info.tooLarge">单次输入上限为 4 MiB，请分批粘贴或使用文件传输。本次内容尚未发送。</p>
          <p v-else>多行内容可能被 Shell 直接执行，请确认这不是误粘贴。</p>
          <pre class="max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-md bg-secondary p-3 font-mono text-xs">{{ pendingLargePaste.info.preview }}{{ pendingLargePaste.info.truncated ? '\n…（仅预览开头）' : '' }}</pre>
        </div>
        <DialogFooter>
          <Button variant="ghost" @click="cancelLargePaste">取消</Button>
          <Button v-if="pendingLargePaste && !pendingLargePaste.info.tooLarge" @click="confirmLargePaste">确认粘贴</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <Dialog :open="securityModalVisible" @update:open="(v) => { if (!v) handleSecurityCancel(); }">
      <DialogContent class="max-w-lg">
        <DialogHeader>
          <DialogTitle>{{ blockedCommandUnverified ? '终端命令确认' : '⚠️ 敏感命令二次确认' }}</DialogTitle>
        </DialogHeader>
        <div class="px-6 pb-4 text-sm">
          <p>{{ blockedCommandUnverified ? '当前输入需要核对后才能继续执行。' : '系统检测到您正在尝试执行以下高危命令：' }}</p>
          <div
            style="background: hsl(var(--secondary)); padding: 12px; border-radius: 6px; font-family: var(--font-mono); color: var(--color-danger, #E45649); word-break: break-all; margin: 10px 0;">
            {{ blockedCommandContent }}
          </div>

          <!-- Critical Severity Handling -->
          <div v-if="blockedCommandSeverity === 'critical'">
            <div v-if="!securityStore.hasPassword"
              style="margin-top: 16px; padding: 12px; background: hsl(var(--destructive)/0.15); border-radius: 4px; border: 1px solid hsl(var(--destructive));">
              <p style="color: var(--app-text, #C8D2E1); margin-bottom: 8px;">{{ blockedCommandUnverified ? '当前包含高危命令规则，继续执行需要验证应用密码。' : '⛔ 此命令已被标记为严重，必须验证应用密码才能执行。' }}</p>
              <p style="color: var(--app-text-muted, #ABB2BF); margin-bottom: 8px; font-size: 12px">当前未设置应用密码。</p>
              <Button size="sm" @click="openSettings">前往设置密码</Button>
            </div>
            <div v-else style="margin-top: 16px;">
              <p style="margin-bottom: 8px">🔒 此操作需要验证应用密码：</p>
              <Input type="password" v-model="confirmPassword" placeholder="输入密码确认" size="sm" />
            </div>
          </div>

          <p v-if="!(blockedCommandSeverity === 'critical' && !securityStore.hasPassword)"
            style="margin-top: 16px; color: var(--app-text-muted, #ABB2BF);">
            当前会话: <span style="color: var(--app-text); font-weight: bold;">{{ sessionName }}</span><br>
            如果您确认该操作无误，请点击<span style="color: var(--color-danger)">红色按钮</span>继续。
          </p>
        </div>
        <DialogFooter>
          <Button variant="ghost" @click="handleSecurityCancel">取消</Button>
          <Button variant="destructive" @click="handleSecurityConfirm"
            :disabled="blockedCommandSeverity === 'critical' && !securityStore.hasPassword">
            确认执行
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>

    <div v-if="quickHintVisible" ref="quickHintPanelRef" class="quick-hint-panel" :style="quickHintPanelStyle"
      :class="{ 'quick-hint-positioning': !quickHintPanelStyle.width }"
      role="listbox" aria-label="快捷指令建议" :aria-expanded="quickHintVisible" :aria-busy="quickHintPending">
      <div class="quick-hint-list">
        <div v-for="(item, index) in quickHintItems" :key="item.id || `${item.title || item.name}-${index}`" class="quick-hint-item"
        :class="{ active: quickHintFocused && index === quickHintSelectedIndex }" role="option"
        :aria-selected="quickHintFocused && index === quickHintSelectedIndex" :aria-disabled="quickHintPending" :data-index="index" @mousedown.prevent
        @click="handleQuickHintItemClick(index)">
          <div v-if="item._source === 'history'" class="flex min-w-0 items-center gap-2">
            <div class="quick-hint-history-command min-w-0 flex-1">{{ item.command }}</div>
            <IconButton :icon="BookmarkPlus" class="shrink-0" size="sm" aria-label="添加到知识库"
              :action="event => { event.stopPropagation(); collectCommand(item.command); }" />
          </div>
          <div v-else class="quick-hint-main">
            <div class="quick-hint-title">
              <span class="quick-hint-trigger">{{ item.trigger }}</span>
              {{ item.title || item.name || item.command }}
            </div>
            <div class="quick-hint-command">{{ item.command }}</div>
          </div>
        </div>
      </div>
      <div class="quick-hint-guide" role="presentation">
        <template v-if="quickHintFocused">↑/↓ 选择 · Enter 填入 · Esc 返回</template>
        <template v-else>{{ quickHintActivateLabel || '未设置快捷键' }} 进入选择</template>
      </div>
    </div>

  </div>
</template>

<style scoped>
.terminal-sync-status { display: flex; flex-shrink: 0; align-items: center; justify-content: space-between; gap: 8px; min-height: 30px; padding: 3px 10px; border-bottom: 1px solid var(--app-panel-border); color: var(--app-text-muted); background: var(--app-panel-bg); font: 12px var(--app-font-family); }
.terminal-sync-status.broadcasting { color: var(--app-risk-warning); background: var(--app-risk-warning-bg); }
.terminal-sync-status button { padding: 3px 5px; border: 0; border-radius: 4px; color: inherit; background: transparent; white-space: nowrap; }
.terminal-sync-status .sync-status-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; text-align: left; }
.terminal-sync-status button:hover, .terminal-sync-status button:focus-visible { background: var(--app-btn-hover); outline: 1px solid var(--app-focus-border); }
.terminal-wrapper {
  width: 100%;
  height: 100%;
  display: flex;
  flex-direction: column;
  align-items: stretch;
  box-sizing: border-box;
  background-color: var(--terminal-theme-bg, transparent);
  position: relative;
  overflow: hidden;
  border-radius: 0;
  --terminal-cursor-color: var(--app-text);
  container-type: inline-size;
}

.terminal-main {
  flex: 1;
  min-height: 0;
  display: flex;
  align-items: stretch;
  background: transparent;
}

.terminal-transfer-overlay {
  position: absolute;
  z-index: 5;
  top: 8px;
  right: 50px;
  padding: 5px 9px;
  border: 1px solid color-mix(in srgb, var(--color-primary) 38%, var(--app-border-shadow));
  border-radius: 6px;
  background: color-mix(in srgb, var(--app-bg-dialog) 92%, transparent);
  color: var(--app-text);
  box-shadow: var(--niri-shadow-panel);
  font-size: 12px;
  pointer-events: none;
}

:deep(.terminal-container-wrap) {
  display: flex !important;
  flex: 1 !important;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.terminal-container {
  width: auto;
  flex: 1;
  min-width: 0;
  min-height: 0;
  box-sizing: border-box;
  padding: 0;
  overflow: hidden;
  display: flex;
  background: transparent;
  border-radius: 0;
}

.terminal-container :deep(.xterm) {
  flex: 1 1 auto;
  height: 100% !important;
  width: 100% !important;
  min-height: 0 !important;
  box-sizing: border-box !important;
  padding: 6px 8px;
  overflow: hidden !important;
  font-variant-ligatures: none;
  font-feature-settings: "liga" 0, "calt" 0;
  font-kerning: none;
  background: transparent !important;
}

.terminal-container :deep(.xterm *) {
  box-sizing: content-box;
}

.terminal-container :deep(.xterm-viewport) {
  background-color: transparent !important;
}

.terminal-container :deep(.xterm-screen),
.terminal-container :deep(.xterm-screen canvas),
.terminal-container :deep(.xterm-helpers),
.terminal-container :deep(.xterm-rows) {
  background: transparent !important;
}

/* removed local scrollbar rule to allow global scrollbar styling */

.terminal-container :deep(.xterm-screen canvas) {
  display: block;
}

.terminal-container :deep(.xterm .xterm-cursor.xterm-cursor-bar) {
  box-shadow: inset 2px 0 0 var(--terminal-cursor-color);
}

.terminal-container :deep(.xterm.focus .xterm-cursor.xterm-cursor-blink) {
  animation: duskterm-xterm-cursor-blink 1s steps(1, end) infinite;
}

@keyframes duskterm-xterm-cursor-blink {
  0%,
  50% {
    opacity: 1;
  }

  50.01%,
  100% {
    opacity: 0;
  }
}

.search-bar {
  position: absolute;
  top: 42px;
  right: 8px;
  z-index: var(--z-floating);
  display: flex;
  align-items: center;
  padding: 4px 8px;
  background: var(--app-bg-dialog);
  border: 1px solid var(--app-border-shadow);
  border-radius: 6px;
  gap: 4px;
  width: min(680px, calc(100% - 16px));
  flex-wrap: wrap;
  max-width: calc(100% - 16px);
  box-sizing: border-box;
  pointer-events: auto;
  isolation: isolate;
}

.search-input-wrapper {
  position: relative;
  display: flex;
  align-items: center;
  flex: 1 1 auto;
  min-width: min(100%, 120px);
}

.search-icon {
  position: absolute;
  left: 6px;
  color: var(--app-text-muted);
  pointer-events: none;
  font-size: 12px;
  z-index: 1;
}

.terminal-search-input {
  width: 100%;
  min-width: 0;
  height: 28px;
  box-sizing: border-box;
  padding: 3px 8px 3px 28px;
  border: 1px solid var(--app-border-shadow);
  border-radius: var(--niri-radius-sm, 6px);
  background: transparent;
  color: var(--app-text);
  outline: none;
  font-size: 13px;
  pointer-events: auto;
}

.terminal-search-input:focus {
  border-color: var(--app-focus-border);
  box-shadow: var(--app-focus-shadow);
}

.terminal-search-input::placeholder {
  color: var(--app-text-muted);
}

.search-count {
  font-size: 12px;
  color: var(--app-text-muted);
  font-weight: 600;
  white-space: nowrap;
  min-width: 7ch;
  padding: 0 4px;
  box-sizing: content-box;
  flex: 0 0 auto;
  font-variant-numeric: tabular-nums;
  text-align: center;
}

.search-count.empty {
  opacity: 0.5;
}

.terminal-find-button,
.terminal-find-close {
  flex: 0 0 auto;
  height: 28px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 1px solid transparent;
  border-radius: var(--niri-radius-sm, 5px);
  background: transparent;
  color: var(--app-text-muted);
  padding: 0;
  line-height: var(--app-line-height-ui);
  cursor: pointer;
}

.terminal-find-button {
  padding: 0 9px;
}

.terminal-find-icon-button {
  width: 28px;
  padding: 0;
}

.terminal-find-icon-button svg {
  width: 15px;
  height: 15px;
  fill: none;
  stroke: currentColor;
}

.terminal-find-divider {
  flex: 0 0 auto;
  width: 1px;
  height: 20px;
  background: var(--app-border-shadow);
}

.option-button {
  color: color-mix(in srgb, var(--app-text-muted) 86%, transparent);
}

.terminal-find-button:hover,
.terminal-find-close:hover {
  border-color: var(--app-border-shadow);
  background: var(--app-btn-hover);
  color: var(--app-text);
}

.terminal-find-button.active {
  border-color: color-mix(in srgb, var(--color-primary) 45%, transparent);
  background: color-mix(in srgb, var(--color-primary) 14%, transparent);
  color: var(--app-text);
}

.quick-hint-panel {
  position: absolute;
  display: flex;
  flex-direction: column;
  max-height: 200px;
  overflow: hidden;
  background: hsl(var(--popover));
  border: 1px solid hsl(var(--border));
  border-radius: 6px;
  box-shadow: 0 6px 18px rgba(0, 0, 0, 0.5);
  z-index: var(--z-popover);
}

.quick-hint-list {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
}

.quick-hint-positioning {
  visibility: hidden;
}

.quick-hint-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 5px 10px;
  cursor: pointer;
  border-bottom: 1px solid hsl(var(--border));
}

.quick-hint-item:last-child {
  border-bottom: none;
}

.quick-hint-item.active {
  background: hsl(var(--accent));
}

.quick-hint-item[aria-disabled="true"] {
  cursor: default;
}

.quick-hint-guide {
  flex: 0 0 auto;
  padding: 4px 10px;
  background: hsl(var(--popover));
  color: hsl(var(--muted-foreground));
  font-size: 10px;
  line-height: 16px;
  text-align: right;
  white-space: nowrap;
  pointer-events: none;
}

.quick-hint-main {
  flex: 1 1 auto;
  min-width: 0;
}

.quick-hint-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  font-weight: 600;
  color: hsl(var(--foreground));
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.quick-hint-trigger {
  flex: 0 0 auto;
  max-width: 92px;
  overflow: hidden;
  text-overflow: ellipsis;
  color: var(--color-primary);
  font-family: var(--font-mono);
}

.quick-hint-command {
  margin-top: 2px;
  font-size: 11px;
  font-weight: 500;
  color: hsl(var(--muted-foreground));
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-family: var(--font-mono);
}
.quick-hint-history-command {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  color: hsl(var(--foreground));
  font-family: var(--font-mono);
  font-size: 12px;
  font-weight: 500;
}

.serial-console-panel {
  display: flex;
  flex-direction: column;
  flex: 0 0 auto;
  max-height: 57%;
  border-top: 1px solid var(--app-border-shadow);
  background: color-mix(in srgb, var(--app-bg-dialog) 94%, var(--app-bg));
  color: var(--app-text);
  font-size: 12px;
}

.serial-status-row {
  display: flex;
  flex: 0 0 auto;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 4px 12px;
  padding: 5px 8px;
}

.serial-status-indicators,
.serial-modem-status,
.serial-controls,
.serial-tool-group {
  display: flex;
  align-items: center;
  gap: 6px;
}

.serial-status-indicators {
  flex-wrap: wrap;
  color: var(--app-text-muted);
}

.serial-status-indicators > span {
  white-space: nowrap;
}

.serial-modem-status .active {
  color: var(--color-success, #4caf50);
  font-weight: 600;
}

.serial-send-area {
  min-height: 0;
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 0 8px 7px;
}

.serial-compose {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 8px;
  align-items: start;
}

.serial-send-input {
  min-width: 0;
  min-height: 44px;
  max-height: 7rem;
  resize: vertical;
  padding: 6px 8px;
  border: 1px solid var(--app-border-shadow);
  border-radius: 5px;
  outline: none;
  background: var(--app-input-bg);
  color: var(--app-text);
  font: 12px/1.35 var(--font-mono);
}

.serial-primary-controls {
  flex-wrap: wrap;
}

.serial-tools {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 6px;
}

.serial-tool-group {
  flex-wrap: wrap;
  max-width: 100%;
  padding: 3px 5px;
  border: 1px solid var(--app-border-shadow);
  border-radius: 6px;
}

.serial-group-label,
.serial-unit {
  color: var(--app-text-muted);
}

.serial-group-label {
  padding-inline: 3px;
}

.serial-compact-select {
  height: 30px;
  padding: 0 6px;
  border: 1px solid var(--app-border-shadow);
  border-radius: 5px;
  background: var(--app-input-bg);
  color: var(--app-text);
  font-size: 12px;
}

.serial-send-input:focus-visible,
.serial-compact-select:focus-visible {
  outline: none;
  border-color: var(--app-focus-border);
  box-shadow: var(--app-focus-shadow);
}

.serial-compact-select:disabled {
  opacity: 0.55;
}

.serial-interval-input {
  width: 66px;
  height: 30px;
  font-size: 12px;
}

@container (max-width: 600px) {
  .serial-compose {
    grid-template-columns: minmax(0, 1fr);
    gap: 5px;
  }
  .serial-modem-status {
    display: none;
  }
}

@container (max-width: 420px) {
  .search-bar {
    top: 8px;
    padding: 4px;
  }
}

</style>
