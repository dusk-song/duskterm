<script setup>
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { confirm } from '@/composables/useConfirm';
import { toast } from '@/composables/useToast';
import { Code2, Database, Server, Trash2, Usb } from '@lucide/vue';
import { computed, defineAsyncComponent, h, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';

// ── Lazy-loaded heavy components for faster initial paint ──
import ConfirmDialog from '@/components/ui/confirm/ConfirmDialog.vue';
import Button from '@/components/ui/button/Button.vue';
import ToastContainer from '@/components/ui/toast/ToastContainer.vue';
import { TooltipHint, TooltipProvider } from '@/components/ui/tooltip';
import CustomTitlebar from './components/app-shell/CustomTitlebar.vue';
import GlobalBackground from './components/app-shell/GlobalBackground.vue';
import { useInputRouter } from './composables/useInputRouter';
const DesktopPet = defineAsyncComponent(() => import('./components/misc/DesktopPet.vue'));
const FileManager = defineAsyncComponent(() => import('./components/sftp/FileManager.vue'));
const TransferPanel = defineAsyncComponent(() => import('./components/app-shell/TransferPanel.vue'));
const LockScreen = defineAsyncComponent(() => import('./components/app-shell/LockScreen.vue'));
// ResponsiveMenuBar removed — native OS menu handles all menu bar functionality
const AiPanel = defineAsyncComponent(() => import('./components/ai/AiPanel.vue'));
const CommandKnowledgePanel = defineAsyncComponent(() => import('./components/knowledge/CommandKnowledgePanel.vue'));
const SessionList = defineAsyncComponent(() => import('./components/session/SessionList.vue'));
const SessionModal = defineAsyncComponent(() => import('./components/session/SessionModal.vue'));
const SessionOverview = defineAsyncComponent(() => import('./components/session/SessionOverview.vue'));
const SettingsModal = defineAsyncComponent(() => import('./components/settings/SettingsModal.vue'));
const AboutDialog = defineAsyncComponent(() => import('./components/app-shell/AboutDialog.vue'));
const SyncInputModal = defineAsyncComponent(() => import('./components/terminal/SyncInputModal.vue'));
const TerminalPanelManager = defineAsyncComponent(() => import('./components/terminal/TerminalPanelManager.vue'));
const TiledPanel = defineAsyncComponent(() => import('./components/terminal/TiledPanel.vue'));
const TunnelModal = defineAsyncComponent(() => import('./components/tunnel/TunnelModal.vue'));
// useMenuHandler removed — CustomTitlebar handles menus directly
import { usePanelLayout } from './composables/usePanelLayout';
import { useTerminalTransferCoordinator } from './composables/useTerminalTransferCoordinator';
import { useTerminalConnection } from './composables/useTerminalConnection';
import { useTerminalPanels } from './composables/useTerminalPanels';
import { useTheme } from './composables/useTheme';
import { useWindowInteraction } from './composables/useWindowInteraction';
import { createSessionBooleanState, resolveFocusedSessionId } from './utils/sftpPanelState';
import { useAiStore } from './stores/ai';
import { useAppUpdateStore } from './stores/appUpdate';
import { useSecurityStore } from './stores/security';
import { useTransfersStore } from './stores/transfers';
import { useSshStore } from './stores/ssh';
import { useTunnelStore } from './stores/tunnels';
import { isRedisProfile, useRedisStore } from './stores/redis';
import { invokeCommand, isTauriRuntime, listenEvent } from './utils/ipc';
import { normalizeBindingCombo, normalizeMouseBindingEvent } from './utils/keybindings';
import { loadMainUiSettings, normalizeMainUiSettings, saveMainUiSettings } from './utils/mainUi';
import { getPreferenceDefaults, loadPreference } from './utils/preferences';
import { getDailyWelcomeMessage } from './utils/dailyWelcome';

const createOpenedMountState = (visible) => {
  const mounted = ref(visible.value);
  watch(visible, (nextVisible) => {
    if (nextVisible) mounted.value = true;
  }, { flush: 'sync' });
  return mounted;
};

const sshStore = useSshStore();
const tunnelStore = useTunnelStore();
const redisStore = useRedisStore();
const transferStore = useTransfersStore();
const aiStore = useAiStore();
const updateStore = useAppUpdateStore();
const securityStore = useSecurityStore();
watch(() => securityStore.isLocked, locked => {
  if (locked) void aiStore.suspend().catch(error => { aiStore.error = String(error); });
}, { flush: 'sync' });
const { theme, setTheme } = useTheme();

// Native menu handling removed — CustomTitlebar handles menus directly

// ── Centralized event listener tracking for cleanup ──
const _appEvts = [];
const onApp = (event, handler) => {
  window.addEventListener(event, handler);
  _appEvts.push([event, handler]);
};

const layoutInteractionSources = new Set();
const layoutInteracting = ref(false);
onApp('terminal-layout-dragging', (event) => {
  const source = event.detail?.source || 'layout';
  if (event.detail?.dragging) layoutInteractionSources.add(source);
  else layoutInteractionSources.delete(source);
  layoutInteracting.value = layoutInteractionSources.size > 0;
  document.documentElement.toggleAttribute('data-layout-interacting', layoutInteracting.value);
});

onApp('app:new-connection', () => { showSessionModal(); });
onApp('app:open-session-list', () => {
  showSessionPanel.value = true;
  sshStore.loadSavedSessions();
});
onApp('app:disconnect-current', () => {
  if (activeKey.value) void closeWorkspacePanel(activeKey.value);
});
onApp('app:disconnect-all', () => {
  window.dispatchEvent(new CustomEvent('app:sync-input-stop'));
  void closeWorkspacePanels();
});
onApp('app:open-settings', () => { isSettingsVisible.value = true; });
onApp('menu:file_prefs', () => { isSettingsVisible.value = true; });
onApp('app:theme-change', (e) => {
  setTheme(e.detail);
});
onApp('app:open-tunnel', (event) => {
  preferredTunnelSessionId.value = event.detail?.profileId || '';
  preferredTunnelRuntimeSessionId.value = event.detail?.runtimeSessionId || activeSftpWorkspaceId.value;
  tunnelOpenMode.value = event.detail?.mode || '';
  isTunnelModalVisible.value = true;
});
onApp('app:open-tool-panels', () => {
  showSessionPanel.value = true;
  openSftpPanel();
});
onApp('app:open-tool-sessions', () => {
  showSessionPanel.value = true;
  sshStore.loadSavedSessions();
});
onApp('app:open-tool-sftp', () => {
  openSftpPanel();
});
onApp('app:toggle-tool-sessions', () => {
  showSessionPanel.value = !showSessionPanel.value;
  if (showSessionPanel.value) {
    sshStore.loadSavedSessions();
  }
});
onApp('app:toggle-tool-sftp', () => {
  toggleSftpPanel();
});
function toggleAiPanel() { activeToolPanel.value = activeToolPanel.value === 'ai' ? null : 'ai'; }
onApp('app:toggle-tool-ai', toggleAiPanel);
const knowledgeRequest = ref(null);
onApp('app:knowledge-request', ({ detail }) => {
  if (!detail?.sessionId || detail.sessionId !== focusedTerminalRuntimeId.value) return;
  knowledgeRequest.value = detail;
  showCommandKnowledgePanel.value = true;
});
function closeKnowledgePanel() {
  showCommandKnowledgePanel.value = false;
  knowledgeRequest.value = null;
  window.dispatchEvent(new CustomEvent('terminal:focus', { detail: { sessionId: focusedTerminalRuntimeId.value } }));
}
onApp('app:toggle-tool-knowledge', () => {
  toggleCommandKnowledgePanel();
});
onApp('app:toggle-transfer-panel', () => {
  toggleTransferPanelVisibility();
});
onApp('app:refresh-sessions', () => {
  sshStore.loadSavedSessions({ force: true });
});
onApp('app:refresh-current-view', () => {
  sshStore.loadSavedSessions({ force: true });
  const sessionId = getActiveSftpWorkspaceId();
  if (sessionId) {
    window.dispatchEvent(new CustomEvent('app:sftp-refresh-active', {
      detail: { sessionId }
    }));
  }
});
onApp('app:save-current-session', () => {
  void saveCurrentSessionFromMenu();
});
onApp('app:save-all-sessions', () => {
  void saveAllSessionsFromMenu();
});
onApp('app:reconnect-current', () => {
  void reconnectCurrentSessionFromMenu();
});
onApp('app:reconnect-all', () => {
  void reconnectAllSessionsFromMenu();
});
onApp('app:edit-active-session', () => {
  openActiveSessionEditor();
});
onApp('app:terminal-find', () => {
  const sessionId = focusedTerminalRuntimeId.value;
  if (!sessionId) {
    toast.info('当前没有可用的终端会话');
    return;
  }
  window.dispatchEvent(new CustomEvent('term:find', {
    detail: { sessionId }
  }));
});
onApp('app:terminal-zoom', (event) => {
  const sessionId = focusedTerminalRuntimeId.value;
  if (sessionId) {
    window.dispatchEvent(new CustomEvent('term:zoom', {
      detail: { sessionId, action: event.detail }
    }));
  }
});
onApp('app:close-current-panel', () => {
  closeCurrentPanel();
});

// ── Trackpad gesture events from Terminal ──
onApp('terminal-gesture-next', () => {
  keybindingActions.nextSession();
});
onApp('terminal-gesture-prev', () => {
  keybindingActions.prevSession();
});
// Unified quit handler — calls Rust to force process exit
const performQuit = async () => {
  try {
    await invokeCommand('exit_app');
  } catch {
    // Fallback: close the current window if the native quit command is unavailable.
    try { const w = await import('@tauri-apps/api/window').then(m => m.getCurrentWindow()); await w.close(); } catch { window.close(); }
  }
};
onApp('app:quit', () => { performQuit(); });

// Settings
const isSettingsVisible = ref(false);
const isSettingsMounted = createOpenedMountState(isSettingsVisible);
const isAboutVisible = ref(false);
const isAboutMounted = createOpenedMountState(isAboutVisible);
const hasActiveUpdateWork = computed(() => sshStore.sessions.length > 0
  || Object.keys(redisStore.sessions).length > 0 || tunnelStore.runningCount > 0
  || transferStore.activeCount > 0 || Boolean(aiStore.active));
onApp('app:about', () => { isAboutVisible.value = true; });
let updateCheckTimer = null;

// Session Panel
const showSessionModal = (sessionData = null) => {
  currentEditSession.value = sessionData;
  isSessionModalVisible.value = true;
};

async function openSavedSessionEditor(sessionData) {
  if (isRedisProfile(sessionData)) {
    showSessionModal(sessionData);
    return;
  }
  if (!sessionData?.id) {
    showSessionModal(sessionData);
    return;
  }

  try {
    const decrypted = await invokeCommand('get_decrypted_session', { id: sessionData.id });
    showSessionModal(decrypted);
  } catch (error) {
    console.error('Failed to load decrypted session for edit:', error);
    toast.error(`加载会话详情失败：${error}`);
  }
}
const isSessionModalVisible = ref(false);
async function finishRedisProfileEditor(profile) {
  await sshStore.loadSavedSessions({ force: true });
  if (profile) redisStore.open(profile);
}
const isTunnelModalVisible = ref(false);
const isSessionModalMounted = createOpenedMountState(isSessionModalVisible);
const isTunnelModalMounted = createOpenedMountState(isTunnelModalVisible);
const preferredTunnelSessionId = ref('');
const preferredTunnelRuntimeSessionId = ref('');
const tunnelOpenMode = ref('');
const currentEditSession = ref(null);
const showSessionPanel = ref(false);
const sftpPanelVisibility = createSessionBooleanState(false);
let getActiveSftpWorkspaceId = () => '';
const activeToolPanel = ref(null);
const showAiPanel = computed(() => activeToolPanel.value === 'ai');
// AI 与知识库共用右侧工作区。切换工具时收起，避免新面板继承最大化状态。
const toolMaximized = ref(false);
const isAiMounted = createOpenedMountState(showAiPanel);
watch(activeToolPanel, panel => {
  toolMaximized.value = false;
  if (panel !== 'knowledge') knowledgeRequest.value = null;
});
onApp('keydown', (event) => {
  if (!event.defaultPrevented && event.key === 'Escape' && toolMaximized.value && !isAnyModalOpen.value) {
    toolMaximized.value = false; event.preventDefault(); event.stopPropagation();
  }
});
const transferPanelVisible = ref(false);
const transferPanelExpanded = ref(false);
const toggleTransferPanelVisibility = () => {
  transferPanelVisible.value = !transferPanelVisible.value;
  if (transferPanelVisible.value) {
    transferPanelExpanded.value = true;
  } else {
    transferPanelExpanded.value = false;
  }
};
const closeTransferPanel = () => {
  transferPanelVisible.value = false;
  transferPanelExpanded.value = false;
};
watch(
  () => transferStore.panelOpenRequestVersion,
  (version, previousVersion) => {
    if (version <= previousVersion) return;
    transferPanelVisible.value = true;
    transferPanelExpanded.value = true;
  },
);
useTerminalTransferCoordinator({ transferStore });
const showSftpPanel = computed({
  get: () => activeToolPanel.value === 'sftp',
  set: (visible) => {
    if (visible) activeToolPanel.value = 'sftp';
    else if (activeToolPanel.value === 'sftp') activeToolPanel.value = null;
  }
});
const showCommandKnowledgePanel = computed({
  get: () => activeToolPanel.value === 'knowledge',
  set: (visible) => {
    if (visible) activeToolPanel.value = 'knowledge';
    else if (activeToolPanel.value === 'knowledge') activeToolPanel.value = null;
  }
});
const SFTP_PANEL_TRANSITION_MS = 220;
let sftpPanelTransitionTimer = null;

const notifyTerminalLayoutDragging = (dragging, options = {}) => {
  window.dispatchEvent(new CustomEvent('terminal-layout-dragging', {
    detail: {
      dragging,
      ...options
    }
  }));
};

const notifyTerminalLayoutResize = () => {
  window.dispatchEvent(new CustomEvent('terminal-layout-resize'));
};
watch(toolMaximized, maximized => {
  if (!maximized) nextTick(notifyTerminalLayoutResize);
});

watch(showSftpPanel, () => {
  const sessionId = getActiveSftpWorkspaceId();
  if (sessionId) sftpPanelVisibility.set(sessionId, showSftpPanel.value);

  if (sftpPanelTransitionTimer) {
    clearTimeout(sftpPanelTransitionTimer);
    sftpPanelTransitionTimer = null;
  }

  notifyTerminalLayoutDragging(true, { source: 'sftp-panel', deferFit: true });
  measureWorkspace();
  nextTick(() => window.dispatchEvent(new CustomEvent('app:sftp-layout-refresh')));

  sftpPanelTransitionTimer = setTimeout(() => {
    sftpPanelTransitionTimer = null;
    notifyTerminalLayoutDragging(false, { source: 'sftp-panel', deferFit: true });
    notifyTerminalLayoutResize();
    measureWorkspace();
    window.dispatchEvent(new CustomEvent('app:sftp-layout-refresh'));
  }, SFTP_PANEL_TRANSITION_MS);
});

const workspaceRef = ref(null);
const workspaceWidth = ref(0);
const leftColumnWidth = ref(360);
const toolPanelWidth = ref(440);
const draggingColumn = ref(null);
let finishWorkspaceResize = null;
const workspaceSeparatorSize = 4;
const workspaceGridGap = 2;
const workspaceGridPaddingX = 8;
const leftColumnMinWidth = 280;
const rightColumnMinWidth = 320;
const compactLeftMinWidth = 180;
const compactMainMinWidth = 240;
const compactToolMinWidth = 220;
const toolPanelMinWidth = ref(360);

let _measureWorkspaceRaf = null;
const measureWorkspace = () => {
  const tracksWorkspaceWidth = (
    showSessionPanel.value
    || showAiPanel.value
    || showCommandKnowledgePanel.value
    || showActiveSftpPanel.value
  );
  if (workspaceWidth.value > 0 && !tracksWorkspaceWidth) return;
  if (_measureWorkspaceRaf) return;
  _measureWorkspaceRaf = requestAnimationFrame(() => {
    _measureWorkspaceRaf = null;
    const element = workspaceRef.value;
    if (!element) return;
    const rect = element.getBoundingClientRect();
    workspaceWidth.value = Math.max(0, rect.width);
    clampWorkspaceLayout();
  });
};

const hasWorkspaceLeftPanels = computed(() => showSessionPanel.value);
const hasWorkspaceRightPanel = computed(() => (
  showAiPanel.value || showCommandKnowledgePanel.value || showActiveSftpPanel.value
));

const workspaceContentWidth = (width = workspaceWidth.value) => {
  const trackCount = 1 + (hasWorkspaceLeftPanels.value ? 2 : 0) + (hasWorkspaceRightPanel.value ? 2 : 0);
  const gapWidth = Math.max(0, trackCount - 1) * workspaceGridGap;
  return Math.max(0, (width || 0) - workspaceGridPaddingX - gapWidth);
};

const getWorkspaceWidthState = (width = workspaceWidth.value) => {
  const hasLeft = hasWorkspaceLeftPanels.value;
  const hasRight = hasWorkspaceRightPanel.value;
  const separatorCount = Number(hasLeft) + Number(hasRight);
  const availableWidth = Math.max(
    0,
    workspaceContentWidth(width) - separatorCount * workspaceSeparatorSize
  );
  const leftWidth = hasLeft
    ? Math.max(leftColumnMinWidth, Number.isFinite(leftColumnWidth.value) ? leftColumnWidth.value : leftColumnMinWidth)
    : 0;
  const toolWidth = hasRight
    ? Math.max(toolPanelMinWidth.value, Number.isFinite(toolPanelWidth.value) ? toolPanelWidth.value : toolPanelMinWidth.value)
    : 0;
  const preferredWidth = leftWidth + rightColumnMinWidth + toolWidth;

  return {
    availableWidth,
    hasLeft,
    hasRight,
    leftWidth,
    proportional: availableWidth > 0 && availableWidth < preferredWidth,
    toolWidth,
  };
};

const clampWorkspaceLayout = () => {
  if (getWorkspaceWidthState().proportional) return;
  const availableWidth = workspaceContentWidth();

  if (availableWidth > 0 && hasWorkspaceLeftPanels.value) {
    const rightReserve = hasWorkspaceRightPanel.value
      ? toolPanelWidth.value + workspaceSeparatorSize
      : 0;
    const maxLeftWidth = Math.max(
      leftColumnMinWidth,
      availableWidth - rightColumnMinWidth - rightReserve - workspaceSeparatorSize
    );
    const nextLeftWidth = Math.min(maxLeftWidth, Math.max(leftColumnMinWidth, leftColumnWidth.value));
    leftColumnWidth.value = nextLeftWidth;
  }

  if (availableWidth > 0 && hasWorkspaceRightPanel.value) {
    const leftReserve = hasWorkspaceLeftPanels.value
      ? leftColumnWidth.value + workspaceSeparatorSize
      : 0;
    const maxRightWidth = Math.max(
      toolPanelMinWidth.value,
      availableWidth - leftReserve - rightColumnMinWidth - workspaceSeparatorSize
    );
    toolPanelWidth.value = Math.min(
      maxRightWidth,
      Math.max(toolPanelMinWidth.value, toolPanelWidth.value)
    );
  }

};

const startWorkspaceResize = (axis, event) => {
  if (event.button !== 0) return;
  finishWorkspaceResize?.();
  event.preventDefault();
  if (axis === 'columns' && !hasWorkspaceLeftPanels.value) return;
  if (axis === 'tool' && !hasWorkspaceRightPanel.value) return;

  const startX = event.clientX;
  const startLeftWidth = leftColumnWidth.value;
  const startToolWidth = toolPanelWidth.value;
  let rafId = null;
  let pendingLeftWidth = startLeftWidth;
  let pendingToolWidth = startToolWidth;
  const workspaceEl = workspaceRef.value;
  const previousCursor = document.body.style.cursor;
  const previousUserSelect = document.body.style.userSelect;

  draggingColumn.value = axis;
  notifyTerminalLayoutDragging(true, { source: 'workspace-column', deferFit: true });
  document.body.style.cursor = 'col-resize';
  document.body.style.userSelect = 'none';

  const updateLayout = () => {
    if (axis === 'columns') {
      leftColumnWidth.value = pendingLeftWidth;
    } else if (axis === 'tool') {
      toolPanelWidth.value = pendingToolWidth;
    }
    rafId = null;
  };

  const updateCssVariable = () => {
    if (!workspaceEl) return;

    const unit = getWorkspaceWidthState().proportional ? 'fr' : 'px';

    if (axis === 'columns') {
      workspaceEl.style.setProperty('--drag-left-width', `${pendingLeftWidth}${unit}`);
    } else if (axis === 'tool') {
      workspaceEl.style.setProperty('--drag-tool-width', `${pendingToolWidth}${unit}`);
    }
    rafId = null;
  };

  const onMouseMove = (moveEvent) => {
    const widthState = getWorkspaceWidthState(
      workspaceWidth.value || workspaceRef.value?.getBoundingClientRect().width || 0
    );
    if (widthState.proportional) {
      const preferenceScale = (
        widthState.leftWidth + rightColumnMinWidth + widthState.toolWidth
      ) / Math.max(1, widthState.availableWidth);
      if (axis === 'columns') {
        pendingLeftWidth = Math.max(
          leftColumnMinWidth,
          startLeftWidth + (moveEvent.clientX - startX) * preferenceScale
        );
      } else if (axis === 'tool') {
        pendingToolWidth = Math.max(
          toolPanelMinWidth.value,
          startToolWidth - (moveEvent.clientX - startX) * preferenceScale
        );
      }
    } else if (axis === 'columns') {
      const availableWidth = workspaceContentWidth(workspaceWidth.value || workspaceRef.value?.getBoundingClientRect().width || 0);
      const rightReserve = hasWorkspaceRightPanel.value
        ? toolPanelWidth.value + workspaceSeparatorSize
        : 0;
      const maxLeftWidth = Math.max(
        leftColumnMinWidth,
        availableWidth - rightColumnMinWidth - rightReserve - workspaceSeparatorSize
      );
      pendingLeftWidth = Math.min(maxLeftWidth, Math.max(leftColumnMinWidth, startLeftWidth + (moveEvent.clientX - startX)));
    } else if (axis === 'tool') {
      const availableWidth = workspaceContentWidth(workspaceWidth.value || workspaceRef.value?.getBoundingClientRect().width || 0);
      const leftReserve = hasWorkspaceLeftPanels.value
        ? leftColumnWidth.value + workspaceSeparatorSize
        : 0;
      const maxToolWidth = Math.max(
        toolPanelMinWidth.value,
        availableWidth - leftReserve - rightColumnMinWidth - workspaceSeparatorSize
      );
      pendingToolWidth = Math.min(
        maxToolWidth,
        Math.max(toolPanelMinWidth.value, startToolWidth - (moveEvent.clientX - startX))
      );
    }

    if (rafId === null) {
      rafId = requestAnimationFrame(updateCssVariable);
    }
  };

  const onMouseUp = () => {
    finishWorkspaceResize = null;
    document.removeEventListener('mousemove', onMouseMove);
    document.removeEventListener('mouseup', onMouseUp);
    window.removeEventListener('blur', onMouseUp);
    document.body.style.cursor = previousCursor;
    document.body.style.userSelect = previousUserSelect;
    draggingColumn.value = null;

    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }

    if (workspaceEl) {
      workspaceEl.style.removeProperty('--drag-left-width');
      workspaceEl.style.removeProperty('--drag-tool-width');
    }

    updateLayout();
    clampWorkspaceLayout();
    notifyTerminalLayoutDragging(false, { source: 'workspace-column', deferFit: true });
    nextTick(() => requestAnimationFrame(notifyTerminalLayoutResize));
  };

  document.addEventListener('mousemove', onMouseMove);
  document.addEventListener('mouseup', onMouseUp);
  window.addEventListener('blur', onMouseUp);
  finishWorkspaceResize = onMouseUp;
};

