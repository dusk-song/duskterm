<script setup>
import { computed } from 'vue';
import { redisModeLabels } from '@/stores/redis';
import { parseRedisInfo } from './redisInfo';
import { formatRedisEndpoint } from './redisTopology';
import { redisCapabilityRows } from './redisCapabilities';

const props = defineProps({
  session: { type: Object, required: true },
  database: { type: Number, required: true },
  databases: { type: Object, default: null },
  report: { type: String, default: null },
  pending: Boolean,
  error: { type: String, default: '' },
  updatedAt: { type: Number, default: null },
});
const mode = computed(() => props.session.config.redis?.mode ?? 'standalone');
const fields = computed(() => new Map(parseRedisInfo(props.report ?? '').flatMap(section => section.rows.map(row => [row.name, row.value]))));
const unavailable = computed(() => props.pending && props.report === null ? '读取中…' : '—');
const updatedTime = computed(() => props.updatedAt && new Date(props.updatedAt).toLocaleTimeString('zh-CN', { hour12: false }));

function field(name) {
  return fields.value.get(name) || unavailable.value;
}

function bytes(name) {
  const value = fields.value.get(name);
  if (value == null || !/^\d+$/.test(value)) return unavailable.value;
  const size = Number(value);
  if (!Number.isFinite(size)) return unavailable.value;
  const index = Math.min(size > 0 ? Math.floor(Math.log(size) / Math.log(1024)) : 0, 5);
  return new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 }).format(size / 1024 ** index) + ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB', 'PiB'][index];
}

const metrics = computed(() => [
  { label: 'Redis 版本', value: fields.value.get('redis_version') || props.session.capabilities?.version || unavailable.value },
  { label: '已用内存', value: bytes('used_memory') },
  { label: '客户端连接', value: field('connected_clients') },
  { label: '每秒操作数', value: field('instantaneous_ops_per_sec') },
]);
const connection = computed(() => {
  const config = props.session.config;
  const options = config.redis ?? {};
  const count = props.databases?.keys?.[props.database] ?? (props.databases?.keyspaceAvailable ? '0' : null);
  const rows = [
    { label: mode.value === 'sentinel' ? '哨兵入口' : mode.value === 'cluster' ? '集群入口' : '连接地址', value: formatRedisEndpoint(config) || '—' },
    { label: '连接模式', value: redisModeLabels[mode.value] ?? mode.value },
    ...(mode.value === 'sentinel' && props.session.primary ? [{ label: '当前主节点', value: formatRedisEndpoint(props.session.primary) || '—' }] : []),
    { label: mode.value === 'cluster' ? '集群键数' : 'DB ' + props.database + ' 键数', value: count ?? '—' },
    { label: 'ACL 用户', value: config.username || 'default' },
    { label: '传输方式', value: (options.sshSessionId?.trim() ? 'SSH 转发' : '直接连接') + ' · ' + (options.tls ? 'TLS 加密' : 'TCP') },
    { label: '键分隔符', value: options.keySeparator === '' ? '不分组' : options.keySeparator ?? ':' },
  ];
  if (mode.value === 'sentinel') rows.push({ label: '监控服务', value: options.sentinelService || '—' });
  return rows;
});
const runtime = computed(() => {
  const uptime = fields.value.get('uptime_in_seconds');
  const seconds = /^\d+$/.test(uptime ?? '') && Number.isSafeInteger(Number(uptime)) ? Number(uptime) : null;
  const duration = seconds === null ? unavailable.value : seconds < 60 ? seconds + ' 秒'
    : [seconds >= 86400 ? Math.floor(seconds / 86400) + ' 天' : '', seconds >= 3600 ? Math.floor(seconds % 86400 / 3600) + ' 小时' : '', Math.floor(seconds % 3600 / 60) + ' 分钟'].filter(Boolean).join(' ');
  const role = fields.value.get('role');
  return [
    { label: '运行时长', value: duration },
    { label: mode.value === 'cluster' ? '采样节点角色' : '节点角色', value: ({ master: '主节点', slave: '副本', replica: '副本', sentinel: '哨兵' })[role] ?? role ?? unavailable.value },
    { label: '内存峰值', value: bytes('used_memory_peak') },
    { label: '内存上限', value: fields.value.get('maxmemory') === '0' ? '未设置' : bytes('maxmemory') },
    { label: '阻塞客户端', value: field('blocked_clients') },
    { label: '累计执行命令', value: field('total_commands_processed') },
  ];
});
const groups = computed(() => [
  { title: '连接', rows: connection.value },
  { title: '运行', rows: runtime.value },
  ...(props.session.capabilities ? [{ title: '诊断', rows: redisCapabilityRows(props.session.capabilities) }] : []),
]);

</script>

<template>
  <section class="redis-overview mx-auto w-full max-w-6xl px-4 py-5" aria-label="Redis 连接概览">
    <header class="mb-5 flex flex-wrap items-baseline justify-between gap-2">
      <h2 class="min-w-0 break-all text-base font-semibold">{{ session.name }}</h2>
      <span v-if="mode === 'cluster'" class="mr-auto text-xs text-muted-foreground">槽位 0 主节点</span>
      <time v-if="updatedTime" class="font-mono text-xs text-muted-foreground">{{ session.status !== 'connected' ? '上次同步 ' : pending ? '更新中…' : '' }}{{ updatedTime }}</time>
    </header>

    <div class="redis-overview-metrics mb-5 grid gap-x-6 gap-y-4 border-b border-border pb-5" aria-label="运行指标">
      <div v-for="item in metrics" :key="item.label" class="min-w-0">
        <p class="mb-1 text-muted-foreground">{{ item.label }}</p>
        <p class="break-words font-mono text-base font-medium tabular-nums">{{ item.value }}</p>
      </div>
    </div>

    <div class="redis-overview-groups grid gap-x-10 gap-y-6">
      <section v-for="group in groups" :key="group.title" :aria-label="group.title" class="min-w-0">
        <h3 class="mb-3 font-semibold">{{ group.title }}</h3>
        <dl class="grid gap-2">
          <div v-for="item in group.rows" :key="item.label" class="grid grid-cols-[6rem_minmax(0,1fr)] items-baseline gap-2 leading-5">
            <dt class="text-muted-foreground">{{ item.label }}</dt>
            <dd class="min-w-0 break-all font-mono" :class="{ 'text-destructive': item.error }">{{ item.value }}</dd>
          </div>
        </dl>
      </section>
    </div>

    <p v-if="error" role="status" class="mt-4 break-words text-destructive">
      {{ error }}<template v-if="report !== null"> · 显示上次结果</template>
    </p>
  </section>
</template>

<style scoped>
.redis-overview { container-type: inline-size; }
.redis-overview-metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.redis-overview-groups { grid-template-columns: minmax(0, 1fr); }
@container (min-width: 620px) {
  .redis-overview-metrics { grid-template-columns: repeat(4, minmax(0, 1fr)); }
  .redis-overview-groups { grid-template-columns: repeat(2, minmax(0, 1fr)); }
}
@container (min-width: 940px) {
  .redis-overview-groups { grid-template-columns: 1.2fr 1fr 1fr; }
}
</style>
