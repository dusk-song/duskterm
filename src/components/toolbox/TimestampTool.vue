<script setup>
import { Clock3, Copy } from '@lucide/vue';
import { computed, ref } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import Input from '@/components/ui/input/Input.vue';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { copyToolboxText } from './copyText';
import { convertTimestamp } from './timestamp';

const input = ref('');
const unit = ref('auto');
const localFormat = new Intl.DateTimeFormat('zh-CN', { dateStyle: 'medium', timeStyle: 'long', hourCycle: 'h23' });
const options = [ ['auto', '自动识别'], ['s', '秒'], ['ms', '毫秒'], ['date', '日期时间'] ];

const result = computed(() => {
  try {
    const parsed = convertTimestamp(String(input.value ?? ''), unit.value);
    if (!parsed) return null;
    const { date, detected } = parsed;
    return { detected, values: [
      ['本地时间', localFormat.format(date)], ['UTC', date.toISOString()],
      ['时间戳（秒）', String(date.getTime() / 1000)], ['时间戳（毫秒）', String(date.getTime())],
    ] };
  } catch (error) {
    return { error: error.message };
  }
});

function useCurrentTime() {
  if (unit.value === 'date') input.value = new Date().toISOString();
  else if (unit.value === 'ms') input.value = String(Date.now());
  else input.value = String(Date.now() / 1000);
}
</script>

<template>
  <div class="grid max-w-3xl gap-2">
    <label for="toolbox-time-input" class="text-sm font-medium">时间戳或日期时间</label>
    <div class="flex flex-wrap items-center gap-2">
      <Input id="toolbox-time-input" v-model="input" spellcheck="false" class="min-w-48 flex-1 font-mono"
        placeholder="例如 1797328800 或 2026-12-15 18:00:00" :aria-invalid="Boolean(result?.error)" />
      <Select v-model="unit">
        <SelectTrigger size="sm" aria-label="时间输入类型"><SelectValue /></SelectTrigger>
        <SelectContent><SelectItem v-for="[value, label] in options" :key="value" :value="value">{{ label }}</SelectItem></SelectContent>
      </Select>
      <IconButton :icon="Clock3" size="sm" aria-label="填入当前时间" :action="useCurrentTime" />
    </div>
    <p v-if="result?.error" class="text-sm text-destructive" role="alert">{{ result.error }}</p>
    <template v-else-if="result">
      <p class="text-xs text-muted-foreground">{{ unit === 'auto' ? '识别为' : '按' }} {{ result.detected }}</p>
      <dl class="mt-1 divide-y divide-border rounded-md border border-border">
        <div v-for="[label, value] in result.values" :key="label" class="grid grid-cols-[7rem_minmax(0,1fr)_auto] items-center gap-2 px-3 py-2">
          <dt class="text-muted-foreground">{{ label }}</dt>
          <dd class="break-all font-mono">{{ value }}</dd>
          <IconButton :icon="Copy" size="sm" :aria-label="`复制${label}`" :action="() => copyToolboxText(value)" />
        </div>
      </dl>
    </template>
  </div>
</template>