const resizeWorkspaceByKey = (axis, event) => {
  if (!['ArrowLeft', 'ArrowRight'].includes(event.key)) return;
  event.preventDefault();
  const delta = event.key === 'ArrowRight' ? 16 : -16;
  if (axis === 'columns') leftColumnWidth.value = Math.max(leftColumnMinWidth, leftColumnWidth.value + delta);
  else toolPanelWidth.value = Math.max(toolPanelMinWidth.value, toolPanelWidth.value - delta);
  clampWorkspaceLayout();
  nextTick(notifyTerminalLayoutResize);
};

const workspaceGridStyle = computed(() => {
  if (toolMaximized.value) return { gridTemplateColumns: 'minmax(0, 1fr)', gridTemplateRows: 'minmax(0, 1fr)' };
  const widthState = getWorkspaceWidthState();
  const { hasLeft, hasRight } = widthState;

  if (!hasLeft && !hasRight) {
    return {
      gridTemplateColumns: 'minmax(0, 1fr)',
      gridTemplateRows: 'minmax(0, 1fr)'
    };
  }

  if (widthState.proportional) {
    const proportionalColumns = [];
    if (hasLeft) {
      proportionalColumns.push(
        `minmax(${compactLeftMinWidth}px, var(--drag-left-width, ${widthState.leftWidth}fr))`,
        `${workspaceSeparatorSize}px`
      );
    }
    proportionalColumns.push(`minmax(${compactMainMinWidth}px, ${rightColumnMinWidth}fr)`);
    if (hasRight) {
      proportionalColumns.push(
        `${workspaceSeparatorSize}px`,
        `minmax(${compactToolMinWidth}px, var(--drag-tool-width, ${widthState.toolWidth}fr))`
      );
    }
    return {
      gridTemplateColumns: proportionalColumns.join(' '),
      gridTemplateRows: 'minmax(0, 1fr)'
    };
  }

  const availableWidth = workspaceContentWidth();
  const columns = [];
  if (hasLeft) {
    const rightReserve = hasRight ? toolPanelWidth.value + workspaceSeparatorSize : 0;
    const maxLeftWidth = Math.max(
      leftColumnMinWidth,
      availableWidth - rightColumnMinWidth - rightReserve - workspaceSeparatorSize
    );
    const leftWidth = Math.max(
      leftColumnMinWidth,
      Math.min(Number.isFinite(leftColumnWidth.value) ? leftColumnWidth.value : leftColumnMinWidth, maxLeftWidth)
    );
    columns.push(`var(--drag-left-width, ${leftWidth}px)`, `${workspaceSeparatorSize}px`);
  }

  columns.push(`minmax(${rightColumnMinWidth}px, 1fr)`);

  if (hasRight) {
    const leftReserve = hasLeft ? leftColumnWidth.value + workspaceSeparatorSize : 0;
    const maxRightWidth = Math.max(
      toolPanelMinWidth.value,
      availableWidth - leftReserve - rightColumnMinWidth - workspaceSeparatorSize
    );
    const currentToolWidth = Math.max(
      toolPanelMinWidth.value,
      Math.min(toolPanelWidth.value, maxRightWidth)
    );
    columns.push(`${workspaceSeparatorSize}px`, `var(--drag-tool-width, ${currentToolWidth}px)`);
  }

  return {
    gridTemplateColumns: columns.join(' '),
    gridTemplateRows: 'minmax(0, 1fr)'
  };
});

