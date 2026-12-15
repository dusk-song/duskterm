<script setup>
import { ChevronDown, ChevronRight, Copy, FilePlus2, Flag, GitCompareArrows, X } from '@lucide/vue';
import { computed, nextTick, ref } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import CodeEditor from '@/components/sftp/CodeEditor.vue';
import Input from '@/components/ui/input/Input.vue';
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@/components/ui/table';
import { copyToolboxText } from './copyText';
import { compareJsonDocuments, parseToolboxJson } from './jsonDiff';

let nextId = 3;
const documents = ref([{ id: 1, name: '文档 1', source: '' }, { id: 2, name: '文档 2', source: '' }]);
const baselineId = ref(1);
const selectedId = ref(2);
const nameInput = ref(null);
const comparison = ref(null);
const stale = ref(false);
const error = ref('');
const expandedPath = ref(null);
const baseline = computed(() => documents.value.find(({ id }) => id === baselineId.value));
const selected = computed(() => documents.value.find(({ id }) => id === selectedId.value));
const displayName = (document) => document.name.trim() || `文档 ${document.id}`;
const marks = { added: '+', removed: '−', changed: '~' };
const labels = { added: '新增', removed: '删除', changed: '修改' };
const valueText = (value) => value === null ? '缺失' : value;

function markStale() {
  stale.value = Boolean(comparison.value);
  error.value = '';
}

async function addDocument() {
  const id = nextId++;
  documents.value.push({ id, name: `文档 ${id}`, source: '' });
  selectedId.value = id;
  markStale();
  await nextTick();
  nameInput.value?.$el?.select();
}

function removeDocument(id) {
  if (documents.value.length <= 2) return;
  const index = documents.value.findIndex(document => document.id === id);
  if (index < 0) return;
  documents.value.splice(index, 1);
  if (baselineId.value === id) baselineId.value = documents.value[0].id;
  if (selectedId.value === id) selectedId.value = documents.value[Math.min(index, documents.value.length - 1)].id;
  markStale();
}

function setBaseline() {
  const previous = baselineId.value;
  baselineId.value = selectedId.value;
  selectedId.value = previous;
  if (comparison.value && !stale.value) runComparison();
  else markStale();
}

function runComparison() {
  const ordered = [baseline.value, ...documents.value.filter(({ id }) => id !== baselineId.value)];
  const values = [];
  error.value = '';
  expandedPath.value = null;
  for (const document of ordered) {
    try {
      if (!document.source.trim()) throw new Error('请输入 JSON');
      values.push(parseToolboxJson(document.source));
    } catch (cause) {
      if (document.id !== baselineId.value || selectedId.value === baselineId.value) selectedId.value = document.id;
      comparison.value = null;
      error.value = `「${displayName(document)}」${cause.message}`;
      return;
    }
  }
  try {
    comparison.value = { ...compareJsonDocuments(values), names: ordered.map(displayName) };
    stale.value = false;
  } catch (cause) {
    comparison.value = null;
    error.value = cause instanceof RangeError ? 'JSON 层级过深，请缩小对比范围' : '对比失败，请检查文档内容';
  }
}

function copyDifferences() {
  const { names, rows } = comparison.value;
  const headings = ['字段路径', ...names].join('\t');
  const lines = rows.map(({ path, cells }) => [path || '（根）', ...cells.map(({ value }) => valueText(value))].join('\t'));
  void copyToolboxText([headings, ...lines].join('\n'));
}
</script>

