<script setup>
import { computed, ref, watch } from 'vue';
import { Copy } from '@lucide/vue';
import { Button } from '@/components/ui/button';
import { TooltipHint } from '@/components/ui/tooltip';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import { toast } from '@/composables/useToast';
import { invokeCommand } from '@/utils/ipc';
import { complete } from './redisBytes';
import { modes, previewRedisValue } from './redisValuePreview';

const props = defineProps({
  value: { type: Object, required: true },
  label: { type: String, default: '值' },
  hideSize: Boolean,
  fill: Boolean,
});
const mode = defineModel({ type: String, default: 'auto' });
const content = ref('');
const label = ref('');
const warning = ref(false);
const hexMode = ref(false);
const jsonMode = ref(false);
const previewRef = ref(null);
const pending = ref(false);
const truncated = computed(() => !complete(props.value));
let current = 0;

const jsonParts = computed(() => {
  const text = content.value;
  if (!jsonMode.value || text.length > 8192) return null;
  const parts = [];
  let offset = 0;
  for (const match of text.matchAll(/("(?:\\.|[^"\\])*")(\s*:)?|-?\d+(?:\.\d+)?(?:e[+-]?\d+)?|\b(?:true|false|null)\b/gi)) {
    if (parts.length >= 512) return null;
    if (match.index > offset) parts.push({ text: text.slice(offset, match.index) });
    parts.push({ text: match[0], tone: match[1] ? (match[2] === undefined ? 'string' : 'key') : 'literal' });
    offset = match.index + match[0].length;
  }
  if (offset < text.length) parts.push({ text: text.slice(offset) });
  return parts;
});

watch([() => props.value, mode], async ([value, format], [previousValue, previousFormat], onCleanup) => {
  const revision = ++current;
  onCleanup(() => { current += 1; });
  pending.value = true;
  // 异步解压或解析时不可继续展示上一成员的内容。
  content.value = '';
  const result = await previewRedisValue(value, format, data => invokeCommand('redis_preview_msgpack', { data }));
  if (revision !== current) return;
  content.value = result.text;
  label.value = result.label;
  warning.value = result.warning;
  hexMode.value = result.hex;
  jsonMode.value = result.json;
  pending.value = false;
  if (result.warning && previousValue === value && previousFormat !== format) toast.warning(result.label);
}, { immediate: true });

async function copyPreview() {
  try {
    await navigator.clipboard.writeText(content.value);
    toast.success('已复制 Redis ' + props.label);
  } catch {
    const selection = window.getSelection();
    if (!previewRef.value || !selection) {
      toast.error('无法访问剪贴板');
      return;
    }
    const range = document.createRange();
    range.selectNodeContents(previewRef.value);
    selection.removeAllRanges();
    selection.addRange(range);
    toast.warning('无法访问剪贴板，已选中值内容，可手动复制');
  }
}
</script>

<template>
  <section class="min-w-0 gap-2" :class="fill ? 'flex min-h-0 flex-1 flex-col' : 'grid'">
    <div class="flex shrink-0 flex-wrap items-center gap-2 text-muted-foreground">
      <span class="mr-auto font-semibold text-foreground">{{ props.label }}</span>
      <span v-if="mode === 'auto' && !pending && !warning && !truncated" class="font-mono text-xs">{{ label }}</span>
      <span v-if="!hideSize" class="text-xs">{{ value.length }} B</span>
      <SettingsSelect item-class="text-sm" v-model="mode" aria-label="查看方式" class="!w-32" :options="modes" />
      <TooltipHint :text="'复制' + props.label">
        <Button variant="ghost" size="icon-lg" class="[&_svg:not([class*=size-])]:size-4"
          :aria-label="'复制' + props.label" :disabled="pending" @click="copyPreview"><Copy /></Button>
      </TooltipHint>
      <slot name="actions" />
    </div>
    <pre ref="previewRef" class="min-w-0 overflow-auto rounded-lg border border-border bg-[var(--app-input-bg)] p-3 font-mono leading-relaxed"
      :class="[fill ? 'min-h-0 flex-1' : 'min-h-32 max-h-[46vh]', hexMode ? 'whitespace-pre' : 'whitespace-pre-wrap break-all']"><template v-if="jsonParts"><template v-for="(part, i) in jsonParts" :key="i"><span v-if="part.tone" :data-tone="part.tone">{{ part.text }}</span><template v-else>{{ part.text }}</template></template></template><template v-else>{{ pending ? '' : content || '（空值）' }}</template></pre>
    <p v-if="pending || warning || truncated || hexMode && mode !== 'auto' && mode !== 'hex'" role="status" class="shrink-0 text-xs" :class="warning ? 'text-destructive' : 'text-muted-foreground'">{{ pending ? '解析中…' : label }}</p>
  </section>
</template>

<style scoped>
[data-tone="key"] { color: var(--app-risk-warning); }
[data-tone="string"] { color: var(--app-toast-success); }
[data-tone="literal"] { color: var(--app-toast-info); }
</style>
