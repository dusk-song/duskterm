<script setup>
import { X } from '@lucide/vue';
import { computed, nextTick, onBeforeUnmount, onBeforeUpdate, onMounted, reactive, ref, watch } from 'vue';
import ContextMenu from '@/components/ui/context-menu/ContextMenu.vue';
import ContextMenuContent from '@/components/ui/context-menu/ContextMenuContent.vue';
import ContextMenuItem from '@/components/ui/context-menu/ContextMenuItem.vue';
import ContextMenuSeparator from '@/components/ui/context-menu/ContextMenuSeparator.vue';
import ContextMenuTrigger from '@/components/ui/context-menu/ContextMenuTrigger.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import { toast } from '@/composables/useToast';
import { useTabReorder } from '@/composables/useTabReorder';
import { buildSessionDisplayNameMap } from '@/utils/sessionOverview';

const props = defineProps({
  panels: { type: Array, required: true },
  activePanelId: { type: String, default: null }
});

const emit = defineEmits(['activate', 'close', 'duplicate', 'reconnect', 'move']);
const tabListRef = ref(null);
const tabItemRefs = new Map();
const tabButtonRefs = new Map();
const tabWidths = reactive(new Map());
const MIN_TAB_WIDTH = 112;
const MAX_TAB_WIDTH = 240;
const DEFAULT_TAB_WIDTH = 132;
let tabResize = null;
let resizeObserver = null;
const { draggingId, dropTarget, ghost, ghostRef, start: startDrag, cancel: cancelDrag, captureClick } = useTabReorder({
  listRef: tabListRef,
  itemRefs: tabItemRefs,
  onMove: (...args) => emit('move', ...args)
});

const displayNames = computed(() => buildSessionDisplayNameMap(props.panels));
const panelIds = computed(() => props.panels.map((panel) => panel.id).join('|'));

const getDisplayName = (panel) => displayNames.value.get(panel.id)
  || panel.name
  || panel.config?.name
  || '未命名会话';

const getClipboardValues = (panel) => {
  const config = panel?.config || {};
  const protocol = String(config.protocol || panel?.protocol || 'ssh').trim().toLowerCase();
  const host = String(config.host || panel?.host || '').trim();
  const username = String(config.username || panel?.username || '').trim();
  const port = Number(config.port || panel?.port || 0);
  const connectionHost = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  let connection = '';

  if (host) {
    connection = `${username ? `${username}@` : ''}${connectionHost}${port > 0 ? `:${port}` : ''}`;
  } else if (protocol === 'serial') {
    connection = String(config.serial_path || panel?.serial_path || '').trim();
  } else if (protocol === 'local') {
    connection = String(config.local_shell_name || panel?.local_shell_name || '').trim();
  }

  return {
    name: getDisplayName(panel),
    host,
    username,
    connection,
    cwd: String(panel?.cwd || '').trim()
  };
};

const copyPanelValue = async (panel, key) => {
  const values = getClipboardValues(panel);
  const value = values[key];
  if (!value) return;
  const labels = {
    name: '会话名称',
    host: '主机地址',
    username: '用户名',
    connection: '连接信息',
    cwd: '当前目录'
  };
  const label = labels[key] || '内容';
  try {
    await navigator.clipboard.writeText(value);
    toast.success(`${label}已复制`);
  } catch {
    toast.error(`复制${label}失败`);
  }
};

const setTabItemRef = (panelId, element) => {
  if (element) tabItemRefs.set(panelId, element);
  else tabItemRefs.delete(panelId);
};

const setTabButtonRef = (panelId, element) => {
  if (element) tabButtonRefs.set(panelId, element);
  else tabButtonRefs.delete(panelId);
};

const scrollActiveIntoView = () => nextTick(() => {
  if (draggingId.value || tabResize) return;
  tabItemRefs.get(props.activePanelId)?.scrollIntoView({
    behavior: 'auto',
    block: 'nearest',
    inline: 'nearest'
  });
});

