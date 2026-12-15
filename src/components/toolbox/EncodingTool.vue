<script setup>
import { ArrowLeftRight, Copy } from '@lucide/vue';
import { computed, ref } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Tabs, TabsList, TabsTrigger } from '@/components/ui/tabs';
import Textarea from '@/components/ui/textarea/Textarea.vue';
import { copyToolboxText } from './copyText';
import { convertEncoding } from './encoding';

const options = { base64: 'Base64', url: 'URL', hex: 'Hex' };
const encoding = ref('base64');
const direction = ref('encode');
const source = ref('');

const result = computed(() => {
  try {
    return { value: convertEncoding(source.value, encoding.value, direction.value === 'decode') };
  } catch {
    return { value: '', error: `输入无法按 ${options[encoding.value]} ${direction.value === 'decode' ? '解码为 UTF-8 文本' : '编码'}` };
  }
});

function reverse() {
  if (result.value.error) return;
  source.value = result.value.value;
  direction.value = direction.value === 'encode' ? 'decode' : 'encode';
}
</script>

<template>
  <div class="grid gap-3">
    <div class="flex flex-wrap items-center gap-2">
      <Select v-model="encoding">
        <SelectTrigger size="sm" aria-label="编码格式"><SelectValue /></SelectTrigger>
        <SelectContent><SelectItem v-for="(label, key) in options" :key="key" :value="key">{{ label }}</SelectItem></SelectContent>
      </Select>
      <Tabs v-model="direction"><TabsList aria-label="编码方向"><TabsTrigger value="encode">编码</TabsTrigger><TabsTrigger value="decode">解码</TabsTrigger></TabsList></Tabs>
      <IconButton :icon="ArrowLeftRight" size="sm" aria-label="交换编码方向与输入" :disabled="Boolean(result.error)" :action="reverse" />
    </div>
    <div class="grid grid-cols-1 gap-2 lg:grid-cols-2">
      <div class="min-w-0">
        <label for="toolbox-encoding-input" class="mb-1 flex min-h-6 items-center font-medium">{{ direction === 'decode' ? `${options[encoding]} 输入` : '原文' }}</label>
        <Textarea id="toolbox-encoding-input" v-model="source" :aria-invalid="Boolean(result.error)" spellcheck="false" rows="10" class="font-mono" />
        <p v-if="result.error" class="mt-1 text-destructive" role="alert">{{ result.error }}</p>
      </div>
      <div class="min-w-0">
        <div class="mb-1 flex min-h-6 items-center justify-between gap-2">
          <label for="toolbox-encoding-output" class="font-medium">{{ direction === 'decode' ? '解码结果' : `${options[encoding]} 结果` }}</label>
          <IconButton :icon="Copy" size="sm" aria-label="复制编码转换结果" :disabled="!result.value" :action="() => copyToolboxText(result.value)" />
        </div>
        <Textarea id="toolbox-encoding-output" :model-value="result.value" readonly spellcheck="false" rows="10" class="font-mono" />
      </div>
    </div>
  </div>
</template>