const workspaceLeftStackStyle = computed(() => {
  return {
    gridTemplateRows: 'minmax(0, 1fr)'
  };
});

function openSftpPanel() {
  if (!activeSessionSupportsSftp.value || visibleSessions.value.length === 0) return;
  showSftpPanel.value = true;
}

function toggleSftpPanel() {
  if (showSftpPanel.value) {
    showSftpPanel.value = false;
    return;
  }
  openSftpPanel();
}

function toggleCommandKnowledgePanel() {
  if (showCommandKnowledgePanel.value) return closeKnowledgePanel();
  showCommandKnowledgePanel.value = true;
  isSettingsVisible.value = false;
}

function buildActiveSessionDraft() {
  const activeSession = activeKey.value ? sshStore.getSession(activeKey.value) : null;
  if (!activeSession?.config) return null;

  const draft = JSON.parse(JSON.stringify(activeSession.config));
  draft.id = draft.id || activeSession.id || crypto.randomUUID();
  draft.name = draft.name || activeSession.name || `${draft.username || ''}@${draft.host || ''}`;
  return draft;
}

async function saveCurrentSessionFromMenu() {
  const draft = buildActiveSessionDraft();
  if (!draft) {
    toast.info('当前没有可保存的会话');
    return;
  }
  await sshStore.saveSessionToStorage(draft);
}