const activatePanel = (panelId) => {
  if (!panelId || panelId === props.activePanelId) return;
  emit('activate', panelId);
};

const closePanel = (panelId) => {
  if (!panelId) return;
  emit('close', panelId);
};

const focusRelativeTab = (panelId, offset) => {
  const currentIndex = props.panels.findIndex((panel) => panel.id === panelId);
  if (currentIndex < 0 || props.panels.length < 2) return;
  const targetIndex = (currentIndex + offset + props.panels.length) % props.panels.length;
  const target = props.panels[targetIndex];
  if (!target) return;
  emit('activate', target.id);
  nextTick(() => tabButtonRefs.get(target.id)?.focus());
};

const handleTabKeydown = (event, panelId) => {
  if (event.key === 'ArrowLeft') {
    event.preventDefault();
    focusRelativeTab(panelId, -1);
  } else if (event.key === 'ArrowRight') {
    event.preventDefault();
    focusRelativeTab(panelId, 1);
  } else if (event.key === 'Home') {
    event.preventDefault();
    const first = props.panels[0];
    if (first) {
      emit('activate', first.id);
      nextTick(() => tabButtonRefs.get(first.id)?.focus());
    }
  } else if (event.key === 'End') {
    event.preventDefault();
    const last = props.panels[props.panels.length - 1];
    if (last) {
      emit('activate', last.id);
      nextTick(() => tabButtonRefs.get(last.id)?.focus());
    }
  }
};

const handleWheel = (event) => {
  event.stopPropagation();
};

const getTabWidth = (panelId) => tabWidths.get(panelId) ?? DEFAULT_TAB_WIDTH;
const clampTabWidth = (width) => Math.max(MIN_TAB_WIDTH, Math.min(MAX_TAB_WIDTH, Math.round(width)));

function startTabResize(event, panelId) {
  if (event.button !== 0 || !event.isPrimary || tabResize) return;
  const item = tabItemRefs.get(panelId);
  if (!item) return;

  cancelDrag();
  const handle = event.currentTarget;
  const startWidth = item.offsetWidth;
  tabResize = { panelId, item, handle, pointerId: event.pointerId, startX: event.clientX, startWidth, width: startWidth };
  handle.setPointerCapture(event.pointerId);
  handle.classList.add('is-resizing');
  event.preventDefault();
}

function moveTabResize(event) {
  const gesture = tabResize;
  if (!gesture || event.pointerId !== gesture.pointerId || event.currentTarget !== gesture.handle) return;
  const width = clampTabWidth(gesture.startWidth + event.clientX - gesture.startX);
  if (width === gesture.width) return;

  gesture.width = width;
  gesture.item.style.setProperty('--terminal-tab-width', `${width}px`);
  gesture.handle.setAttribute('aria-valuenow', width);
}

function finishTabResize(event) {
  const gesture = tabResize;
  if (!gesture || event.pointerId !== gesture.pointerId || event.currentTarget !== gesture.handle) return;

  tabResize = null;
  gesture.handle.classList.remove('is-resizing');
  if (gesture.width !== gesture.startWidth) tabWidths.set(gesture.panelId, gesture.width);
  const width = getTabWidth(gesture.panelId);
  gesture.item.style.setProperty('--terminal-tab-width', `${width}px`);
  gesture.handle.setAttribute('aria-valuenow', width);
}

function handleTabResizeKeydown(event, panelId) {
  if (event.ctrlKey || event.altKey || event.metaKey || tabResize) return;
  const width = getTabWidth(panelId);
  const targets = {
    ArrowLeft: width - 8,
    ArrowRight: width + 8,
    Home: MIN_TAB_WIDTH,
    End: MAX_TAB_WIDTH
  };
  if (!Object.hasOwn(targets, event.key)) return;
  event.preventDefault();
  event.stopPropagation();
  tabWidths.set(panelId, clampTabWidth(targets[event.key]));
}

watch([() => props.activePanelId, panelIds], () => {
  cancelDrag();
  scrollActiveIntoView();
}, { flush: 'post' });

