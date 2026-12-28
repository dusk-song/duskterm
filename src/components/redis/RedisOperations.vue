<script setup>
import { computed, onBeforeUnmount, ref, shallowRef, watch } from 'vue';
import { Pause, Play, RefreshCw, RotateCcw } from '@lucide/vue';
import RedisIconButton from './RedisIconButton.vue';
import RedisTypeBadge from './RedisTypeBadge.vue';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { byteLabel, complete } from './redisBytes';
import { parseRedisInfo } from './redisInfo';
import { redisErrorMessage, sameRedisPrimary } from './redisRecovery';

const props = defineProps({
  request: { type: Function, required: true }, session: { type: Object, required: true },
  database: { type: Number, required: true }, connected: Boolean, cluster: Boolean,
});
const emit = defineEmits(['open-key']);
const tab = ref('metrics');
const sections = [['metrics', '性能监控'], ['slow', '慢日志'], ['large', '大键分析']];
const pending = ref(false);
const error = ref('');
const follow = ref(true);
const metrics = shallowRef([]);
const slow = shallowRef([]);
const pattern = ref('');
const largest = shallowRef([]);
const scanned = ref(0);
const scanFinished = ref(false);
const cursor = ref('0');
const stopped = ref(false);
let revision = 0;
let timer;

function mib(value) {
  return value == null ? '—' : (Number(value) / 1048576).toFixed(2) + ' MiB';
}
const latest = computed(() => metrics.value.at(-1));
const indicators = computed(() => {
  const row = latest.value;
  if (!row) return [];
  return [['已用内存', mib(row.memory)], ['连接数', row.clients], ['累计命中率', row.hit],
    ['PING 往返', row.delay + ' ms'], ['淘汰键数', row.evicted]];
});
const peak = computed(() => Math.max(0, ...metrics.value.map(row => Number(row.ops) || 0)));

async function sample(token) {
  const start = performance.now();
  await props.request('redis_ping');
  const delay = Math.round(performance.now() - start);
  if (token !== revision) return;
  const report = await props.request('redis_info', { section: '' });
  if (token !== revision) return;
  const fields = Object.fromEntries(parseRedisInfo(report).flatMap(section => section.rows.map(item => [item.name, item.value])));
  const hits = Number(fields.keyspace_hits);
  const total = hits + Number(fields.keyspace_misses);
  metrics.value = [...metrics.value.slice(-59), {
    time: new Date().toLocaleTimeString(), delay, ops: fields.instantaneous_ops_per_sec,
    memory: fields.used_memory, clients: fields.connected_clients, evicted: fields.evicted_keys,
    hit: total ? (100 * hits / total).toFixed(1) + '%' : '—',
  }];
}

function resetScan() {
  cursor.value = '0';
  scanned.value = 0;
  scanFinished.value = false;
  largest.value = [];
}

// 只保留最大的 20 条，单次最多读取四页。停止、切库、退出页面后不再发后续请求。
async function analyze(token) {
  if (cursor.value === '0') resetScan();
  stopped.value = false;
  const primary = props.session.primary;
  for (let page = 0; page < 4 && token === revision && !stopped.value; page++) {
    const result = await props.request('redis_scan', { start: cursor.value, pattern: pattern.value, kind: '', bulk: false });
    if (token !== revision) return;
    if (!sameRedisPrimary(primary, result.primary)) throw new Error('主节点已切换，请重新扫描');
    const rows = result.keys.filter(row => complete(row.key));
    const candidates = new Map(largest.value.map(row => [row.key.base64, row]));
    for (let i = 0; i < rows.length; i += 50) {
      if (token !== revision || stopped.value) return;
      const slice = rows.slice(i, i + 50);
      const stats = await props.request('redis_key_stats', {
        keys: slice.map(row => row.key.base64), memory: true, expectedPrimary: primary,
      });
      if (token !== revision || stopped.value) return;
      stats.forEach(({ bytes }, j) => {
        if (bytes != null) candidates.set(slice[j].key.base64, { ...slice[j], bytes });
      });
      await new Promise(resolve => setTimeout(resolve, 30));
    }
    if (token !== revision || stopped.value) return;
    largest.value = [...candidates.values()].sort((a, b) => b.bytes - a.bytes).slice(0, 20);
    cursor.value = result.nextCursor;
    scanned.value += rows.length;
    if (cursor.value === '0') {
      scanFinished.value = true;
      break;
    }
  }
}

