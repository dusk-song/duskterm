<script setup>
import { computed } from 'vue';
import { redisTypeByName } from './redisTypes';

const props = defineProps({
  kind: { type: String, required: true },
  compact: Boolean,
});
const type = computed(() => redisTypeByName.get(props.kind));
</script>

<template>
  <span class="redis-type-badge" :class="{ 'is-compact': compact }" :data-kind="kind"
    :aria-hidden="compact ? 'true' : undefined">{{ compact ? type?.glyph ?? '?' : type?.label ?? kind }}</span>
</template>

<style scoped>
.redis-type-badge {
  --type-color: var(--app-text-muted, currentColor);
  display: inline-flex;
  flex-shrink: 0;
  align-items: center;
  justify-content: center;
  padding: 0 0.45em;
  border-radius: 5px;
  background: color-mix(in srgb, var(--type-color) 16%, transparent);
  color: color-mix(in srgb, var(--type-color) 78%, hsl(var(--foreground)));
  font: 600 var(--redis-body-size, 14px)/1.5 var(--font-mono, monospace);
}
.redis-type-badge.is-compact { width: 1.3rem; height: 1.3rem; padding: 0; font-size: 11px; }
.redis-type-badge[data-kind="string"] { --type-color: var(--app-toast-info); }
.redis-type-badge[data-kind="hash"] { --type-color: var(--app-risk-warning); }
.redis-type-badge[data-kind="list"] { --type-color: var(--app-toast-success); }
.redis-type-badge[data-kind="set"] { --type-color: #7860b4; }
.redis-type-badge[data-kind="zset"] { --type-color: #a34f78; }
.redis-type-badge[data-kind="stream"] { --type-color: #0f766e; }
.redis-type-badge[data-kind="json"] { --type-color: #3f6212; }
.redis-type-badge[data-kind="bitmap"] { --type-color: #475569; }
.redis-type-badge[data-kind="timeseries"] { --type-color: #a21caf; }
.redis-type-badge[data-kind="vectorset"] { --type-color: #4338ca; }
.redis-type-badge[data-kind="geo"] { --type-color: #9a3412; }
.redis-type-badge[data-kind="hyperloglog"] { --type-color: #0e7490; }
:global(.dark) .redis-type-badge[data-kind="set"] { --type-color: #bb9cf7; }
:global(.dark) .redis-type-badge[data-kind="zset"] { --type-color: #e99ec0; }
:global(.dark) .redis-type-badge[data-kind="stream"] { --type-color: #5eead4; }
:global(.dark) .redis-type-badge[data-kind="json"] { --type-color: #bef264; }
:global(.dark) .redis-type-badge[data-kind="bitmap"] { --type-color: #cbd5e1; }
:global(.dark) .redis-type-badge[data-kind="timeseries"] { --type-color: #f0abfc; }
:global(.dark) .redis-type-badge[data-kind="vectorset"] { --type-color: #a5b4fc; }
:global(.dark) .redis-type-badge[data-kind="geo"] { --type-color: #fdba74; }
:global(.dark) .redis-type-badge[data-kind="hyperloglog"] { --type-color: #67e8f9; }
</style>