watch(panelIds, () => {
  const openIds = new Set(props.panels.map(({ id }) => id));
  if (tabResize && !openIds.has(tabResize.panelId)) tabResize = null;
  for (const id of tabWidths.keys()) {
    if (!openIds.has(id)) tabWidths.delete(id);
  }
});

onBeforeUpdate(() => {
  tabItemRefs.clear();
  tabButtonRefs.clear();
});

onMounted(() => {
  scrollActiveIntoView();
  if (typeof ResizeObserver === 'function' && tabListRef.value) {
    resizeObserver = new ResizeObserver(() => {
      cancelDrag();
      scrollActiveIntoView();
    });
    resizeObserver.observe(tabListRef.value);
  }
});

onBeforeUnmount(() => {
  tabResize = null;
  resizeObserver?.disconnect();
  resizeObserver = null;
});
</script>

<template>
  <div class="terminal-tab-bar" :class="{ 'is-reordering': draggingId }" @click.capture="captureClick">
    <div ref="tabListRef" class="terminal-tab-list" role="tablist" aria-label="终端会话"
      @wheel="handleWheel">
      <ContextMenu v-for="panel in panels" :key="panel.id">
        <ContextMenuTrigger as-child>
          <div :ref="(element) => setTabItemRef(panel.id, element)"
            class="terminal-tab-item" :class="{
              'is-current': panel.id === activePanelId,
              'is-dragging': panel.id === draggingId,
              'drop-before': dropTarget?.id === panel.id && dropTarget.placement === 'before',
              'drop-after': dropTarget?.id === panel.id && dropTarget.placement === 'after'
            }" :style="{ '--terminal-tab-width': `${getTabWidth(panel.id)}px` }"
            @pointerdown="startDrag($event, panel)" @lostpointercapture="cancelDrag"
            @click="activatePanel(panel.id)" @dragstart.prevent @contextmenu="cancelDrag">
            <TooltipHint :text="`${getDisplayName(panel)} · ${{ connected: '已连接', connecting: '连接中', error: '连接失败', disconnected: '已断开' }[panel.status] || panel.status}`"
              :disabled="!!draggingId" side="bottom">
              <button :ref="(element) => setTabButtonRef(panel.id, element)" type="button"
                class="terminal-tab-main" role="tab" :aria-selected="panel.id === activePanelId"
                :tabindex="panel.id === activePanelId ? 0 : -1"
                @keydown="handleTabKeydown($event, panel.id)">
                <span class="terminal-tab-status" :class="panel.status" aria-hidden="true" />
                <span class="terminal-tab-label">{{ getDisplayName(panel) }}</span>
              </button>
            </TooltipHint>
            <TooltipHint :text="`关闭 ${getDisplayName(panel)}`" :disabled="!!draggingId" side="bottom">
              <button type="button" class="terminal-tab-close" :aria-label="`关闭 ${getDisplayName(panel)}`"
                @mousedown.stop @click.stop="closePanel(panel.id)">
                <X :size="12" stroke-width="1.9" />
              </button>
            </TooltipHint>
            <button type="button" class="terminal-tab-resize" role="slider" aria-orientation="horizontal"
              :aria-label="`调整 ${getDisplayName(panel)} 标签宽度`"
              :aria-valuemin="MIN_TAB_WIDTH" :aria-valuemax="MAX_TAB_WIDTH" :aria-valuenow="getTabWidth(panel.id)"
              @pointerdown.stop="startTabResize($event, panel.id)" @pointermove="moveTabResize"
              @pointerup="finishTabResize" @pointercancel="finishTabResize" @lostpointercapture.stop="finishTabResize"
              @click.stop @keydown="handleTabResizeKeydown($event, panel.id)" />
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent>
          <ContextMenuItem :disabled="!panel.config" @select="emit('duplicate', panel.id)">
            复制会话
          </ContextMenuItem>
          <ContextMenuItem :disabled="!panel.config" @select="emit('reconnect', panel.id)">
            重新连接
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem @select="copyPanelValue(panel, 'name')">复制会话名称</ContextMenuItem>
          <ContextMenuItem :disabled="!getClipboardValues(panel).host"
            @select="copyPanelValue(panel, 'host')">复制主机地址</ContextMenuItem>
          <ContextMenuItem :disabled="!getClipboardValues(panel).username"
            @select="copyPanelValue(panel, 'username')">复制用户名</ContextMenuItem>
          <ContextMenuItem :disabled="!getClipboardValues(panel).connection"
            @select="copyPanelValue(panel, 'connection')">复制连接信息</ContextMenuItem>
          <ContextMenuItem :disabled="!getClipboardValues(panel).cwd"
            @select="copyPanelValue(panel, 'cwd')">复制当前目录</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem variant="destructive" @select="closePanel(panel.id)">关闭会话</ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
    </div>
    <Teleport to="body">
      <div v-if="ghost" ref="ghostRef" class="terminal-tab-ghost" :style="{ width: `${ghost.width}px` }" aria-hidden="true">
        <span class="terminal-tab-status" :class="ghost.panel.status" />
        <span class="terminal-tab-label">{{ getDisplayName(ghost.panel) }}</span>
        <X :size="13" class="terminal-tab-ghost-close" />
      </div>
    </Teleport>
  </div>