async function refresh() {
  if (!props.connected || pending.value) return;
  clearTimeout(timer);
  const token = ++revision;
  pending.value = true;
  error.value = '';
  try {
    if (tab.value === 'metrics') await sample(token);
    else if (tab.value === 'large') await analyze(token);
    else {
      const rows = await props.request('redis_slowlog');
      if (token === revision) slow.value = rows;
    }
  } catch (cause) {
    if (token === revision) error.value = redisErrorMessage(cause);
  } finally {
    if (token === revision) {
      pending.value = false;
      if (follow.value && !error.value && tab.value === 'metrics') timer = setTimeout(refresh, 5000);
    }
  }
}

function cancel() {
  revision += 1;
  clearTimeout(timer);
  pending.value = false;
  error.value = '';
}
watch([tab, () => props.database, () => props.session.generation, () => props.connected], () => {
  cancel();
  slow.value = [];
  metrics.value = [];
  resetScan();
  if (tab.value !== 'large') void refresh();
}, { immediate: true });
watch(follow, enabled => enabled ? refresh() : clearTimeout(timer));
onBeforeUnmount(cancel);
</script>

<template>
  <section class="redis-ops flex h-full min-h-0 flex-col overflow-auto">
    <header class="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b px-3 py-2">
      <nav class="flex items-center gap-1" aria-label="运维视图">
        <Button v-for="[id, label] in sections" :key="id" size="sm" :aria-pressed="tab === id"
          :variant="tab === id ? 'secondary' : 'ghost'" @click="tab = id">{{ label }}</Button>
      </nav>
      <div v-if="tab !== 'large'" class="ml-auto flex items-center gap-1">
        <span v-if="cluster" class="mr-2 text-xs text-muted-foreground">槽位 0 主节点</span>
        <RedisIconButton v-if="tab === 'metrics'" variant="ghost" :label="follow ? '暂停自动刷新' : '每 5 秒刷新'"
          @click="follow = !follow"><Pause v-if="follow" /><Play v-else /></RedisIconButton>
        <RedisIconButton variant="ghost" label="刷新" :disabled="pending || !connected" @click="refresh"><RefreshCw /></RedisIconButton>
      </div>
    </header>
    <p v-if="error" class="px-4 pt-3 text-sm text-destructive" role="alert">{{ error }}</p>
    <div v-if="tab === 'metrics' && latest" class="space-y-6 p-5">
      <figure>
        <figcaption class="flex flex-wrap items-baseline gap-x-2">
          <strong class="font-mono text-2xl font-medium tabular-nums">{{ latest.ops ?? '—' }}</strong>
          <span class="text-muted-foreground">次/秒</span>
          <span class="ml-auto text-xs text-muted-foreground">峰值 {{ peak }}</span>
        </figcaption>
        <div class="mt-4 grid h-36 grid-cols-[repeat(60,minmax(0,1fr))] items-end gap-x-px border-b"
          role="img" aria-label="每秒操作数变化">
          <div v-for="(row, i) in metrics" :key="i" class="min-h-px rounded-t-sm bg-primary/60 hover:bg-primary"
            :title="row.time + ' · ' + row.ops + ' 次/秒'" :style="{ height: (Number(row.ops) || 0) / (peak || 1) * 100 + '%' }" />
        </div>
        <div class="mt-1 flex justify-between font-mono text-xs text-muted-foreground">
          <time>{{ metrics[0].time }}</time><time v-if="metrics.length === 60">{{ latest.time }}</time>
        </div>
      </figure>
      <dl class="ops-metrics grid gap-x-4 gap-y-5">
        <div v-for="[label, value] in indicators" :key="label">
          <dt class="text-xs text-muted-foreground">{{ label }}</dt>
          <dd class="mt-1 break-words font-mono text-base tabular-nums">{{ value ?? '—' }}</dd>
        </div>
      </dl>
    </div>
    <template v-else-if="tab === 'slow'">
      <table v-if="slow.length" class="ops-table ops-slow">
        <thead><tr><th>时间</th><th>命令</th><th>参数个数</th><th>耗时 (ms)</th></tr></thead>
        <tbody><tr v-for="row in slow" :key="row.id">
          <td>{{ new Date(row.timestamp * 1000).toLocaleString('zh-CN', { hour12: false }) }}</td>
          <td class="font-mono">{{ row.command }}</td><td>{{ row.arguments }}</td><td>{{ (row.micros / 1000).toFixed(3) }}</td>
        </tr></tbody>
      </table>
      <p v-else-if="!pending && !error" class="m-auto text-muted-foreground">暂无慢日志</p>
    </template>
    <template v-else-if="tab === 'large'">
      <div class="flex flex-wrap items-center gap-2 px-4 py-3">
        <Input v-model="pattern" class="min-w-24 max-w-64 flex-1" aria-label="键名模式" placeholder="cache:*"
          :disabled="pending" @update:model-value="resetScan" />
        <Button v-if="pending" variant="outline" size="sm" @click="stopped = true">停止</Button>
        <Button v-else :disabled="!connected" size="sm" @click="refresh">{{ cursor !== '0' ? '继续分析' : '开始分析' }}</Button>
        <RedisIconButton v-if="scanned || cursor !== '0' || scanFinished" variant="ghost" label="重置" :disabled="pending" @click="resetScan"><RotateCcw /></RedisIconButton>
        <span v-if="pending || scanFinished || cursor !== '0'" class="ml-auto text-xs text-muted-foreground" role="status">
          {{ pending ? '采样中' : scanFinished ? '已完成' : '已暂停' }} · {{ scanned }} 项<template v-if="scanned > 20"> · 前 20</template>
        </span>
      </div>
      <table v-if="largest.length" class="ops-table table-fixed">
        <thead><tr><th>键名</th><th class="w-24">类型</th><th class="w-32">估算内存 ↓</th></tr></thead>
        <tbody><tr v-for="row in largest" :key="row.key.base64" class="hover:bg-muted">
          <td><button class="block w-full truncate text-left font-mono hover:underline" :title="byteLabel(row.key)"
            @click="emit('open-key', row)">{{ byteLabel(row.key) }}</button></td>
          <td><RedisTypeBadge :kind="row.kind" /></td>
          <td class="font-mono">{{ row.bytes < 1048576 ? row.bytes + ' B' : mib(row.bytes) }}</td>
        </tr></tbody>
      </table>
      <p v-else-if="scanFinished && !error" class="m-auto text-muted-foreground" role="status">{{ scanned ? '暂无内存数据' : '没有匹配的键' }}</p>
    </template>
    <p v-if="pending && tab !== 'large' && !latest && !slow.length" role="status" class="m-auto text-muted-foreground">读取中…</p>
  </section>
</template>

<style scoped>
.redis-ops { container-type: inline-size; }
.ops-metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); }
@container (min-width: 510px) {
  .ops-metrics { grid-template-columns: repeat(3, minmax(0, 1fr)); }
}
@container (min-width: 760px) {
  .ops-metrics { grid-template-columns: repeat(5, minmax(0, 1fr)); }
}
.ops-table { width: 100%; text-align: left; font-variant-numeric: tabular-nums; }
.ops-table :is(th, td) { padding: 0.625rem 1rem; border-bottom: 1px solid hsl(var(--border)); }
.ops-table th { color: hsl(var(--muted-foreground)); font-weight: 500; }
.ops-table :is(th, td):last-child { text-align: right; }
.ops-slow td { overflow-wrap: anywhere; }
@container (max-width: 510px) {
  .ops-table :is(th, td) { padding: 0.5rem 0.375rem; font-size: 12px; }
  .ops-slow { table-layout: fixed; }
  .ops-slow th:first-child { width: 29%; }
  .ops-slow th:nth-child(3) { width: 21%; }
}
</style>
