<script setup>
import { computed, ref, shallowRef, watch } from 'vue';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import RedisJsonTree from './RedisJsonTree.vue';
import RedisTypeBadge from './RedisTypeBadge.vue';
import RedisValueView from './RedisValueView.vue';
import { byteLabel, complete, decodeBytes, formatJson, readText } from './redisBytes';
import { redisErrorMessage } from './redisRecovery';

const props = defineProps({
  selectedKey: { type: String, required: true },
  kind: { type: String, required: true },
  generation: { type: Number, required: true },
  request: { type: Function, required: true },
  saveJson: { type: Function, required: true },
  connected: Boolean,
  writable: Boolean,
});
const draft = defineModel('draft', { default: null });
const view = ref(primaryView(props.kind));
const argument = ref(initialArgument(view.value));
const activeArgument = ref(argument.value);
const result = shallowRef(null);
const pending = ref(false);
const error = ref('');
const saving = ref(false);
let revision = 0;

const optionalViews = computed(() => {
  if (props.kind === 'string') return [{ value: 'bitmap', label: 'Bitmap' }, { value: 'hyperloglog', label: 'HyperLogLog' }];
  return props.kind === 'zset' ? [{ value: 'geo', label: 'Geo 坐标' }] : [];
});
const viewOptions = computed(() => props.kind === 'stream' ? [
  { value: 'stream', label: '消息' }, { value: 'stream_groups', label: '消费组' },
] : optionalViews.value);
const argumentLabel = computed(() => ({
  stream: '起始消息 ID（含）', json: 'JSON 路径', bitmap: '起始字节偏移', geo: '成员名', vectorset: '向量元素名',
})[view.value]);
const columns = computed(() => ({
  stream_groups: ['消费组', '消费者数', '待确认', '最近投递 ID', '积压'],
  geo: ['经度', '纬度'],
  timeseries: ['时间戳（毫秒）', '采样值'],
})[view.value] ?? []);
const first = computed(() => result.value?.items[0]?.[0]);
const editing = computed(() => draft.value?.key === props.selectedKey);
const staleDraft = computed(() => editing.value && draft.value.generation !== props.generation);
const input = computed({
  get: () => draft.value?.value ?? '',
  set: value => { if (draft.value) draft.value = { ...draft.value, value }; },
});
const jsonSource = computed(() => view.value === 'json' ? readText(first.value) : null);
const jsonValid = computed(() => {
  if (jsonSource.value == null) return false;
  try { JSON.parse(jsonSource.value); return true; } catch { return false; }
});
const editablePath = computed(() => /^\.(?:[A-Za-z0-9_\-.[\]]+)?$/.test(activeArgument.value) && !activeArgument.value.includes('..'));
const bitmap = computed(() => first.value
  ? Array.from(decodeBytes(first.value.base64), (byte, i) => ({
    offset: (Number(activeArgument.value) + i) * 8, bits: byte.toString(2).padStart(8, '0'),
  })) : []);

function primaryView(kind) {
  return ['stream', 'json', 'bitmap', 'timeseries', 'vectorset'].includes(kind) ? kind : '';
}

function initialArgument(type) {
  if (type === 'json') return '.';
  return type === 'bitmap' ? '0' : '';
}

async function query(start = '') {
  if (!props.connected || !view.value || (view.value === 'geo' && !argument.value)) return;
  const current = ++revision;
  const selectedView = view.value;
  let value = start ? activeArgument.value : argument.value;
  const cursor = selectedView === 'stream' && start === '' ? value.trim() : start;
  const after = selectedView === 'stream' && Boolean(start);
  error.value = '';
  pending.value = true;
  if (!start) result.value = null;
  if (selectedView === 'stream') value = '';
  try {
    const data = await props.request('redis_inspect', {
      key: props.selectedKey, query: { view: selectedView, argument: value, start: cursor, after },
    });
    if (revision === current) {
      activeArgument.value = value;
      result.value = data;
    }
  } catch (cause) {
    if (revision === current) error.value = redisErrorMessage(cause);
  } finally {
    if (revision === current) pending.value = false;
  }
}

function changeView(value) {
  view.value = value;
  argument.value = initialArgument(value);
  result.value = null;
  error.value = '';
  revision += 1;
  pending.value = false;
  if (value && value !== 'geo') void query();
}

watch(() => [props.selectedKey, props.kind], () => {
  if (props.kind === 'json' && editing.value) {
    view.value = 'json';
    argument.value = activeArgument.value = draft.value.path;
    result.value = { items: [[draft.value.observed]] };
  } else {
    changeView(primaryView(props.kind));
  }
}, { immediate: true });
watch(() => [props.connected, props.generation], () => {
  revision += 1;
  pending.value = false;
  if (!editing.value && props.connected && view.value && (view.value !== 'geo' || argument.value)) {
    void query();
  }
});

function edit() {
  const expected = jsonSource.value;
  let value = expected;
  try { value = formatJson(expected); } catch { /* Keep the original JSON editable. */ }
  draft.value = {
    key: props.selectedKey, path: activeArgument.value, expected, value,
    observed: first.value, generation: props.generation,
  };
}

function discard() {
  draft.value = null;
  if (props.connected) void query();
}