async function saveAllSessionsFromMenu() {
  const drafts = [];
  const seenIds = new Set();

  for (const session of sshStore.sessions || []) {
    if (!session?.config) continue;
    const draft = JSON.parse(JSON.stringify(session.config));
    draft.id = draft.id || session.id || crypto.randomUUID();
    draft.name = draft.name || session.name || `${draft.username || ''}@${draft.host || ''}`;
    if (seenIds.has(draft.id)) continue;
    seenIds.add(draft.id);
    drafts.push(draft);
  }

  if (drafts.length === 0) {
    toast.info('当前没有可保存的活动会话');
    return;
  }

  let successCount = 0;
  for (const draft of drafts) {
    try {
      await invokeCommand('save_session', { session: draft });
      successCount += 1;
    } catch (error) {
      console.error('Save session from menu failed:', error);
    }
  }

  await sshStore.loadSavedSessions({ force: true });

  if (successCount === drafts.length) {
    toast.success(`已保存 ${successCount} 个活动会话`);
  } else if (successCount > 0) {
    toast.warning(`已保存 ${successCount}/${drafts.length} 个活动会话`);
  } else {
    toast.error('保存活动会话失败');
  }
}

async function reconnectCurrentSessionFromMenu() {
  if (!activeKey.value) {
    toast.info('当前没有激活会话');
    return;
  }
  await reconnectSessionPanel(activeKey.value);
}

async function reconnectAllSessionsFromMenu() {
  await sshStore.reconnectAllSessions();
  for (const id of Object.keys(redisStore.sessions)) await redisStore.connect(id);
}

function openActiveSessionEditor() {
  const redis = redisStore.sessions[activeKey.value];
  if (redis) {
    showSessionModal(sshStore.savedSessions.find(profile => profile.id === redis.config.id) || redis.config);
    return;
  }
  const draft = buildActiveSessionDraft();
  if (!draft) {
    toast.info('当前没有可编辑的会话');
    return;
  }
  showSessionModal(draft);
}

function showHelpDialog() {
  confirm({
    title: 'DuskTerm 使用说明',
    content: h('div', { class: 'menu-help-dialog' }, [
      h('p', 'DuskTerm 提供 SSH 会话管理、分屏终端、SFTP 文件管理、端口隧道、安全拦截与状态监控。'),
      h('ul', [
        h('li', '“会话”用于新建连接、进入首选项和退出应用。'),
        h('li', '“编辑”用于操作当前激活终端：复制、粘贴、全选、清屏和查找。'),
        h('li', '“视图”用于打开或关闭会话列表、文件管理、命令知识库和传输列表。'),
        h('li', '“连接”用于重连、断开、同步输入、隧道管理以及编辑当前会话配置。')
      ])
    ]),
    okText: '知道了',
    cancelText: '',
  });
}

// Defer the single initial session read until after first paint. User-triggered
// loads can finish first; the store's ifNeeded guard then avoids a second IPC.
let initialSessionLoadHandle = null;
let initialSessionLoadUsesIdleCallback = false;
const scheduleInitialSessionLoad = () => {
  const load = () => {
    initialSessionLoadHandle = null;
    void sshStore.loadSavedSessions({ ifNeeded: true });
  };

  if (typeof requestIdleCallback === 'function') {
    initialSessionLoadUsesIdleCallback = true;
    initialSessionLoadHandle = requestIdleCallback(load, { timeout: 1200 });
  } else {
    initialSessionLoadUsesIdleCallback = false;
    initialSessionLoadHandle = setTimeout(load, 0);
  }
};

const { activeKey, visibleSessions, setActivePanel, movePanel } = useTerminalPanels(sshStore);
const dailyWelcomeMessage = ref(getDailyWelcomeMessage());
let dailyWelcomeTimer = null;
const refreshDailyWelcome = () => {
  if (dailyWelcomeTimer !== null) clearTimeout(dailyWelcomeTimer);
  dailyWelcomeTimer = null;
  if (visibleSessions.value.length > 0) return;

  const now = new Date();
  dailyWelcomeMessage.value = getDailyWelcomeMessage(now);
  const nextDay = new Date(now);
  nextDay.setHours(24, 0, 0, 0);
  dailyWelcomeTimer = setTimeout(refreshDailyWelcome, nextDay.getTime() - now.getTime());
};
watch(() => visibleSessions.value.length === 0, refreshDailyWelcome, { immediate: true });
onApp('focus', refreshDailyWelcome);

const duplicateSessionPanel = (panelId = activeKey.value) => {
  const redis = redisStore.sessions[panelId];
  if (redis) {
    redisStore.open(sshStore.savedSessions.find(profile => profile.id === redis.config.id) || redis.config);
    return;
  }
  const session = sshStore.getSession(panelId);
  if (session?.config) void sshStore.connectLogicWithMeta(session.config);
};
const reconnectSessionPanel = (panelId = activeKey.value) => {
  if (!panelId) return;
  return redisStore.sessions[panelId] ? redisStore.connect(panelId) : sshStore.reconnectSession(panelId);
};
const recentSessionSettings = computed(() => mainUiSettings.value.recentSessions);
const recentSessions = computed(() => {
  if (!recentSessionSettings.value.enabled) return [];
  const list = (sshStore.savedSessions || []).filter((session) => Number(session?.last_connected || 0) > 0);
  list.sort((a, b) => (b.last_connected || 0) - (a.last_connected || 0));
  return list.slice(0, recentSessionSettings.value.limit);
});

const openRecentSession = (session) => {
  if (session?.id) {
    if (isRedisProfile(session)) redisStore.open(session);
    else sshStore.connectStoredSession(session.id);
  }
};

const recentClearing = ref(false);
const getRecentSessionIcon = (session) => {
  const protocol = String(session?.protocol || 'ssh').toLowerCase();
  if (protocol === 'telnet') return Server;
  if (protocol === 'serial') return Usb;
  if (protocol === 'redis') return Database;
  return Code2;
};
const clearRecentSessionHistory = async () => {
  if (recentClearing.value || recentSessions.value.length === 0) return;
  recentClearing.value = true;
  try {
    await sshStore.clearRecentSessions();
  } finally {
    recentClearing.value = false;
  }
};

const { ensureSplitSession } = useTerminalConnection({ sshStore, activeKey });

const {
  splitTrees,
  focusedLeaf,
  ensureTree,
  setFocused,
  splitActive,
  mergeToSingle,
  closeCurrentPanel,
  closeLeaf,
  removePanelRoot,
  startSplitDrag
} = usePanelLayout({
  sshStore,
  activeKey,
  ensureSplitSession,
  visibleSessions
});

async function closeWorkspacePanel(id) {
  if (!redisStore.sessions[id]) {
    removePanelRoot(id);
    return true;
  }
  try {
    return await redisStore.close(id);
  } catch (error) {
    toast.error(String(error));
    return false;
  }
}

async function closeWorkspacePanels() {
  for (const { id } of [...visibleSessions.value]) {
    if (!await closeWorkspacePanel(id)) break;
  }
}

const activeSftpWorkspaceId = computed(() => sshStore.getSession(activeKey.value)?.id || '');
const focusedTerminalRuntimeId = computed(() => resolveFocusedSessionId(activeSftpWorkspaceId.value, focusedLeaf.value));
const activeSessionSupportsSftp = computed(() => {
  const session = sshStore.getSession(activeKey.value);
  return !!session && String(session.config?.protocol || 'ssh').toLowerCase() === 'ssh';
});
const showActiveSftpPanel = computed(
  () => showSftpPanel.value && visibleSessions.value.length > 0 && activeSessionSupportsSftp.value
);
const isSftpMounted = createOpenedMountState(showActiveSftpPanel);
const isKnowledgeMounted = createOpenedMountState(showCommandKnowledgePanel);
// 首个终端出现后在空闲时挂载快捷面板。用户提前打开时仍走原来的同步挂载入口。
watch([focusedTerminalRuntimeId, isKnowledgeMounted], ([sessionId, mounted], _, onCleanup) => {
  if (!sessionId || mounted) return;
  const prepare = () => { isKnowledgeMounted.value = true; };
  if (typeof requestIdleCallback === 'function') {
    const id = requestIdleCallback(prepare, { timeout: 1200 });
    onCleanup(() => cancelIdleCallback(id));
  } else {
    const id = setTimeout(prepare, 250);
    onCleanup(() => clearTimeout(id));
  }
}, { immediate: true });
watch(
  [showSessionPanel, showCommandKnowledgePanel, showActiveSftpPanel, showAiPanel],
  ([showLeft, showKnowledge, showSftp, showAi]) => {
    if (showLeft || showKnowledge || showSftp || showAi) nextTick(measureWorkspace);
  }
);
getActiveSftpWorkspaceId = () => activeSftpWorkspaceId.value;
watch(activeSftpWorkspaceId, async (sessionId) => {
  if (activeToolPanel.value === null || activeToolPanel.value === 'sftp') showSftpPanel.value = sftpPanelVisibility.get(sessionId);
  await nextTick();
  if (showSftpPanel.value) {
    measureWorkspace();
    window.dispatchEvent(new CustomEvent('app:sftp-layout-refresh'));
  }
}, { immediate: true });