</template>

<style scoped>
.terminal-tab-bar {
  position: relative;
  z-index: 19;
  display: flex;
  flex: 0 0 auto;
  min-width: 0;
  min-height: 32px;
  align-items: stretch;
  background: color-mix(in srgb, var(--app-tab-bg-inactive) 48%, transparent);
}

.terminal-tab-list {
  display: flex;
  flex-wrap: wrap;
  flex: 1 1 auto;
  min-width: 0;
  max-height: 100px;
  align-content: flex-start;
  overflow-x: hidden;
  overflow-y: auto;
  overscroll-behavior-y: contain;
  scrollbar-color: var(--app-border-shadow) transparent;
  scrollbar-width: thin;
}

.terminal-tab-list::-webkit-scrollbar {
  width: 5px;
}

.terminal-tab-list::-webkit-scrollbar-thumb {
  border-radius: 999px;
  background: var(--app-border-shadow);
}

.terminal-tab-item {
  display: inline-flex;
  position: relative;
  flex: 0 0 auto;
  width: min(var(--terminal-tab-width), 100%);
  min-width: 0;
  height: 32px;
  align-items: center;
  overflow: hidden;
  user-select: none;
  touch-action: none;
  color: var(--app-text-muted);
  background: transparent;
  transition: color var(--app-motion-control), background var(--app-motion-control);
}

.terminal-tab-item::after {
  position: absolute;
  z-index: 2;
  inset: auto 0 0;
  height: 2px;
  content: '';
  background: hsl(var(--primary));
  opacity: 0;
  pointer-events: none;
  transition: opacity var(--app-motion-control);
}

.terminal-tab-item:hover {
  color: var(--app-text);
  background: color-mix(in srgb, var(--app-tab-bg-active) 54%, transparent);
}

.terminal-tab-item.is-current {
  color: var(--app-text);
  background: var(--app-tab-bg-active);
}

.terminal-tab-item[data-state='open'] {
  color: var(--app-text);
  background: color-mix(in srgb, var(--app-tab-bg-active) 85%, hsl(var(--primary)));
}

.terminal-tab-item:active:not(:has(.terminal-tab-resize:active)) {
  color: var(--app-text);
  background: var(--app-btn-pressed);
  transition-duration: 60ms;
}

.terminal-tab-item.is-current::after,
.terminal-tab-item:has(.terminal-tab-main:focus-visible)::after {
  opacity: 1;
}

.terminal-tab-main {
  display: inline-flex;
  flex: 1 1 auto;
  min-width: 0;
  height: 100%;
  align-items: center;
  gap: 7px;
  padding: 0 5px 0 11px;
  cursor: default;
  border: 0;
  outline: none;
  color: inherit;
  background: transparent;
  text-align: left;
}

