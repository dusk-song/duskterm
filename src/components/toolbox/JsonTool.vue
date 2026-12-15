<script setup>
import { CircleCheck, Copy, ListIndentIncrease, Minimize2 } from '@lucide/vue';
import { ref } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import CodeEditor from '@/components/sftp/CodeEditor.vue';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';
import { copyToolboxText } from './copyText';
import { parseToolboxJson, stringifyToolboxJson } from './jsonDiff';
import JsonCompareTool from './JsonCompareTool.vue';

const mode = ref('format');
const source = ref('');
const output = ref('');
const message = ref('');
const invalid = ref(false);

function updateSource(value) {
  source.value = value;
  output.value = '';
  message.value = '';
  invalid.value = false;
}

function process(mode) {
  try {
    if (!source.value.trim()) throw new Error('请输入 JSON');
    const value = parseToolboxJson(source.value);
    if (mode !== 'validate') output.value = stringifyToolboxJson(value, null, mode === 'format' ? 2 : undefined);
    message.value = 'JSON 有效';
    invalid.value = false;
  } catch (error) {
    output.value = '';
    invalid.value = true;
    message.value = error.message;
  }
}
</script>

<template>
  <Tabs v-model="mode" :unmount-on-hide="false" class="gap-3">
    <TabsList aria-label="JSON 模式" class="w-fit">
      <TabsTrigger value="format">格式化</TabsTrigger>
      <TabsTrigger value="compare">对比</TabsTrigger>
    </TabsList>
    <TabsContent value="format" :hidden="mode !== 'format'">
      <div class="grid grid-cols-1 gap-2 lg:grid-cols-2">
        <section class="min-w-0 rounded-md border border-border" aria-label="输入 JSON">
          <header class="flex min-h-9 flex-wrap items-center justify-between gap-2 border-b border-border px-2 py-1">
            <span class="font-medium">输入 JSON</span>
            <div class="flex items-center gap-1">
              <IconButton :icon="ListIndentIncrease" size="sm" tone="primary" aria-label="格式化 JSON" :action="() => process('format')" />
              <IconButton :icon="Minimize2" size="sm" aria-label="压缩 JSON" :action="() => process('minify')" />
              <IconButton :icon="CircleCheck" size="sm" aria-label="校验 JSON" :action="() => process('validate')" />
            </div>
          </header>
          <div class="h-64"><CodeEditor :model-value="source" language="json" live @update:model-value="updateSource" /></div>
          <p v-if="message" class="break-words border-t border-border px-2 py-1 text-xs" :class="invalid ? 'text-destructive' : 'text-muted-foreground'" role="status">{{ message }}</p>
        </section>
        <section class="min-w-0 rounded-md border border-border" aria-label="处理结果">
          <header class="flex min-h-9 items-center justify-between gap-2 border-b border-border px-2 py-1">
            <span class="font-medium">处理结果</span>
            <IconButton :icon="Copy" size="sm" aria-label="复制 JSON 结果" :disabled="!output" :action="() => copyToolboxText(output)" />
          </header>
          <div class="h-64"><CodeEditor :model-value="output" language="json" readonly /></div>
        </section>
      </div>
    </TabsContent>
    <TabsContent value="compare" :hidden="mode !== 'compare'"><JsonCompareTool /></TabsContent>
  </Tabs>
</template>