function dispatchCommandKnowledgeToActiveTerminal(mode, detail = {}) {
  const targetSessionId = focusedTerminalRuntimeId.value;
  if (!targetSessionId) {
    toast.info('当前没有可用的终端会话');
    return;
  }

  window.dispatchEvent(new CustomEvent('command-knowledge-insert', {
    detail: {
      ...detail,
      sessionId: targetSessionId,
      execute: mode === 'execute',
    }
  }));
}

const {
  syncChannels,
  selectedSyncChannelId,
  replaceSyncChannels,
  clearSyncChannels,
  setSelectedSyncChannelId,
} = useInputRouter({ sshStore });

onApp('app:pause-sync-channel', (event) => {
  const channelId = event.detail?.channelId;
  if (!syncChannels.value.some((channel) => channel.id === channelId)) return;
  replaceSyncChannels(syncChannels.value.map((channel) => channel.id === channelId
    ? { ...channel, enabled: false } : channel));
});

const isSyncInputVisible = ref(false);
const isSyncInputMounted = createOpenedMountState(isSyncInputVisible);

const mainUiSettings = ref(loadMainUiSettings());
const backgroundAvailable = ref(false);
const backgroundResourcesInUse = ref([]);
const backgroundActive = computed(() => mainUiSettings.value.background?.enabled && backgroundAvailable.value);
watch(backgroundActive, async (active) => {
  await nextTick();
  requestAnimationFrame(() => {
    window.dispatchEvent(new CustomEvent('global-background-availability-changed', {
      detail: { active }
    }));
  });
});
const desktopPetSettings = computed(() => mainUiSettings.value.desktopPet || {});
const isAnyModalOpen = computed(() =>
  isSettingsVisible.value
  || isAboutVisible.value
  || isSessionModalVisible.value
  || isTunnelModalVisible.value
  || isSyncInputVisible.value
  || isModalVisible.value
  || isOverviewVisible.value
);
const isOverviewVisible = ref(false);
const isOverviewMounted = createOpenedMountState(isOverviewVisible);
let mainUiSettingsPersistTimer = null;

const closeAllSessionsFromOverview = async () => {
  const sessionCount = visibleSessions.value.length;
  if (sessionCount === 0) return;

  isOverviewVisible.value = false;
  try {
    await confirm({
      title: '关闭所有会话',
      content: `将关闭当前 ${sessionCount} 个会话及其分屏，所有连接会立即断开。`,
      okText: '关闭全部',
      cancelText: '取消',
      danger: true,
    });
  } catch {
    if (visibleSessions.value.length > 0) isOverviewVisible.value = true;
    return;
  }

  window.dispatchEvent(new CustomEvent('app:sync-input-stop'));
  await closeWorkspacePanels();
};

const persistMainUiSettings = (nextSettings, dispatchEvent = true) => {
  mainUiSettings.value = nextSettings;
  if (mainUiSettingsPersistTimer) clearTimeout(mainUiSettingsPersistTimer);
  mainUiSettingsPersistTimer = setTimeout(() => {
    saveMainUiSettings(mainUiSettings.value);
    if (dispatchEvent) {
      window.dispatchEvent(new CustomEvent('main-ui-settings-changed'));
    }
  }, 180);
};

const handleDesktopPetSettingsChange = (nextDesktopPetSettings) => {
  persistMainUiSettings({
    ...mainUiSettings.value,
    desktopPet: nextDesktopPetSettings
  }, false);
};

onApp('app:open-sync-input', () => {
  isSyncInputVisible.value = true;
});

// --- Modal State ---
const isModalVisible = ref(false);
const confirmLoading = ref(false);
// Hostkey prompt — uses AlertDialog directly (not imperative confirm())
const hostkeyPrompt = ref({
  visible: false,
  title: '',
  host: '',
  port: 22,
  algorithm: '',
  fingerprint: '',
  warning: '',
  confirmCommand: '',
  sessionId: '',
});
const formState = ref({
  host: '',
  port: 22,
  username: 'root',
  password: ''
});

// --- Actions ---
const showModal = () => {
  isModalVisible.value = true;
};

const handleConnect = async () => {
  confirmLoading.value = true;
  try {
    const config = { ...formState.value, port: Number(formState.value.port) };
    await sshStore.connectLogic(config);
    isModalVisible.value = false;
  } catch (err) {
    toast.error(`连接失败：${err}`);
  } finally {
    confirmLoading.value = false;
  }
};

// --- Keybindings ---
const keybindingDefault = getPreferenceDefaults('keybindings');
const keybindings = ref({ ...keybindingDefault });

const loadKeybindings = () => {
  try {
    keybindings.value = { ...keybindingDefault, ...loadPreference('keybindings') };
  } catch (e) {
    keybindings.value = { ...keybindingDefault };
  }
};

// Action handlers mapped to SettingsModal key names
const keybindingActions = {
  splitHorizontal: () => splitActive('horizontal'),
  splitVertical: () => splitActive('vertical'),
  closeSession: () => { if (activeKey.value) void closeWorkspacePanel(activeKey.value); },
  closeSplitTerminal: () => closeCurrentPanel(),
  nextSession: () => {
    const list = visibleSessions.value;
    if (list.length > 1) {
      const idx = list.findIndex(s => s.id === activeKey.value);
      const next = list[(idx + 1) % list.length];
      if (next) activeKey.value = next.id;
    }
  },
  prevSession: () => {
    const list = visibleSessions.value;
    if (list.length > 1) {
      const idx = list.findIndex(s => s.id === activeKey.value);
      const prev = list[(idx - 1 + list.length) % list.length];
      if (prev) activeKey.value = prev.id;
    }
  },
  sessionList: () => {
    showSessionPanel.value = !showSessionPanel.value;
    if (showSessionPanel.value) sshStore.loadSavedSessions();
  },
  sftpPanel: () => { toggleSftpPanel(); },
  commandKnowledge: () => { toggleCommandKnowledgePanel(); },
  transferList: () => { toggleTransferPanelVisibility(); },
  aiPanel: () => { toggleAiPanel(); },
  hideOtherPanels: () => {
    showSessionPanel.value = false;
    // 清空右侧工具的可见状态会触发已有监听，结束 AI 最大化。
    activeToolPanel.value = null;
    closeTransferPanel();
  },
  sftpParentDirectory: () => {
    if (!showActiveSftpPanel.value) return false;
    window.dispatchEvent(new CustomEvent('app:sftp-go-up'));
    return true;
  },
  overview: () => { isOverviewVisible.value = !isOverviewVisible.value; },
  copySession: () => duplicateSessionPanel(),
  toggleFind: () => {
    window.dispatchEvent(new CustomEvent('app:terminal-find'));
  },
};

// Build normalized combo → action key lookup, reactively updated when keybindings change
const comboActionMap = computed(() => {
  const map = new Map();
  for (const [actionKey, combo] of Object.entries(keybindings.value)) {
    if (!combo || !String(combo).trim()) continue;
    const normalized = normalizeBindingCombo(combo);
    if (normalized && keybindingActions[actionKey]) {
      map.set(normalized, actionKey);
    }
  }
  return map;
});

const normalizeKeyEvent = (e) => {
  const parts = [];
  if (e.ctrlKey) parts.push('Ctrl');
  if (e.shiftKey) parts.push('Shift');
  if (e.altKey) parts.push('Alt');

  const modifierOnlyKeys = ['Control', 'Shift', 'Alt', 'Meta'];
  if (modifierOnlyKeys.includes(e.key)) {
    return '';
  }

  let key = e.key === ' ' ? 'Space' : e.key;
  if (key === 'Esc') key = 'Escape';
  if (key === '+' || key === '=') {
    key = '+';
    const shiftIndex = parts.indexOf('Shift');
    if (shiftIndex >= 0) parts.splice(shiftIndex, 1);
  }
  if (key === '_' || key === '-') {
    key = '-';
    const shiftIndex = parts.indexOf('Shift');
    if (shiftIndex >= 0) parts.splice(shiftIndex, 1);
  }
  if (key.length === 1) key = key.toUpperCase();
  parts.push(key);
  return parts.join('+');
};

const handleGlobalKeydown = (e) => {
  if (e.defaultPrevented || e.isComposing) return;
  // 设置面板打开时不执行全局快捷键，避免录制快捷键时被已保存的绑定拦截
  if (isSettingsVisible.value || isAboutVisible.value) return;

  // Fast-path: skip unmodified single keys — vast majority of keystrokes
  if (!e.ctrlKey && !e.shiftKey && !e.altKey && !e.metaKey) return;

  // Check user-configured keybindings
  const normalized = normalizeKeyEvent(e).toLowerCase();
  if (normalized) {
    const actionKey = comboActionMap.value.get(normalized);
    if (actionKey && keybindingActions[actionKey]) {
      // 关闭后活动会话会立即切换，按键连发不能继续关闭下一个会话或分屏。
      if (e.repeat && (actionKey === 'closeSession' || actionKey === 'closeSplitTerminal')) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      const handled = keybindingActions[actionKey]();
      if (handled === false) return;
      e.preventDefault();
      e.stopPropagation();
      return;
    }
  }
};

let unlistenHostkey = null;
let unlistenSftpProgress = null;

// 多会话同时建连时依次确认，每次只展示一个不可被其他握手覆盖的指纹。
const hostkeyQueue = [];
let hostkeySubmitting = false;
const nextHostkeyPrompt = () => {
  if (hostkeySubmitting || hostkeyPrompt.value.visible || !hostkeyQueue.length) return;
  hostkeyPrompt.value = hostkeyQueue.shift();
};

const finishSftpPrompt = (id) => {
  const index = hostkeyQueue.findIndex(item => item.sessionId === id);
  if (index >= 0) hostkeyQueue.splice(index, 1);
  if (hostkeyPrompt.value.sessionId === id) {
    hostkeyPrompt.value.visible = false;
    nextTick(nextHostkeyPrompt);
  }
};

