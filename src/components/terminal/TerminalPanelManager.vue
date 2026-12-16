<script setup>
import { X } from '@lucide/vue';
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { computeSplitLayout, getSplitLeafStyle } from '@/utils/splitTree';
import { TooltipHint } from '@/components/ui/tooltip';
import {
  loadTerminalThemeSettings,
  resolveTerminalSessionPresentation,
  TERMINAL_SESSION_PRESENTATIONS
} from '@/utils/terminalTheme';
import TunnelQuickActions from '@/components/tunnel/TunnelQuickActions.vue';
import Terminal from './Terminal.vue';
import TerminalTabBar from './TerminalTabBar.vue';
const RedisPanel = defineAsyncComponent(() => import('@/components/redis/RedisPanel.vue'));

const props = defineProps({
  panels: { type: Array, required: true },
  activePanelId: { type: String, default: null },
  splitTrees: { type: Object, required: true },
  focusedLeaf: { type: Object, required: true },
  resolveTree: { type: Function, required: true },
  onSplitDrag: { type: Function, required: true },
  onSetFocused: { type: Function, required: true }
});

const emit = defineEmits(['activate', 'close-panel', 'duplicate-panel', 'reconnect-panel', 'move-panel']);

const closeActivePanel = () => {
  if (props.activePanelId) emit('close-panel', props.activePanelId);
};

const rootRef = ref(null);
const hasPanels = computed(() => props.panels.length > 0);
const activePanel = computed(() => props.panels.find((panel) => panel.id === props.activePanelId) || null);
const terminalSettings = ref(loadTerminalThemeSettings());
const isClassicTabs = computed(
  () => terminalSettings.value.sessionPresentation === TERMINAL_SESSION_PRESENTATIONS.CLASSIC_TABS
);
const activeSavedSessionId = computed(() => {
  const config = activePanel.value?.config;
  const protocol = String(config?.protocol || 'ssh').trim().toLowerCase();
  if (protocol !== 'ssh') return '';
  return String(config?.id || '').trim();
});

const scrollIndex = ref(0);
const isTransitioning = ref(false);

const focusPanelTerminal = (panelId) => {
  if (!panelId || activePanel.value?.kind === 'redis') return;
  nextTick(() => {
    requestAnimationFrame(() => {
      if (props.activePanelId !== panelId) return;
      const sessionId = props.focusedLeaf?.[panelId] || panelId;
      window.dispatchEvent(new CustomEvent('terminal:focus', { detail: { sessionId } }));
    });
  });
};

const syncIndexFromActive = () => {
  const idx = props.panels.findIndex((panel) => panel.id === props.activePanelId);
  if (idx >= 0 && idx !== scrollIndex.value) {
    isTransitioning.value = true;
    scrollIndex.value = idx;
  }
  focusPanelTerminal(props.activePanelId);
};

const scrollTo = (index) => {
  const count = props.panels.length;
  if (count === 0 || index < 0 || index >= count) return;
  if (index === scrollIndex.value) return;

  scrollIndex.value = index;
  isTransitioning.value = true;
  const target = props.panels[index];
  if (target && target.id !== props.activePanelId) {
    emit('activate', target.id);
  }
};

const scrollNext = () => {
  const count = props.panels.length;
  if (count <= 1) return;
  scrollTo((scrollIndex.value + 1) % count);
};

const scrollPrev = () => {
  const count = props.panels.length;
  if (count <= 1) return;
  scrollTo((scrollIndex.value - 1 + count) % count);
};

const handleScrollTo = (event) => {
  const idx = event?.detail?.index;
  if (typeof idx === 'number') scrollTo(idx);
};

const isWithinRoot = (target) => rootRef.value?.contains(target);

const handleKeyDown = (event) => {
  if (event.isComposing) return;
  if (!isWithinRoot(event.target)) return;
  if (activePanel.value?.kind === 'redis' && event.target.matches?.('input, textarea, [contenteditable]')) return;

  if (event.ctrlKey && !event.shiftKey && !event.altKey) {
    if (event.key === 'ArrowLeft') {
      event.preventDefault();
      scrollPrev();
      return;
    }
    if (event.key === 'ArrowRight') {
      event.preventDefault();
      scrollNext();
      return;
    }
  }

  if (event.ctrlKey && !event.shiftKey && !event.altKey) {
    const num = parseInt(event.key, 10);
    if (num >= 1 && num <= 9) {
      event.preventDefault();
      scrollTo(num - 1);
    }
  }
};

const handleWheel = (event) => {
  if (!isWithinRoot(event.target)) return;
  if (event.shiftKey && (Math.abs(event.deltaX) > 5 || Math.abs(event.deltaY) > 5)) {
    event.preventDefault();
    if (event.deltaX > 0 || event.deltaY > 0) scrollNext();
    else scrollPrev();
  }
};