async function save() {
  if (!props.connected || !props.writable || !editing.value || staleDraft.value || saving.value || !jsonValid.value || !editablePath.value) return;
  try {
    JSON.parse(input.value);
  } catch {
    error.value = '请输入有效的 JSON';
    return;
  }
  saving.value = true;
  error.value = '';
  try {
    const { key, path, expected, value } = draft.value;
    if (await props.saveJson({ key, path, expected, value })) {
      draft.value = null;
      await query();
    }
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <section class="grid gap-2" :aria-label="kind + ' 数据视图'">
    <div v-if="viewOptions.length" class="flex flex-wrap items-center gap-2">
      <SettingsSelect v-if="kind === 'stream'" :model-value="view" :options="viewOptions" class="!w-28"
        aria-label="Stream 视图" :disabled="!connected" @update:model-value="changeView" />
      <Button v-for="option in kind === 'stream' ? [] : viewOptions" :key="option.value" type="button" size="xs"
        :variant="view === option.value ? 'secondary' : 'outline'" :aria-pressed="view === option.value"
        :aria-label="option.label" :disabled="!connected" @click="changeView(view === option.value ? '' : option.value)">
        <RedisTypeBadge :kind="option.value" />
      </Button>
    </div>
    <form v-if="argumentLabel" class="flex flex-wrap items-center gap-2" @submit.prevent="query()">
      <Label>{{ argumentLabel }}
        <Input v-model="argument" class="ml-2 inline-flex w-44 font-mono" size="sm" :maxlength="view === 'json' ? 256 : 1024"
          :disabled="!connected || editing || pending" />
      </Label>
      <Button size="sm" variant="outline" type="submit" :disabled="!connected || editing || pending">查询</Button>
    </form>
    <Button v-if="view && !argumentLabel && (!viewOptions.length || kind === 'stream')" class="justify-self-start" size="xs" variant="outline"
      :disabled="!connected || pending" @click="query()">刷新</Button>
    <p v-if="error" class="text-xs text-destructive" role="alert">{{ error }}</p>
    <p v-if="pending" role="status" class="text-xs text-muted-foreground">正在读取…</p>
    <template v-if="result">
      <template v-if="view === 'json'">
        <template v-if="editing">
          <Textarea v-model="input" class="min-h-48 font-mono" aria-label="JSON 路径新值" :disabled="saving" />
          <p v-if="staleDraft" class="text-xs text-destructive">连接已变化。可复制草稿，然后放弃修改并重新读取路径。</p>
          <div class="flex gap-2">
            <Button size="sm" :disabled="saving || !writable || staleDraft" @click="save">{{ saving ? '保存中…' : '保存修改' }}</Button>
            <Button size="sm" variant="outline" :disabled="saving" @click="discard">放弃修改</Button>
          </div>
        </template>
        <template v-else-if="first">
          <Button v-if="jsonValid && editablePath && writable" size="sm" variant="outline" class="justify-self-start"
            @click="edit">编辑 {{ activeArgument }}</Button>
          <RedisJsonTree v-if="jsonValid" :key="activeArgument" :source="jsonSource" />
          <RedisValueView v-else :value="first" />
          <p v-if="!complete(first)" class="text-xs text-muted-foreground">结果过大，请查询更具体的路径。</p>
        </template>
      </template>
      <template v-else-if="view === 'stream'">
        <details v-for="row in result.items" :key="row[0].base64" class="rounded-md border border-border px-3 py-2">
          <summary class="cursor-pointer font-mono text-sm">{{ byteLabel(row[0]) }} · {{ byteLabel(row[1]) }} 个字段</summary>
          <dl class="mt-2 grid grid-cols-[minmax(0,1fr)_minmax(0,2fr)] gap-1 break-all font-mono text-xs">
            <template v-for="index in (row.length - 2) / 2" :key="index">
              <dt class="text-muted-foreground">{{ byteLabel(row[index * 2]) }}</dt><dd>{{ byteLabel(row[index * 2 + 1]) }}</dd>
            </template>
          </dl>
        </details>
        <Button v-if="result.nextCursor" size="sm" variant="outline" class="justify-self-start"
          :disabled="pending || !connected" @click="query(result.nextCursor)">更早的消息</Button>
      </template>
      <template v-else-if="view === 'bitmap'">
        <p v-for="row in bitmap" :key="row.offset" class="font-mono text-sm">{{ row.offset }} · {{ row.bits }}</p>
        <p v-if="!bitmap.length" class="text-xs text-muted-foreground">该偏移之后没有已存字节。</p>
      </template>
      <p v-else-if="view === 'hyperloglog' && first" class="font-mono text-sm">估算基数 {{ byteLabel(first) }}</p>
      <template v-else-if="view === 'vectorset' && first">
        <p class="font-mono text-sm">{{ byteLabel(first) }} 个元素 · {{ byteLabel(result.items[0][1]) }} 维</p>
        <p v-if="result.items[1]" class="break-all font-mono text-xs">
          {{ result.items[1].slice(1).map(item => byteLabel(item)).join(', ') }}<span v-if="Number(byteLabel(result.items[1][0])) > 128"> …</span>
        </p>
        <p v-else-if="activeArgument" class="text-xs text-muted-foreground">未找到该元素。</p>
      </template>
      <Table v-else-if="columns.length && result.items.length">
        <TableHeader><TableRow><TableHead v-for="column in columns" :key="column">{{ column }}</TableHead></TableRow></TableHeader>
        <TableBody><TableRow v-for="(row, index) in result.items" :key="index">
          <TableCell v-for="(cell, position) in row" :key="position" class="break-all font-mono">{{ byteLabel(cell) }}</TableCell>
        </TableRow></TableBody>
      </Table>
      <p v-if="result.nextCursor === 'truncated'" class="text-xs text-muted-foreground">已显示前 100 个消费组。</p>
      <p v-if="!result.items.length" class="text-xs text-muted-foreground">未找到匹配数据。</p>
    </template>
  </section>
</template>