const showHostkeyPrompt = (payload) => {
  if (!payload?.sessionId) return;
  hostkeyQueue.push({
    visible: true,
    title: payload.warning ? '⚠️ 主机指纹不匹配' : '首次连接主机指纹确认',
    host: payload.host || '',
    port: payload.port || 22,
    algorithm: payload.algorithm || '',
    fingerprint: payload.fingerprint || '',
    warning: payload.warning || '',
    confirmCommand: payload.confirmCommand || 'confirm_hostkey',
    sessionId: payload.sessionId,
  });
  nextHostkeyPrompt();
};

let handledMouseBindingButton = null;

const mouseBindingAction = (event) => {
  const normalized = normalizeMouseBindingEvent(event).toLowerCase();
  if (!normalized) return '';
  return comboActionMap.value.get(normalized) || '';
};

const handleGlobalMousedown = (event) => {
  handledMouseBindingButton = null;
  if (isSettingsVisible.value || isAboutVisible.value) return;
  const actionKey = mouseBindingAction(event);
  if (!actionKey || !keybindingActions[actionKey]) return;
  if (actionKey === 'sftpParentDirectory' && !event.target?.closest?.('.file-manager')) return;

  const handled = keybindingActions[actionKey]();
  if (handled === false) return;
  handledMouseBindingButton = event.button;
  event.preventDefault();
  event.stopPropagation();
};

const suppressHandledMouseBinding = (event) => {
  if (handledMouseBindingButton !== event.button) return;
  event.preventDefault();
  event.stopPropagation();
  setTimeout(() => {
    if (handledMouseBindingButton === event.button) handledMouseBindingButton = null;
  }, 0);
};

const respondToHostkey = async (accept) => {
  if (hostkeySubmitting) return;
  const p = hostkeyPrompt.value;
  hostkeySubmitting = true;
  p.visible = false;
  try {
    await invokeCommand(p.confirmCommand, { sessionId: p.sessionId, accept });
  } catch (error) {
    toast.error('确认失败: ' + error);
  } finally {
    hostkeySubmitting = false;
    await nextTick();
    nextHostkeyPrompt();
  }
};

const onHostkeyAccept = () => respondToHostkey(true);
const onHostkeyReject = () => respondToHostkey(false);

const refreshMainUiSettings = (event) => {
  const previewSettings = event?.detail?.settings;
  mainUiSettings.value = previewSettings
    ? normalizeMainUiSettings(previewSettings)
    : loadMainUiSettings();
};

const cleanupUnusedBackgroundResources = () => {
  const retainedResourceIds = normalizeMainUiSettings(mainUiSettings.value).background.recentAssets
    .map((asset) => asset.resourceId)
    .filter(Boolean);
  void invokeCommand('cleanup_background_resources', { retainedResourceIds }).catch(() => {});
};

onMounted(async () => {
  if (isTauriRuntime()) {
    void updateStore.loadVersion();
    updateCheckTimer = setTimeout(async () => {
      if (!updateStore.autoCheck || updateStore.status !== 'idle') return;
      const info = await updateStore.check();
      if (!info || isAboutVisible.value || updateStore.status !== 'available') return;
      toast.info({
        key: 'app-update',
        message: `发现新版本 v${info.version}`,
        duration: 15000,
        actions: [
          { label: '立即更新', onClick: () => {
            isAboutVisible.value = true;
            void updateStore.download();
          } },
          { label: '稍后' },
        ],
      });
    }, 1500);
  }
  const unlistenSshHostkey = await listenEvent('ssh-hostkey-request', showHostkeyPrompt);
  const unlistenSftpHostkey = await listenEvent('sftp-hostkey-request', showHostkeyPrompt);
  const unlistenSftpFinished = await listenEvent('sftp-hostkey-finished', finishSftpPrompt);
  unlistenSftpProgress = await listenEvent('sftp-progress', transferStore.applyProgress);
  unlistenHostkey = () => {
    unlistenSshHostkey?.();
    unlistenSftpHostkey?.();
    unlistenSftpFinished?.();
  };
  scheduleInitialSessionLoad();
  void tunnelStore.refresh().catch(error => { console.error('Failed to load tunnel status:', error); });
  loadKeybindings();
  refreshMainUiSettings();
  cleanupUnusedBackgroundResources();
  // Scope storage events to relevant keys to avoid unnecessary work
  const _onStorage = (e) => {
    if (!e.key || e.key.startsWith('main-ui') || e.key.startsWith('keybinding')) {
      refreshMainUiSettings();
    }
  };
  window.addEventListener('storage', _onStorage);
  _appEvts.push(['storage', _onStorage]);
  window.addEventListener('keybindings-changed', loadKeybindings);
  window.addEventListener('main-ui-settings-changed', refreshMainUiSettings);
  window.addEventListener('keydown', handleGlobalKeydown, true);
  window.addEventListener('mousedown', handleGlobalMousedown, true);
  window.addEventListener('mouseup', suppressHandledMouseBinding, true);
  window.addEventListener('auxclick', suppressHandledMouseBinding, true);

});

onUnmounted(() => {
  if (updateCheckTimer !== null) clearTimeout(updateCheckTimer);
  if (dailyWelcomeTimer !== null) clearTimeout(dailyWelcomeTimer);
  finishWorkspaceResize?.();
  if (_measureWorkspaceRaf) cancelAnimationFrame(_measureWorkspaceRaf);
  document.documentElement.removeAttribute('data-layout-interacting');
  if (unlistenHostkey) unlistenHostkey();
  if (unlistenSftpProgress) unlistenSftpProgress();
  if (sftpPanelTransitionTimer) {
    clearTimeout(sftpPanelTransitionTimer);
    sftpPanelTransitionTimer = null;
  }
  window.removeEventListener('keybindings-changed', loadKeybindings);
  window.removeEventListener('main-ui-settings-changed', refreshMainUiSettings);
  window.removeEventListener('keydown', handleGlobalKeydown, true);
  window.removeEventListener('mousedown', handleGlobalMousedown, true);
  window.removeEventListener('mouseup', suppressHandledMouseBinding, true);
  window.removeEventListener('auxclick', suppressHandledMouseBinding, true);
  if (mainUiSettingsPersistTimer) clearTimeout(mainUiSettingsPersistTimer);
  if (initialSessionLoadHandle !== null) {
    if (initialSessionLoadUsesIdleCallback && typeof cancelIdleCallback === 'function') {
      cancelIdleCallback(initialSessionLoadHandle);
    } else {
      clearTimeout(initialSessionLoadHandle);
    }
    initialSessionLoadHandle = null;
  }
  // Cleanup all app:* / gesture / storage event listeners
  for (const [event, handler] of _appEvts) {
    window.removeEventListener(event, handler);
  }
  _appEvts.length = 0;
});

useWindowInteraction({ onResize: measureWorkspace });

</script>