.terminal-tab-status {
  width: 5px;
  height: 5px;
  flex: 0 0 auto;
  border-radius: 999px;
  background: var(--app-connection-offline);
}

.terminal-tab-status.connected {
  background: var(--app-connection-online);
}

.terminal-tab-status.connecting {
  background: var(--app-status-info);
}

.terminal-tab-status.error {
  background: var(--app-status-error);
}

.terminal-tab-label {
  min-width: 0;
  overflow: hidden;
  font-family: var(--app-font-family);
  font-size: 12px;
  font-weight: 500;
  line-height: var(--app-line-height-ui);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.terminal-tab-close {
  cursor: default;
  display: inline-flex;
  width: 24px;
  height: 24px;
  flex: 0 0 24px;
  align-items: center;
  justify-content: center;
  margin-right: 10px;
  padding: 0;
  border: 0;
  border-radius: 6px;
  outline: none;
  color: var(--app-terminal-close-color);
  background: transparent;
  opacity: 0;
  transition: color var(--app-motion-control), background var(--app-motion-control), opacity var(--app-motion-control);
}

.terminal-tab-item:hover .terminal-tab-close,
.terminal-tab-item.is-current .terminal-tab-close,
.terminal-tab-item[data-state='open'] .terminal-tab-close,
.terminal-tab-item:focus-within .terminal-tab-close,
.terminal-tab-close:focus-visible {
  opacity: .72;
}

.terminal-tab-close:hover,
.terminal-tab-close:focus-visible {
  color: var(--app-terminal-close-hover-color);
  background: var(--app-terminal-close-hover-bg);
  opacity: 1;
}

.terminal-tab-close:focus-visible {
  box-shadow: var(--app-focus-shadow);
}

.terminal-tab-close:active {
  color: var(--app-terminal-close-hover-color);
  background: var(--app-terminal-close-hover-bg);
  opacity: 1;
}

.terminal-tab-resize {
  position: absolute;
  z-index: 1;
  inset: 0 0 0 auto;
  width: 10px;
  padding: 0;
  border: 0;
  background: transparent;
  cursor: ew-resize;
  touch-action: none;
}

.terminal-tab-resize::before {
  position: absolute;
  inset: 8px 0;
  left: auto;
  width: 1px;
  background: var(--app-border-shadow);
  content: '';
}

.terminal-tab-resize:is(:hover, :focus-visible, .is-resizing)::before {
  width: 2px;
  background: hsl(var(--primary));
}

.terminal-tab-item.is-dragging {
  opacity: .35;
}

.terminal-tab-item::before {
  position: absolute;
  z-index: 3;
  top: 4px;
  bottom: 4px;
  width: 2px;
  border-radius: 2px;
  background: hsl(var(--primary));
  pointer-events: none;
}

.terminal-tab-item.drop-before::before { left: 0; content: ''; }
.terminal-tab-item.drop-after::before { right: 0; content: ''; }
.is-reordering, .is-reordering :deep(*) { cursor: default; }

.terminal-tab-ghost {
  position: fixed;
  top: 0;
  left: 0;
  z-index: 10000;
  display: flex;
  height: 32px;
  align-items: center;
  gap: 7px;
  padding: 0 8px 0 11px;
  box-sizing: border-box;
  border: 1px solid var(--app-focus-border);
  border-radius: 6px;
  color: var(--app-text);
  background: var(--app-tab-bg-active);
  box-shadow: 0 6px 18px rgb(0 0 0 / .2);
  pointer-events: none;
  will-change: transform;
  transform: translate3d(-10000px, -10000px, 0);
}
.terminal-tab-ghost-close { margin-left: auto; flex-shrink: 0; opacity: .65; }

@media (prefers-reduced-motion: reduce) {
  .terminal-tab-item, .terminal-tab-item::after, .terminal-tab-close { transition: none; }
}

@media (hover: none) {
  .terminal-tab-close { opacity: .72; }
}
</style>