<template>
  <div class="grid gap-3" @keydown.ctrl.enter.capture.prevent="runComparison">
    <div class="flex flex-wrap items-center justify-between gap-2 border-b border-border pb-2">
      <div role="group" aria-label="待对比文档" class="flex min-w-0 flex-wrap items-center gap-1">
        <div v-for="document in documents" :key="document.id" class="flex items-center gap-0.5 rounded-md border border-transparent"
          :class="{ 'border-border bg-accent': document.id === selectedId }">
          <button type="button" class="flex items-center gap-1 rounded-sm px-2 py-1 text-sm hover:bg-accent" :aria-pressed="document.id === selectedId" @click="selectedId = document.id">
            {{ displayName(document) }}
            <span v-if="document.id === baselineId" class="text-xs text-muted-foreground">基准</span>
          </button>
          <IconButton v-if="documents.length > 2" :icon="X" size="sm" :aria-label="`移除 ${displayName(document)}`" :action="() => removeDocument(document.id)" />
        </div>
      </div>
      <div class="flex items-center gap-1">
        <IconButton :icon="FilePlus2" size="sm" aria-label="添加 JSON 文档" :action="addDocument" />
        <IconButton :icon="GitCompareArrows" size="sm" tone="primary" aria-label="运行 JSON 对比（Ctrl+Enter）" :action="runComparison" />
      </div>
    </div>

    <div class="grid grid-cols-1 gap-2" :class="{ 'lg:grid-cols-2': selectedId !== baselineId }">
      <section v-if="selectedId !== baselineId" class="min-w-0 rounded-md border border-border" aria-label="基准 JSON">
        <header class="flex min-h-9 items-center justify-between gap-2 border-b border-border px-2 py-1">
          <span><span class="mr-2 text-xs text-muted-foreground">基准</span>{{ displayName(baseline) }}</span>
          <IconButton :icon="Copy" size="sm" aria-label="复制基准 JSON" :disabled="!baseline.source" :action="() => copyToolboxText(baseline.source)" />
        </header>
        <div class="h-56"><CodeEditor :key="baseline.id" v-model="baseline.source" language="json" live @update:model-value="markStale" /></div>
      </section>
      <section class="min-w-0 rounded-md border border-border" :aria-label="selectedId === baselineId ? '基准 JSON' : '待对比 JSON'">
        <header class="flex min-h-9 items-center justify-between gap-2 border-b border-border px-2 py-1">
          <Input ref="nameInput" v-model="selected.name" maxlength="32" aria-label="文档名称" class="h-7 max-w-48" @update:model-value="markStale" />
          <IconButton :icon="Flag" size="sm" aria-label="设为基准" :disabled="selectedId === baselineId" :action="setBaseline" />
        </header>
        <div class="h-56"><CodeEditor :key="selected.id" v-model="selected.source" language="json" live @update:model-value="markStale" /></div>
      </section>
    </div>

    <p v-if="error" class="break-words text-sm text-destructive" role="alert">{{ error }}</p>
    <section v-if="comparison" aria-label="JSON 差异" class="min-w-0">
      <header class="mb-2 flex items-center gap-2">
        <h3 class="font-medium">差异结果</h3>
        <span class="flex-1 text-xs text-muted-foreground" role="status">{{ stale ? '输入已更改，请重新对比' : `${comparison.rows.length} 处差异` }}</span>
        <IconButton :icon="Copy" size="sm" aria-label="复制 JSON 差异" :disabled="stale || !comparison.rows.length" :action="copyDifferences" />
      </header>
      <div v-if="comparison.rows.length" class="overflow-x-auto rounded-md border border-border">
        <Table>
          <TableHeader><TableRow>
            <TableHead class="min-w-40">字段路径</TableHead>
            <TableHead v-for="(name, index) in comparison.names" :key="index" class="min-w-32 py-1">
              {{ name }}
              <div class="text-xs text-muted-foreground">{{ index ? `新增 ${comparison.counts[index].added} · 删除 ${comparison.counts[index].removed} · 修改 ${comparison.counts[index].changed}` : '基准' }}</div>
            </TableHead>
          </TableRow></TableHeader>
          <TableBody>
            <template v-for="row in comparison.rows" :key="row.path">
              <TableRow>
                <TableCell><button type="button" class="flex items-center gap-1 text-left font-mono focus-visible:outline focus-visible:outline-1" :aria-expanded="expandedPath === row.path" @click="expandedPath = expandedPath === row.path ? null : row.path">
                  <component :is="expandedPath === row.path ? ChevronDown : ChevronRight" :size="14" class="shrink-0" aria-hidden="true" />{{ row.path || '（根）' }}
                </button></TableCell>
                <TableCell v-for="(cell, index) in row.cells" :key="index" class="font-mono">
                  <span v-if="cell.change" class="mr-1" :class="cell.change === 'removed' ? 'text-destructive' : 'text-primary'" :aria-label="labels[cell.change]">{{ marks[cell.change] }}</span>
                  <span class="inline-block max-w-48 truncate align-middle" :class="cell.value === null && 'text-muted-foreground'">{{ valueText(cell.value) }}</span>
                </TableCell>
              </TableRow>
              <TableRow v-if="expandedPath === row.path">
                <TableCell />
                <TableCell v-for="(cell, index) in row.cells" :key="index"><pre class="max-w-sm whitespace-pre-wrap break-all font-mono text-xs">{{ valueText(cell.value) }}</pre></TableCell>
              </TableRow>
            </template>
          </TableBody>
        </Table>
      </div>
    </section>
  </div>
</template>