<template>
  <TooltipProvider>
    <ConfirmDialog />

    <!-- Hostkey fingerprint confirmation (declarative, not imperative confirm) -->
    <AlertDialog :key="hostkeyPrompt.sessionId" :open="hostkeyPrompt.visible">
      <AlertDialogContent :z-index="2400" @escape-key-down.prevent="onHostkeyReject">
        <AlertDialogHeader>
          <AlertDialogTitle>{{ hostkeyPrompt.title }}</AlertDialogTitle>
          <AlertDialogDescription>
            <p>主机: {{ hostkeyPrompt.host }}:{{ hostkeyPrompt.port }}</p>
            <p>算法: {{ hostkeyPrompt.algorithm }}</p>
            <p style="word-break:break-all">指纹(SHA256): {{ hostkeyPrompt.fingerprint }}</p>
            <p v-if="hostkeyPrompt.warning"
              style="color: hsl(var(--destructive)); margin-top: 8px; white-space: pre-wrap;">{{ hostkeyPrompt.warning
              }}</p>
            <p v-else style="color: hsl(var(--muted-foreground));">请确认指纹是否可信。接受后将保存到本地 known_hosts。</p>
          </AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel @click="onHostkeyReject">拒绝</AlertDialogCancel>
          <AlertDialogAction @click="onHostkeyAccept">
            {{ hostkeyPrompt.warning ? '仍接受（更新密钥）' : '接受并保存' }}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
    <div class="app-shell has-floating-surfaces" :class="{ 'has-global-background': backgroundActive }">
      <GlobalBackground :settings="mainUiSettings.background" @availability-change="backgroundAvailable = $event"
        @resources-in-use-change="backgroundResourcesInUse = $event" />
      <CustomTitlebar :sftp-active="showActiveSftpPanel"
        :sftp-disabled="visibleSessions.length === 0 || !activeSessionSupportsSftp"
        :knowledge-active="showCommandKnowledgePanel" :ai-active="showAiPanel" :ai-busy="!!aiStore.active"
        :session-panel-active="showSessionPanel"
        :transfer-visible="transferPanelVisible"
        :keybindings="keybindings"
        @toggle-sftp="toggleSftpPanel"
        @toggle-transfer="toggleTransferPanelVisibility" />
      <Teleport to="body">
        <div class="global-toast-layer" aria-live="polite" aria-atomic="false">
          <ToastContainer />
        </div>
      </Teleport>
      <div ref="workspaceRef" class="workspace-grid main-only"
        :class="{ 'has-left-panels': hasWorkspaceLeftPanels, 'has-right-panel': hasWorkspaceRightPanel, 'tool-maximized': toolMaximized }"
        :style="workspaceGridStyle">
        <!-- Left: Session List (inline panel, not overlay) -->
        <div v-if="hasWorkspaceLeftPanels" v-show="!toolMaximized" class="workspace-left-stack" :style="workspaceLeftStackStyle">
          <TiledPanel class="workspace-panel workspace-panel-session" :dense="true" :padded="false">
            <SessionList :width="'100%'"
              @open-create="() => { showSessionModal(null); }" @open-edit="(s) => { openSavedSessionEditor(s); }"
              @close="showSessionPanel = false" />
          </TiledPanel>
        </div>

        <!-- Column resize handle -->
        <div v-if="hasWorkspaceLeftPanels && !toolMaximized" class="workspace-separator workspace-separator-vertical"
          :class="{ 'is-dragging': draggingColumn === 'columns' }"
          role="separator" tabindex="0" aria-label="调整会话面板宽度" aria-orientation="vertical" :aria-valuenow="Math.round(leftColumnWidth)" @keydown="resizeWorkspaceByKey('columns', $event)"
          @mousedown="startWorkspaceResize('columns', $event)" />

        <TiledPanel v-show="!toolMaximized" class="workspace-panel workspace-panel-main"
          :class="{ 'is-empty': visibleSessions.length === 0 }"
          :dense="true" :padded="false" aria-label="主界面面板">
          <div class="main-panel-body">
            <div v-if="visibleSessions.length === 0" class="empty-state">
              <div class="empty-left">
                <div v-if="mainUiSettings.showWelcome" class="welcome-actions">
                  <h1>DuskTerm</h1>
                  <p>{{ dailyWelcomeMessage }}</p>
                  <div>
                    <Button size="sm" @click="showSessionModal(null)">新建连接</Button>
                    <Button size="sm" variant="outline" @click="showSessionPanel = true; sshStore.loadSavedSessions()">打开会话列表</Button>
                  </div>
                </div>
                <div v-if="recentSessionSettings.enabled" class="recent-sessions-tree-container">
                  <div class="tree-header">
                    <span>最近会话</span>
                    <TooltipHint v-if="recentSessions.length" text="清空最近会话">
                      <button type="button" class="recent-clear-button"
                        :disabled="recentClearing" aria-label="清空最近会话"
                        @click.stop="clearRecentSessionHistory">
                        <Trash2 :size="14" />
                      </button>
                    </TooltipHint>
                  </div>
                  <div v-if="recentSessions.length === 0" class="no-recent">连接过的会话会显示在这里</div>
                  <div v-else class="tree-list">
                    <button v-for="s in recentSessions" :key="s.id" type="button" class="tree-item"
                      @click="openRecentSession(s)">
                      <component :is="getRecentSessionIcon(s)" class="tree-icon" />
                      <span class="tree-text">{{ s.name || `${s.username}@${s.host}` }}</span>
                    </button>
                  </div>
                </div>
              </div>
            </div>
            <TerminalPanelManager v-else :panels="visibleSessions" :active-panel-id="activeKey"
              :split-trees="splitTrees" :focused-leaf="focusedLeaf" :resolve-tree="ensureTree"
              :on-split-drag="startSplitDrag" :on-set-focused="setFocused" @activate="setActivePanel"
              @close-panel="closeWorkspacePanel" @duplicate-panel="duplicateSessionPanel"
              @reconnect-panel="reconnectSessionPanel" @move-panel="movePanel" />

            <DesktopPet :settings="desktopPetSettings" :suspend="isAnyModalOpen"
              :paused="hasWorkspaceRightPanel || layoutInteracting"
              @settings-change="handleDesktopPetSettingsChange" />
          </div>
        </TiledPanel>

        <div v-if="hasWorkspaceRightPanel && !toolMaximized" class="workspace-separator workspace-separator-vertical"
          :class="{ 'is-dragging': draggingColumn === 'tool' }"
          role="separator" tabindex="0" aria-label="调整工具面板宽度" aria-orientation="vertical" :aria-valuenow="Math.round(toolPanelWidth)" @keydown="resizeWorkspaceByKey('tool', $event)"
          @mousedown="startWorkspaceResize('tool', $event)" />

        <TiledPanel v-show="hasWorkspaceRightPanel" class="workspace-panel workspace-panel-tool" :dense="true"
          :padded="false" :aria-label="showActiveSftpPanel ? 'SFTP 文件管理' : showAiPanel ? '智能助手' : '命令知识库'">
            <AiPanel v-if="isAiMounted" v-show="showAiPanel" :visible="showAiPanel" :terminal-session-id="focusedTerminalRuntimeId" :maximized="showAiPanel && toolMaximized" @maximize="toolMaximized = !toolMaximized" @close="activeToolPanel = null" />
            <FileManager v-if="isSftpMounted" v-show="showActiveSftpPanel"
              :sessionId="activeSftpWorkspaceId" :follow-session-id="focusedTerminalRuntimeId"
              :visible="showActiveSftpPanel" @close="showSftpPanel = false" />
            <CommandKnowledgePanel v-if="isKnowledgeMounted" v-show="showCommandKnowledgePanel"
              :visible="showCommandKnowledgePanel" :maximized="showCommandKnowledgePanel && toolMaximized"
              @maximize="toolMaximized = !toolMaximized" :session-id="focusedTerminalRuntimeId" :request="knowledgeRequest"
              @handled="knowledgeRequest = null" @close="closeKnowledgePanel"
              @insert-command="(detail) => dispatchCommandKnowledgeToActiveTerminal('insert', detail)"
              @execute-command="(detail) => dispatchCommandKnowledgeToActiveTerminal('execute', detail)" />
        </TiledPanel>
      </div>

      <TransferPanel v-if="transferPanelVisible" :expanded="transferPanelExpanded"
        @toggle="transferPanelExpanded = !transferPanelExpanded"
        @close="closeTransferPanel" />

      <!-- Session Modal -->
      <SessionModal v-if="isSessionModalMounted" v-model:visible="isSessionModalVisible"
        :sessionData="currentEditSession" @redis-saved="finishRedisProfileEditor" />

      <TunnelModal v-if="isTunnelModalMounted" v-model:visible="isTunnelModalVisible"
        :preferred-session-id="preferredTunnelSessionId"
        :preferred-runtime-session-id="preferredTunnelRuntimeSessionId" :open-mode="tunnelOpenMode" />

      <!-- Settings Modal -->
      <SettingsModal v-if="isSettingsMounted" v-model:visible="isSettingsVisible"
        :background-resources-in-use="backgroundResourcesInUse" />
      <AboutDialog v-if="isAboutMounted" v-model:visible="isAboutVisible" :active-work="hasActiveUpdateWork" />

      <SyncInputModal v-if="isSyncInputMounted" v-model:visible="isSyncInputVisible"
        :active-key="activeSftpWorkspaceId" :sync-channels="syncChannels"
        :selected-channel-id="selectedSyncChannelId"
        :replace-sync-channels="replaceSyncChannels" :clear-sync-channels="clearSyncChannels"
        :set-selected-sync-channel-id="setSelectedSyncChannelId" />

      <!-- Security Lock Screen -->
      <LockScreen />

      <!-- Session Overview (Ctrl+`) -->
      <SessionOverview v-if="isOverviewMounted" :visible="isOverviewVisible" :sessions="visibleSessions"
        :sync-channels="syncChannels"
        :active-session-id="activeKey"
        @close="isOverviewVisible = false" @select="(id) => { setActivePanel(id); }"
        @close-all="closeAllSessionsFromOverview" />

    </div>

  </TooltipProvider>
</template>

<style>
:root {
  --app-gutter: 16px;
  --command-bar-height: 52px;
  --sider-min-width: 260px;
}

.logo {
  height: 64px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-bottom: 1px solid var(--app-border-shadow, #E4E4E6);
}

.logo h2 {
  margin: 0;
  font-size: 18px;
  font-weight: bold;
  color: var(--color-primary);
}

.sider-content {
  padding: 16px;
}

.app-shell .workspace-grid.tool-maximized > .workspace-panel-tool { margin-top: 0; height: 100%; }
.workspace-grid {
  flex: 1;
  display: grid;
  grid-template-columns: minmax(320px, 30vw) minmax(0, 1fr);
  gap: v-bind('workspaceGridGap + "px"');
  min-height: 0;
  padding: 12px;
  box-sizing: border-box;
  align-items: stretch;
  overflow-x: auto;
  overflow-y: hidden;
  background: var(--app-workspace-bg);
  box-shadow: inset 0 0 0 1px var(--app-workspace-gap);
  contain: layout style;
}

.app-shell {
  position: relative;
  z-index: 0;
  height: 100vh;
  display: flex;
  flex-direction: column;
  background: var(--app-workspace-bg);
  isolation: isolate;
}

.global-toast-layer {
  position: fixed;
  z-index: var(--z-toast);
  top: 52px;
  left: 50%;
  display: flex;
  width: calc(100vw - 24px);
  align-items: flex-start;
  justify-content: center;
  box-sizing: border-box;
  pointer-events: none;
  overflow: visible;
  transform: translateX(-50%);
}

.app-shell > :not(.global-background) { position: relative; z-index: 1; }
.app-shell > .dusk-titlebar { z-index: var(--z-chrome); }
.app-shell.has-floating-surfaces {
  --workspace-surface-bg: var(--app-panel-bg);
  --workspace-side-panel-top-offset: 0px;
  --tb-bg: var(--workspace-surface-bg);
  --tb-border: var(--app-panel-border);
  --tb-shadow: var(--app-panel-shadow);
}
.app-shell.has-global-background {
  --workspace-surface-bg: color-mix(in srgb, var(--app-panel-bg) 78%, transparent);
  --workspace-split-gap-bg: transparent;
  background: transparent;
}
.app-shell.has-floating-surfaces:not(.has-global-background) .workspace-panel { box-shadow: none; }
.app-shell.has-floating-surfaces .workspace-grid {
  padding: 0 4px 4px;
  background: transparent;
  box-shadow: none;
}
.app-shell.has-floating-surfaces .workspace-panel-main.tiled-panel.is-empty {
  background: transparent;
  border-color: transparent;
  box-shadow: none;
}
.app-shell.has-floating-surfaces .workspace-panel-main :deep(.tiled-panel__body) {
  padding: 0;
}
.app-shell.has-floating-surfaces .workspace-panel-session,
.app-shell.has-floating-surfaces .workspace-panel-tool {
  margin-top: var(--workspace-side-panel-top-offset);
  height: calc(100% - var(--workspace-side-panel-top-offset));
}
/* will-change removed: triggers excessive GPU layering on iGPU,
   causing re-rasterization of the entire tiled workspace on every drag frame */

.workspace-grid:not(.has-left-panels) {
  grid-template-columns: minmax(0, 1fr);
}

.workspace-grid.has-right-panel {
  grid-auto-rows: minmax(0, 1fr);
}

.workspace-grid.has-right-panel .desktop-pet-layer {
  display: none;
}

.workspace-left-stack {
  display: grid;
  gap: 6px;
  min-width: 0;
  min-height: 0;
  height: 100%;
  contain: layout style;
}

.workspace-grid.has-left-panels {
  grid-auto-rows: minmax(0, 1fr);
}

.workspace-panel {
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.workspace-panel-main {
  min-width: 0;
  overflow: hidden;
}

.workspace-panel-tool {
  min-width: 0;
  overflow: hidden;
  position: relative;
  z-index: 30;
}

.workspace-panel-tool :deep(.tiled-panel__body) {
  padding: 0;
  overflow: hidden;
}

.workspace-panel-session :deep(.session-panel),
.workspace-panel-tool :deep(.command-knowledge-panel),
.workspace-panel-tool :deep(.file-manager) {
  width: 100% !important;
  height: 100%;
}

.workspace-panel-session :deep(.session-panel > *) {
  width: 100%;
}

.workspace-separator {
  position: relative;
  z-index: 35;
  background: transparent;
  border: 0;
  margin: 0;
  padding: 0;
  opacity: 1;
  user-select: none;
  touch-action: none;
}

.workspace-separator:hover,
.workspace-separator:active,
.workspace-separator:focus {
  background: transparent;
  opacity: 1;
}
.workspace-separator::before { content: ''; position: absolute; inset: 0 -3px; }
.workspace-separator::after {
  content: '';
  position: absolute;
  top: 50%;
  left: 50%;
  width: 1px;
  height: 26px;
  max-height: 100%;
  transform: translate(-50%, -50%);
  border-radius: 2px;
  background: var(--app-panel-resize-handle);
  pointer-events: none;
}
.workspace-separator:is(:hover, :focus-visible, .is-dragging)::after { background: var(--app-focus-border); }

.workspace-separator-vertical {
  width: 4px;
  cursor: col-resize;
}

.workspace-separator-horizontal {
  height: 4px;
  cursor: row-resize;
}

.workspace-separator:focus-visible {
  outline: none;
}

.main-panel-body {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
}

.empty-state {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: row;
  align-items: center;
  justify-content: center;
  gap: 80px;
  overflow: hidden;
}

.empty-left {
  width: min(340px, calc(100% - 24px));
  min-width: 0;
  max-height: 100%;
  overflow-y: auto;
  background: transparent;
  border-right: none;
  display: flex;
  flex-direction: column;
  padding: 0;
}
.welcome-actions { flex-shrink: 0; }
.welcome-actions { margin-bottom: 22px; padding: 12px 0; }
.welcome-actions h1 { margin: 0 0 8px; font-size: 24px; font-weight: 650; color: var(--app-text); }
.welcome-actions p { margin: 0 0 18px; color: var(--app-text-muted); }
.welcome-actions > div { display: flex; flex-wrap: wrap; gap: 8px; }

/* Tree Styles */
.recent-sessions-tree-container {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-height: 100px;
  max-height: 260px;
  padding: 12px;
  border: 1px solid color-mix(in srgb, var(--app-border-light) 70%, transparent);
  border-radius: var(--niri-radius-lg, 14px);
  background: color-mix(in srgb, var(--app-bg-dialog) 54%, transparent);
  box-shadow: 0 8px 28px color-mix(in srgb, var(--app-workspace-gap, #000) 18%, transparent);
  box-sizing: border-box;
}

.tree-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-weight: bold;
  font-size: 14px;
  color: var(--app-text-muted);
  border-bottom: 1px solid var(--app-border-light);
  padding-bottom: 8px;
  margin-bottom: 8px;
}

.recent-clear-button {
  display: inline-flex;
  width: 24px;
  height: 24px;
  align-items: center;
  justify-content: center;
  margin: -4px -4px -4px 8px;
  padding: 0;
  border: 0;
  border-radius: 5px;
  color: var(--app-text-muted);
  background: transparent;
  cursor: pointer;
  opacity: 0;
  transition: opacity var(--app-motion-control), color var(--app-motion-control), background var(--app-motion-control);
}

.recent-sessions-tree-container:hover .recent-clear-button,
.recent-clear-button:focus-visible {
  opacity: 1;
}

.recent-clear-button:hover {
  color: var(--color-danger);
  background: color-mix(in srgb, var(--color-danger) 12%, transparent);
}

.recent-clear-button:disabled {
  cursor: wait;
  opacity: .45;
}

.tree-list {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1;
  /* Fill height */
  overflow-y: auto;
}

.tree-item {
  display: flex;
  width: 100%;
  align-items: center;
  padding: 4px 8px;
  border: 0;
  cursor: pointer;
  border-radius: 2px;
  color: var(--app-text);
  background: transparent;
  font-size: 13px;
  text-align: left;
  transition: background 0.1s;
}

.tree-item:hover,
.tree-item:focus-visible {
  outline: none;
  background: var(--app-selection-bg);
  color: var(--app-selection-text);
}

.tree-icon {
  margin-right: 8px;
  font-size: 14px;
  opacity: 0.7;
}

.tree-text {
  flex: 1;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.tree-time {
  font-size: 11px;
  opacity: 0.5;
  margin-left: 8px;
}

.no-recent {
  font-style: italic;
  color: var(--app-text-muted);
  padding: 8px;
}

.welcome-text {
  text-align: center;
  color: var(--app-text-muted);
  font-family: var(--font-mono);
}

.welcome-text h3 {
  margin: 0 0 8px 0;
  font-size: 24px;
  text-transform: uppercase;
  letter-spacing: 2px;
  color: var(--color-success);
  text-shadow: 0 0 10px rgba(82, 196, 26, 0.5);
}

/* Dark mode adjustments for empty state parts that rely on XP vars */
html.dark .empty-left {
  background: transparent;
  border-right: none;
}

/* Remove old empty state styles that conflict */
/* .empty-content, .recent-sessions, etc. are replaced */

.terminal-tabs {
  height: 100%;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  /* Prevent double scrollbars */
}

.custom-tab-label {
  /* Increase hit area for drag */
  display: inline-block;
  width: 100%;
  height: 100%;
  cursor: grab;
}

.custom-tab-label:active {
  cursor: grabbing;
}

.resize-handle {
  position: absolute;
  right: 0;
  top: 0;
  bottom: 0;
  width: 4px;
  cursor: col-resize;
  z-index: 100;
  background: var(--app-bg-dialog);
  border-left: 1px solid var(--app-border-shadow);
  transition: background 0.2s;
}

.resize-handle:hover {
  background: var(--app-btn-hover);
}

html.dark .resize-handle {
  background: var(--app-bg-dialog, #282C34);
  border-left: 1px solid var(--app-border-shadow, rgba(255, 255, 255, 0.08));
}

html.dark .resize-handle:hover {
  background: var(--app-border-shadow, rgba(255, 255, 255, 0.08));
}

.session-list-resize-handle {
  position: absolute;
  right: 0;
  top: 0;
  width: 100%;
  height: 5px;
  cursor: row-resize;
  z-index: 10;
  background: transparent;
  transition: background 0.2s;
}

.session-list-resize-handle:hover,
.session-list-resize-handle:active {
  background: var(--mac-accent);
}

.h-resize-handle {
  height: 4px;
  /* Slightly thinner */
  background: var(--app-bg-dialog);
  border-top: 1px solid var(--app-border-shadow);
  border-bottom: 1px solid var(--app-border-light);
  cursor: row-resize;
  transition: background 0.2s;
  z-index: 10;
}

.h-resize-handle:hover,
.h-resize-handle:active {
  background: var(--app-btn-hover);
}

html.dark .h-resize-handle {
  background: var(--app-bg-dialog, #282C34);
  border-top: 1px solid var(--app-border-shadow, rgba(255, 255, 255, 0.08));
  border-bottom: 1px solid #000;
}

html.dark .h-resize-handle:hover {
  background: var(--app-border-shadow, rgba(255, 255, 255, 0.08));
}

.cmd-dropdown-btn {
  gap: 6px;
}

.cmd-down {
  font-size: 10px;
  margin-left: 2px;
}

.cmd-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  min-width: 260px;
}

/* ── Workspace panel session (left sidebar) ── */
.workspace-panel-session {
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow: hidden;
}

.workspace-panel-session :deep(.tiled-panel__body) {
  padding: 0;
  overflow: hidden;
}
</style>
