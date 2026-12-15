<script setup>
import { Copy } from '@lucide/vue';
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import Input from '@/components/ui/input/Input.vue';
import Textarea from '@/components/ui/textarea/Textarea.vue';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { TooltipHint } from '@/components/ui/tooltip';
import { copyToolboxText } from './copyText';

const props = defineProps({ active: Boolean });
const modes = [ ['match', '匹配'], ['replace', '替换'] ];
const flags = [ ['g', '全局匹配'], ['i', '忽略大小写'], ['m', '多行'], ['s', '点号匹配换行'], ['u', 'Unicode'], ['y', '粘连匹配'] ];
const selectedFlags = ref(new Set(['g']));
const mode = ref('match');
const pattern = ref('');
const text = ref('');
const replacement = ref('');
const sourceEditor = ref(null);
const result = ref(null);
const pending = ref(false);
let debounceTimer;
let runTimer;
let worker;

const summary = computed(() => {
  if (pending.value) return '处理中…';
  if (!result.value || result.value.error) return mode.value === 'match' ? '匹配结果' : '替换预览';
  if (mode.value === 'replace') return '替换预览';
  const count = result.value.rows.length;
  return count ? `匹配 ${count}${result.value.truncated ? '+' : ''} 处` : '没有匹配结果';
});
const copyValue = computed(() => mode.value === 'replace' ? result.value?.replacement : result.value?.rows?.map(row => row.text).join('\n'));

function toggleFlag(flag) {
  const next = new Set(selectedFlags.value);
  if (!next.delete(flag)) next.add(flag);
  selectedFlags.value = next;
}

function stop() {
  clearTimeout(debounceTimer);
  clearTimeout(runTimer);
  worker?.terminate();
  worker = null;
}

function run() {
  try {
    const instance = new Worker(new URL('./regexWorker.js', import.meta.url), { type: 'module' });
    worker = instance;
    const finish = (value) => {
      if (worker !== instance) return;
      stop();
      pending.value = false;
      result.value = value;
    };
    runTimer = setTimeout(() => finish({ error: '正则运行超时，已停止' }), 1500);
    instance.onmessage = ({ data }) => finish(data);
    instance.onerror = () => finish({ error: '正则处理失败' });
    instance.postMessage({ pattern: pattern.value, flags: [...selectedFlags.value].join(''), text: text.value, replacement: replacement.value, mode: mode.value });
  } catch {
    stop();
    pending.value = false;
    result.value = { error: '无法启动正则处理' };
  }
}

function selectMatch(row) {
  const textarea = sourceEditor.value?.$el;
  textarea?.focus();
  textarea?.setSelectionRange(row.index, row.index + row.text.length);
}

watch([() => props.active, pattern, selectedFlags, text, replacement, mode], () => {
  stop();
  result.value = null;
  pending.value = props.active && Boolean(pattern.value);
  if (pending.value) debounceTimer = setTimeout(run, 160);
}, { immediate: true });
onBeforeUnmount(stop);
</script>

<template>
  <div class="grid gap-3">
    <Tabs v-model="mode"><TabsList aria-label="正则模式" class="w-fit"><TabsTrigger v-for="[value, label] in modes" :key="value" :value="value">{{ label }}</TabsTrigger></TabsList></Tabs>
    <div class="grid gap-1.5">
      <label for="toolbox-regex-pattern" class="font-medium">表达式</label>
      <div class="flex flex-wrap items-center gap-2">
        <Input id="toolbox-regex-pattern" v-model="pattern" placeholder="例如 status=(\d+)" spellcheck="false" class="min-w-40 flex-1 font-mono" />
        <div class="flex gap-0.5 rounded-md border border-border p-0.5" role="group" aria-label="正则修饰符">
          <TooltipHint v-for="[flag, label] in flags" :key="flag" :text="label">
            <button type="button" class="h-6 min-w-6 rounded px-1 font-mono hover:bg-accent" :class="selectedFlags.has(flag) ? 'bg-accent text-foreground' : 'text-muted-foreground'"
              :aria-pressed="selectedFlags.has(flag)" :aria-label="`${flag} ${label}`" @click="toggleFlag(flag)">{{ flag }}</button>
          </TooltipHint>
        </div>
      </div>
    </div>
    <label v-if="mode === 'replace'" class="grid gap-1.5">替换为<Input v-model="replacement" placeholder="例如 code=$1" spellcheck="false" class="font-mono" /></label>
    <div class="grid grid-cols-1 gap-2 lg:grid-cols-2">
      <div class="min-w-0">
        <label for="toolbox-regex-text" class="mb-1.5 block font-medium">测试文本</label>
        <Textarea id="toolbox-regex-text" ref="sourceEditor" v-model="text" spellcheck="false" rows="10" class="font-mono" />
      </div>
      <section class="min-w-0 rounded-md border border-border" aria-label="正则结果">
        <header class="flex min-h-9 items-center justify-between gap-2 border-b border-border px-2 py-1">
          <h3 class="font-medium" role="status">{{ summary }}</h3>
          <IconButton :icon="Copy" size="sm" aria-label="复制正则结果" :disabled="copyValue === undefined" :action="() => copyToolboxText(copyValue)" />
        </header>
        <p v-if="result?.error" class="break-words p-2 text-destructive" role="alert">{{ result.error }}</p>
        <pre v-else-if="result?.replacement !== undefined" class="whitespace-pre-wrap break-all p-2 font-mono">{{ result.replacement || '（空）' }}</pre>
        <ul v-else-if="result?.rows?.length" class="max-h-96 divide-y divide-border overflow-auto">
          <li v-for="row in result.rows" :key="row.index">
            <button type="button" class="grid w-full grid-cols-[minmax(0,1fr)_auto] items-start gap-x-2 px-2 py-1.5 text-left hover:bg-accent" @click="selectMatch(row)">
              <code class="whitespace-pre-wrap break-all">{{ row.text || '（空匹配）' }}</code><span class="text-xs text-muted-foreground">第 {{ row.line }} 行</span>
              <span v-if="row.groups.length" class="col-span-2 break-all text-xs text-muted-foreground">{{ row.groups.map((value, index) => `$${index + 1} ${value ?? '未命中'}`).join(' · ') }}</span>
              <span v-if="row.named" class="col-span-2 break-all text-xs text-muted-foreground">{{ Object.entries(row.named).map(([name, value]) => `${name} ${value ?? '未命中'}`).join(' · ') }}</span>
            </button>
          </li>
        </ul>
      </section>
    </div>
  </div>
</template>
