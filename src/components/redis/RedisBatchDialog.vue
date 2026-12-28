<script setup>
import { computed, ref } from 'vue';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import RedisTypeBadge from './RedisTypeBadge.vue';
import { redisErrorMessage } from './redisRecovery';

const props = defineProps({
  targets: { type: Array, required: true },
  destination: { type: String, required: true },
  execute: { type: Function, required: true },
  disabled: Boolean,
});
const emit = defineEmits(['close']);
const action = ref('ttl');
const ttlInput = ref('');
const running = ref(false);
const results = ref(null);
const error = ref('');
const actions = [{ value: 'ttl', label: '修改 TTL' }, { value: 'delete', label: '删除键' }];
const labels = { ok: '成功', failed: '失败', unknown: '待核实' };
const ttl = computed(() => {
  const text = String(ttlInput.value).trim();
  if (text === '-1') return 0;
  if (!/^\d+$/.test(text)) return null;
  const seconds = Number(text);
  return Number.isSafeInteger(seconds) && seconds >= 1 && seconds <= 31_536_000_000 ? seconds * 1000 : null;
});
const byKey = computed(() => new Map((results.value ?? []).map(row => [row.key, row])));

async function submit() {
  if (props.disabled || running.value || results.value || (action.value === 'ttl' && ttl.value === null)) return;
  running.value = true;
  error.value = '';
  try {
    results.value = await props.execute(action.value, action.value === 'ttl' ? ttl.value : null);
  } catch (cause) {
    error.value = redisErrorMessage(cause);
  } finally {
    running.value = false;
  }
}
</script>

<template>
  <Dialog :open="true" @update:open="open => { if (!open && !running) emit('close'); }">
    <DialogContent class="sm:max-w-2xl" @escape-key-down="event => { if (running) event.preventDefault(); }"
      @pointer-down-outside="event => { if (running) event.preventDefault(); }">
      <DialogHeader>
        <DialogTitle>批量操作</DialogTitle>
        <DialogDescription>{{ destination }} · {{ targets.length }} 个键</DialogDescription>
      </DialogHeader>
      <div v-if="!results" class="flex flex-wrap items-center gap-3">
        <SettingsSelect v-model="action" :options="actions" class="!w-32" aria-label="批量操作类型" :disabled="running" />
        <Label v-if="action === 'ttl'">TTL（秒）
          <Input v-model="ttlInput" class="ml-2 inline-flex w-28" inputmode="numeric" placeholder="-1 为永久" :disabled="running" />
        </Label>
      </div>
      <div class="max-h-[45vh] overflow-auto">
        <Table>
          <TableHeader class="[&_tr]:border-0"><TableRow class="border-0"><TableHead>键名</TableHead><TableHead>类型</TableHead><TableHead v-if="results">结果</TableHead></TableRow></TableHeader>
          <TableBody>
            <TableRow v-for="row in targets" :key="row.key" class="border-0">
              <TableCell class="break-all font-mono">{{ row.label }}</TableCell>
              <TableCell><RedisTypeBadge :kind="row.kind" /></TableCell>
              <TableCell v-if="results" :class="{ 'text-destructive': byKey.get(row.key)?.status !== 'ok' }">
                {{ labels[byKey.get(row.key)?.status] ?? '待核实' }}
                <small v-if="byKey.get(row.key)?.message" class="block">{{ byKey.get(row.key).message }}</small>
              </TableCell>
            </TableRow>
          </TableBody>
        </Table>
      </div>
      <p v-if="!results && action === 'delete'" class="text-xs text-destructive">同名键被替换后仍可能删除。</p>
      <p v-if="error" class="text-sm text-destructive" role="alert">{{ error }}</p>
      <DialogFooter>
        <Button type="button" variant="outline" :disabled="running" @click="emit('close')">{{ results ? '关闭' : '取消' }}</Button>
        <Button v-if="!results" type="button" :variant="action === 'delete' ? 'destructive' : 'default'"
          :disabled="disabled || running || action === 'ttl' && ttl === null" @click="submit">
          {{ running ? '正在执行…' : action === 'delete' ? '确认删除' : '确认修改 TTL' }}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