const onTransitionEnd = (event) => {
  if (event.target !== event.currentTarget || event.propertyName !== 'transform') return;
  isTransitioning.value = false;
};

let displayScaleQuery;
const watchDisplayScale = () => {
  displayScaleQuery = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
  displayScaleQuery.addEventListener('change', handleDisplayScaleChange, { once: true });
};
const handleDisplayScaleChange = () => {
  watchDisplayScale();
  window.dispatchEvent(new CustomEvent('terminal-layout-resize', { detail: { force: true } }));
};

const handleTerminalSettingsChanged = (event) => {
  const settings = event?.detail?.settings || loadTerminalThemeSettings();
  terminalSettings.value = {
    ...settings,
    sessionPresentation: resolveTerminalSessionPresentation(settings.sessionPresentation)
  };
};

watch([() => props.activePanelId, () => props.panels.map((panel) => panel.id).join('|')], () => {
  syncIndexFromActive();
});

watch(isClassicTabs, () => {
  isTransitioning.value = false;
  nextTick(() => {
    window.dispatchEvent(new CustomEvent('terminal-layout-resize'));
  });
});

onMounted(() => {
  syncIndexFromActive();
  watchDisplayScale();
  window.addEventListener('terminal-scroll-to', handleScrollTo);
  window.addEventListener('keydown', handleKeyDown);
  window.addEventListener('wheel', handleWheel, { passive: false });
  window.addEventListener('terminal-theme-changed', handleTerminalSettingsChanged);
});

onUnmounted(() => {
  displayScaleQuery?.removeEventListener('change', handleDisplayScaleChange);
  window.removeEventListener('terminal-scroll-to', handleScrollTo);
  window.removeEventListener('keydown', handleKeyDown);
  window.removeEventListener('wheel', handleWheel);
  window.removeEventListener('terminal-theme-changed', handleTerminalSettingsChanged);
});

const panelLayouts = computed(() => props.panels.map((panel) => {
  if (panel.kind === 'redis') return { panel };
  const tree = props.splitTrees[panel.id] || props.resolveTree(panel.id);
  const layout = computeSplitLayout(tree);
  return {
    panel,
    leaves: layout.leaves,
    dividers: layout.dividers
  };
}));
const leafStyle = getSplitLeafStyle;
const dividerStyle = (divider) => divider.direction === 'vertical'
  ? { left: `${divider.x}%`, top: `${divider.y}%`, height: `${divider.height}%` }
  : { left: `${divider.x}%`, top: `${divider.y}%`, width: `${divider.width}%` };
const panelStripStyle = computed(() => isClassicTabs.value
  ? undefined
  : { transform: `translateX(-${scrollIndex.value * 100}%)` });
</script>

<template>
  <div ref="rootRef" class="terminal-panel-manager" :class="{ 'is-classic-tabs': isClassicTabs }">
    <TerminalTabBar v-if="hasPanels && isClassicTabs" :panels="panels" :active-panel-id="activePanelId"
      @activate="emit('activate', $event)" @close="emit('close-panel', $event)"
      @move="(...args) => emit('move-panel', ...args)"
      @duplicate="emit('duplicate-panel', $event)" @reconnect="emit('reconnect-panel', $event)" />
    <TunnelQuickActions v-if="hasPanels && activeSavedSessionId && !isClassicTabs"
      :session-id="activeSavedSessionId" />
    <TooltipHint v-if="hasPanels && activePanelId && !isClassicTabs" text="关闭当前会话（Ctrl+Shift+W）" side="bottom">
      <button type="button" class="terminal-session-close" aria-label="关闭当前会话"
        @mousedown.stop @click.stop="closeActivePanel">
        <X :size="15" stroke-width="1.9" />
      </button>
    </TooltipHint>
    <div v-if="hasPanels" class="panel-scroll-track">
      <TunnelQuickActions v-if="isClassicTabs && activeSavedSessionId" :session-id="activeSavedSessionId" />
      <div class="panel-scroll-strip" :style="panelStripStyle"
        :class="{ transitioning: isTransitioning && !isClassicTabs, 'is-stacked': isClassicTabs }"
        @transitionend="onTransitionEnd">
        <div v-for="entry in panelLayouts" :key="entry.panel.id" class="scroll-pane" :data-panel-id="entry.panel.id"
          :class="{ 'is-active': entry.panel.id === activePanelId }">
          <RedisPanel v-if="entry.panel.kind === 'redis'" :session="entry.panel" :active="entry.panel.id === activePanelId"
            :inert="entry.panel.id !== activePanelId" />
          <template v-else>
          <div v-for="leaf in entry.leaves" :key="leaf.sessionId" class="split-leaf" :data-session-id="leaf.sessionId"
            :class="{ 'split-focused': entry.leaves.length > 1 && focusedLeaf[entry.panel.id] === leaf.sessionId }"
            :style="leafStyle(leaf)"
            @mousedown="onSetFocused(entry.panel.id, leaf.sessionId)">
            <Terminal :session-id="leaf.sessionId" :active="entry.panel.id === activePanelId"
              :focused="entry.panel.id === activePanelId && leaf.sessionId === (focusedLeaf[entry.panel.id] || entry.panel.id)" />
          </div>
          <div v-for="(divider, index) in entry.dividers" :key="index" class="split-divider"
            :class="divider.direction === 'vertical' ? 'divider-vertical' : 'divider-horizontal'"
            :style="dividerStyle(divider)" @mousedown="onSplitDrag($event, divider.node, divider.bounds)" />
          </template>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.terminal-panel-manager {
  position: relative;
  height: 100%;
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  box-sizing: border-box;
  border-radius: var(--niri-radius-lg, 14px);
  background: var(--workspace-surface-bg, var(--app-panel-bg));
}

