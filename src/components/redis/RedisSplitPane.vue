<script setup>
import { useElementSize, useLocalStorage } from '@vueuse/core';
import { computed, ref } from 'vue';

defineProps({ view: { type: String, required: true } });

const minKeysWidth = 190;
const minDetailWidth = 300;
const dividerWidth = 8;
const container = ref(null);
const { width } = useElementSize(container);
const savedWidth = useLocalStorage('duskterm-redis-key-pane-width', 0);
const dragWidth = ref(null);
let drag = null;

const maxKeysWidth = computed(() => {
  if (!width.value) return 290;
  return Math.max(minKeysWidth, Math.min(Math.floor(width.value * 0.6), Math.floor(width.value) - minDetailWidth - dividerWidth));
});
const defaultWidth = computed(() => width.value ? Math.min(290, Math.round(width.value * 0.31)) : 250);
const keysWidth = computed(() => Math.max(minKeysWidth, Math.min(maxKeysWidth.value,
  dragWidth.value ?? (Number.isFinite(savedWidth.value) && savedWidth.value > 0 ? savedWidth.value : defaultWidth.value))));

function startResize(event) {
  if (event.button !== 0 || drag) return;
  event.preventDefault();
  const handle = event.currentTarget;
  handle.focus();
  handle.setPointerCapture(event.pointerId);
  drag = { id: event.pointerId, x: event.clientX, width: keysWidth.value };
  dragWidth.value = drag.width;
}

function resize(event) {
  if (drag?.id !== event.pointerId) return;
  dragWidth.value = drag.width + event.clientX - drag.x;
}

function finishResize(event) {
  if (drag?.id !== event.pointerId) return;
  if (event.type === 'pointerup') {
    resize(event);
    if (keysWidth.value !== drag.width) savedWidth.value = keysWidth.value;
  }
  drag = null;
  dragWidth.value = null;
}

function resizeByKey(event) {
  if (drag || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  const targets = {
    ArrowLeft: keysWidth.value - 16,
    ArrowRight: keysWidth.value + 16,
    Home: minKeysWidth,
    End: maxKeysWidth.value,
  };
  if (!Object.hasOwn(targets, event.key)) return;
  event.preventDefault();
  savedWidth.value = Math.max(minKeysWidth, Math.min(maxKeysWidth.value, targets[event.key]));
}
</script>

<template>
  <div ref="container" class="redis-split-pane grid h-full" :data-view="view"
    :style="{ '--redis-keys-width': keysWidth + 'px', '--redis-divider-width': dividerWidth + 'px' }">
    <div class="redis-split-keys min-h-0 min-w-0"><slot name="keys" /></div>
    <div class="redis-split-divider" :class="{ 'is-resizing': dragWidth !== null }"
      role="separator" tabindex="0" aria-label="调整 Redis 键列表宽度" aria-orientation="vertical"
      :aria-valuemin="minKeysWidth" :aria-valuemax="maxKeysWidth" :aria-valuenow="keysWidth"
      @pointerdown="startResize" @pointermove="resize" @pointerup="finishResize"
      @pointercancel="finishResize" @lostpointercapture="finishResize" @keydown="resizeByKey" />
    <div class="redis-split-detail min-h-0 min-w-0"><slot /></div>
  </div>
</template>

<style scoped>
.redis-split-pane { grid-template-columns: var(--redis-keys-width) var(--redis-divider-width) minmax(0, 1fr); }
.redis-split-divider {
  position: relative;
  cursor: col-resize;
  touch-action: none;
  user-select: none;
}
.redis-split-divider::after {
  position: absolute;
  inset: 0 auto 0 50%;
  width: 1px;
  background: hsl(var(--border));
  content: '';
}
.redis-split-divider:is(:hover, :focus-visible, .is-resizing)::after {
  width: 3px;
  background: var(--app-focus-border);
  translate: -1px 0;
}
@container (max-width: 540px) {
  .redis-split-pane { grid-template-columns: minmax(0, 1fr); }
  .redis-split-divider,
  .redis-split-pane[data-view="keys"] .redis-split-detail,
  .redis-split-pane[data-view="detail"] .redis-split-keys { display: none; }
}
</style>
