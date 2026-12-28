<script setup>
import { computed, shallowRef } from 'vue';
import { ChevronDown, ChevronRight } from '@lucide/vue';
import { Button } from '@/components/ui/button';

const props = defineProps({ source: { type: String, required: true } });
const expanded = shallowRef(new Set(['']));
const numeric = Symbol('number');
const document = computed(() => {
  try {
    return JSON.parse(props.source, (_key, value, context) => {
      if (typeof value !== 'number') return value;
      // 旧版 WebView 不提供原始数字文本，退回源文档以免显示舍入后的 ID。
      if (!context?.source) throw new RangeError('缺少原始数字文本');
      return { [numeric]: context.source };
    });
  } catch (cause) {
    if (!(cause instanceof RangeError)) throw cause;
    return undefined;
  }
});
const rows = computed(() => {
  const result = [];
  function visit(value, name, path, depth) {
    if (result.length === 500) return;
    const branch = value !== null && typeof value === 'object' && !(numeric in value);
    const open = branch && expanded.value.has(path);
    const summary = branch ? (Array.isArray(value) ? '[' + value.length + ']' : '{' + Object.keys(value).length + '}')
      : value?.[numeric] ?? JSON.stringify(value);
    result.push({ name, path, depth, branch, open, summary });
    if (open && depth < 64) {
      for (const [key, child] of Object.entries(value)) {
        visit(child, key, path + '/' + key.replaceAll('~', '~0').replaceAll('/', '~1'), depth + 1);
        if (result.length === 500) break;
      }
    }
  }
  visit(document.value, '', '', 0);
  return result;
});

function toggle(path) {
  const next = new Set(expanded.value);
  if (!next.delete(path)) next.add(path);
  expanded.value = next;
}
</script>

<template>
  <pre v-if="document === undefined" class="whitespace-pre-wrap break-all font-mono text-xs">{{ source }}</pre>
  <div v-else class="grid overflow-auto rounded-md border border-border p-1 font-mono text-xs" aria-label="JSON 树">
    <div v-for="row in rows" :key="row.path" class="flex min-h-7 items-start gap-1"
      :style="{ paddingInlineStart: Math.min(row.depth * 12, 240) + 'px' }">
      <Button v-if="row.branch" variant="ghost" size="icon" class="size-6 shrink-0"
        :aria-label="row.name || '根节点'" :aria-expanded="row.open" @click="toggle(row.path)">
        <ChevronDown v-if="row.open" /><ChevronRight v-else />
      </Button>
      <span v-else class="size-6 shrink-0" aria-hidden="true" />
      <span v-if="row.name" class="break-all py-1 text-muted-foreground">{{ row.name }}</span>
      <span class="break-all py-1">{{ row.summary }}</span>
    </div>
    <p v-if="rows.length === 500" class="px-2 text-muted-foreground">已达到树形展示上限，可查询更具体的路径。</p>
  </div>
</template>