.terminal-session-close {
  position: absolute;
  z-index: 20;
  top: 8px;
  right: 22px;
  display: inline-flex;
  width: 26px;
  height: 26px;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 7px;
  color: var(--app-terminal-close-color);
  background: transparent;
  box-shadow: none;
  opacity: .82;
  transition: color var(--app-motion-control), background var(--app-motion-control), opacity var(--app-motion-control);
}

.terminal-session-close:hover,
.terminal-session-close:focus-visible {
  color: var(--app-terminal-close-hover-color);
  background: var(--app-terminal-close-hover-bg);
  opacity: 1;
}

.terminal-session-close:focus-visible {
  outline: none;
  box-shadow: var(--app-focus-shadow);
}

.panel-scroll-track {
  flex: 1;
  min-height: 0;
  overflow: hidden;
  position: relative;
  background: transparent;
}

.panel-scroll-strip {
  display: flex;
  height: 100%;
  will-change: auto;
}

.panel-scroll-strip.transitioning {
  will-change: transform;
  transition: transform 150ms cubic-bezier(0.4, 0, 0.2, 1);
}

.panel-scroll-strip.is-stacked {
  position: relative;
  display: block;
  width: 100%;
  will-change: auto;
  transform: none;
}

.panel-scroll-strip.is-stacked .scroll-pane {
  position: absolute;
  inset: 0;
  visibility: hidden;
  pointer-events: none;
}

.panel-scroll-strip.is-stacked .scroll-pane.is-active {
  visibility: visible;
  pointer-events: auto;
}

.scroll-pane {
  flex: 0 0 100%;
  min-width: 0;
  min-height: 0;
  height: 100%;
  position: relative;
  overflow: hidden;
  background: transparent;
}

.panel-empty {
  display: flex;
  align-items: center;
  justify-content: center;
  width: 100%;
  color: var(--app-text-muted);
}

.split-leaf {
  contain: layout style;
  position: absolute;
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  padding: 0;
  box-sizing: border-box;
  overflow: hidden;
  background: transparent;
  border-radius: 0;
  transition: box-shadow 120ms ease;
}

.split-divider {
  position: absolute;
}

.split-divider::before,
.split-divider::after {
  content: '';
  position: absolute;
  pointer-events: none;
}

.split-divider::before {
  z-index: 10;
  background: var(--workspace-split-gap-bg, var(--app-workspace-bg));
}

.split-divider::after {
  z-index: 11;
  background: var(--app-panel-border);
}

.split-divider:is(:hover, .is-dragging)::after { background: var(--app-focus-border); }

.divider-vertical {
  width: 8px;
  margin-left: -4px;
  cursor: col-resize;
}

.divider-vertical::before { inset: 0 2px; }
.divider-vertical::after { inset: 0 auto 0 4px; width: 1px; }

.divider-horizontal {
  height: 8px;
  margin-top: -4px;
  cursor: row-resize;
}

.divider-horizontal::before { inset: 2px 0; }
.divider-horizontal::after { inset: 4px 0 auto; height: 1px; }

.split-focused::after {
  content: '';
  position: absolute;
  z-index: 2;
  top: 4px;
  left: calc(50% - 12px);
  width: 24px;
  height: 2px;
  border-radius: 999px;
  background: var(--color-primary);
  pointer-events: none;
}

.terminal-panel-manager.is-classic-tabs .panel-scroll-track :deep(.tunnel-quick-actions) {
  top: 8px;
  right: 22px;
}

@media (prefers-reduced-motion: reduce) {
  .panel-scroll-strip.transitioning {
    transition-duration: 1ms;
  }

}
</style>
