<script setup>
import { computed, inject, nextTick, ref, shallowRef } from 'vue';
import { ArrowDown, ArrowUp, Check, Download, FileDown, FolderInput, FolderPlus, Folders, History, ListChecks, Minimize2, Pencil, Plus, Trash2, Upload, X } from '@lucide/vue';
import IconButton from '@/components/common/IconButton.vue';
import Input from '@/components/ui/input/Input.vue';
import { toast } from '@/composables/useToast';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import KnowledgeEditor from './KnowledgeEditor.vue';
import KnowledgeList from './KnowledgeList.vue';
import KnowledgeTransfer from './KnowledgeTransfer.vue';
import { copyCommand, duplicateEntry, toggleFavorite } from './knowledgeActions';

const confirm = inject('knowledgeConfirm');
const emit = defineEmits(['close', 'minimize', 'saved', 'restored']);
const root = ref(null);
const previewing = ref(false);
const store = useCommandKnowledgeStore();
const view = ref('all');
const category = ref(null);
const query = ref('');
const editor = ref(null);
const transfer = ref(null);
const busy = ref(false);
const multi = ref(false);
const checked = ref([]);
const destination = ref('');
const editingCategory = ref(null);
const categoryName = ref('');
const showFolders = ref(false);
const mobileEditor = ref(false);
const items = computed(() => store.search(query.value, { view: view.value, category: category.value, rules: view.value === 'rules' }));
const draft = shallowRef();
const revision = ref(0);
const counts = computed(() => {
  const totals = new Map();
  for (const item of store.entries) {
    if (!item.ruleKind) totals.set(item.category, (totals.get(item.category) || 0) + 1);
  }
  return totals;
});

function edit(entry, openMobile = true) {
  draft.value = entry;
  revision.value++;
  mobileEditor.value = openMobile && !!entry;
}
async function canLeave() {
  return !busy.value && (!editor.value || await editor.value.allowDiscard());
}
// 收起时组件仍挂载。只有显式编辑其他记录才需要用户处理旧草稿。
async function open(request, selected) {
  if (request?.id && request.id === draft.value?.id && editor.value?.dirty) {
    // 从侧栏再次编辑同一条时继续原草稿。
    mobileEditor.value = true;
  } else if (request) {
    if (!await canLeave()) return;
    previewing.value = false;
    category.value = null;
    view.value = 'all';
    query.value = '';
    multi.value = false;
    checked.value = [];
    edit(request);
  } else if (!editor.value?.dirty && !previewing.value && !multi.value && !busy.value) {
    const current = items.value.find(e => e.id === selected?.id);
    edit(current || items.value.find(e => e.id === draft.value?.id) || items.value[0], false);
  }
  await nextTick();
  const selector = request ? '.kb-editor input' : '.kb-browser input';
  const target = root.value?.querySelector(selector);
  if (target?.offsetWidth) target.focus();
  else root.value?.focus();
}
defineExpose({ open });

async function restore() {
  if (!await canLeave()) return;
  try {
    await confirm({ title: '恢复上一版知识库？', content: '当前文件会另存到本机。', okText: '恢复' });
    busy.value = true;
    await store.restoreBackup();
    category.value = null;
    view.value = 'all';
    query.value = '';
    resetSelection();
    emit('restored', items.value[0]);
    toast.success('知识库已恢复');
  } catch (e) { if (e) toast.error('恢复失败 · ' + e); }
  finally { busy.value = false; }
}
async function select(entry) {
  if (busy.value) return;
  if (multi.value) return check(entry);
  if (draft.value?.id === entry.id) { mobileEditor.value = true; return; }
  if (await canLeave()) edit(entry);
}
async function create(entry) {
  if (!await canLeave()) return;
  showFolders.value = false;
  multi.value = false;
  checked.value = [];
  edit(entry || (view.value === 'rules'
    ? { ruleKind: 'literal', safetyLevel: 'sensitive', executionPolicy: 'blockDirectExecute' }
    : { category: category.value || '' }));
}
function resetSelection() {
  checked.value = [];
  multi.value = false;
  edit(items.value[0], false);
}
async function navigate(key, name = null) {
  if (!await canLeave()) return;
  showFolders.value = false;
  editingCategory.value = null;
  view.value = key;
  category.value = name;
  query.value = '';
  resetSelection();
}
function saved(entry) {
  if (!items.value.some(e => e.id === entry.id)) {
    view.value = entry.ruleKind ? 'rules' : 'all';
    query.value = '';
    category.value = null;
  }
  edit(entry, false);
  if (!entry.ruleKind) emit('saved', entry);
}
async function cancel() {
  if (!await canLeave()) return;
  edit(store.entries.find(e => e.id === draft.value?.id) || items.value[0], false);
}
async function star(entry) {
  if (busy.value || (draft.value?.id === entry.id && !await canLeave())) return;
  busy.value = true;
  try {
    await toggleFavorite(store, entry);
    if (draft.value?.id === entry.id) edit(items.value.find(e => e.id === entry.id) || items.value[0], false);
  } finally { busy.value = false; }
}
async function toggleMulti() {
  if (!await canLeave()) return;
  multi.value = !multi.value;
  checked.value = [];
  edit(multi.value ? null : items.value[0], false);
}
function check(entry) {
  checked.value = checked.value.includes(entry.id)
    ? checked.value.filter(id => id !== entry.id) : [...checked.value, entry.id];
}

async function change(ids, patch) {
  if (!ids.length || !await canLeave()) return;
  try {
    if (!patch) await confirm({ title: '删除选中的 ' + ids.length + ' 条记录？', okText: '删除', danger: true });
    busy.value = true;
    await store.changeEntries(ids, patch);
    resetSelection();
  } catch (e) { if (e) toast.error('批量修改失败 · ' + e); }
  finally { busy.value = false; }
}
function drop(event, name) {
  const data = event.dataTransfer.getData('application/x-duskterm-commands');
  if (!data || view.value === 'rules') return;
  try {
    const ids = JSON.parse(data);
    if (Array.isArray(ids)) change(items.value.filter(e => ids.includes(e.id)).map(e => e.id), { category: name });
  } catch { /* 忽略非知识库拖放 */ }
}

function beginCategory(name = '') {
  editingCategory.value = name;
  categoryName.value = name;
  nextTick(() => root.value?.querySelector('nav input')?.select());
}
async function commitCategory(remove = false) {
  const old = editingCategory.value;
  const next = remove ? '' : categoryName.value.trim();
  if ((!remove && !next) || old === null || !await canLeave()) return;
  const order = store.categories.slice();
  try {
    if (old && (remove || (old !== next && order.includes(next)))) {
      await confirm({ title: remove ? '移出分类并保留命令？' : '合并到已有分类？',
        content: old + ' → ' + (next || '未分类'), okText: remove ? '移出' : '合并' });
    }
    busy.value = true;
    if (old && old !== next) {
      const ids = store.entries.filter(e => !e.ruleKind && e.category === old).map(e => e.id);
      if (ids.length) await store.changeEntries(ids, { category: next });
    }
    store.setCategoryOrder(old ? order.map(name => name === old ? next : name) : [...order, next]);
    editingCategory.value = null;
    category.value = next;
    view.value = 'all';
    query.value = '';
    resetSelection();
  } catch (e) { if (e) toast.error('分类修改失败 · ' + e); }
  finally { busy.value = false; }
}
function moveCategory(step) {
  const order = store.categories.slice();
  const i = order.indexOf(editingCategory.value);
  if (i < 0 || !order[i + step]) return;
  [order[i], order[i + step]] = [order[i + step], order[i]];
  try { store.setCategoryOrder(order); } catch (e) { toast.error(String(e)); }
}
async function importFile() {
  if (!await canLeave()) return;
  busy.value = true;
  try { await transfer.value.importFile(); }
  finally { busy.value = false; }
}
function handleSearch(value) {
  query.value = value;
  checked.value = [];
  // 搜索期间保留正在编辑的草稿，直到用户主动选择其他记录。
  if (!multi.value && !editor.value?.dirty && !busy.value) edit(items.value[0], false);
}
</script>

<template>
  <section ref="root" tabindex="-1" class="kb-manager" aria-label="管理命令知识库"
    @keydown.ctrl.n.prevent="!previewing && create()" @keydown.ctrl.s.prevent="!previewing && editor?.submit()"
    @keydown.meta.s.prevent="!previewing && editor?.submit()">
    <header class="flex flex-wrap items-center gap-1 border-b px-3 py-2">
      <IconButton v-if="!previewing" class="kb-folders" :icon="Folders" size="sm" aria-label="浏览分类" :active="showFolders" :action="() => showFolders = !showFolders" />
      <strong class="mr-auto text-sm">{{ previewing ? '导入知识库' : '命令知识库' }}</strong>
      <template v-if="!previewing">
        <IconButton :icon="History" size="sm" aria-label="恢复上一版" :disabled="busy" :action="restore" />
        <IconButton :icon="Upload" size="sm" aria-label="导入" :disabled="busy" :action="importFile" />
        <IconButton :icon="Download" size="sm" aria-label="导出全部" :disabled="busy" :action="() => transfer.exportFile()" />
        <IconButton v-if="checked.length || category !== null || query || view !== 'all'" :icon="FileDown" size="sm"
          :aria-label="checked.length ? '导出所选' : '导出当前列表'" :disabled="busy || !items.length"
          :action="() => transfer.exportFile(checked.length ? checked : items.map(e => e.id))" />
        <span class="mx-1 h-3.5 border-l" />
        <IconButton :icon="Plus" size="sm" :aria-label="view === 'rules' ? '新建规则' : '新建命令'" :disabled="busy" :action="() => create()" />
      </template>
      <IconButton :icon="Minimize2" size="sm" aria-label="恢复面板" :action="() => emit('minimize')" />
      <IconButton :icon="X" size="sm" aria-label="关闭知识库" :action="() => emit('close')" />
    </header>
    <div v-show="!previewing" class="kb-columns" :class="{ folders: showFolders, editing: mobileEditor }">
      <nav>
        <button v-for="(label, key) in { all: '全部命令', favorites: '收藏', recent: '最近使用', rules: '安全规则' }"
          :key="key" :aria-pressed="view === key && category === null" @click="navigate(key)">{{ label }}</button>
        <hr class="my-2" />
        <div v-for="name in [...store.categories, '']" :key="name" class="kb-folder"
          @dragover.prevent @drop.prevent="drop($event, name)">
          <button :aria-pressed="category === name" @click="navigate('all', name)">
            <span class="truncate">{{ name || '未分类' }}</span><small>{{ counts.get(name) || 0 }}</small>
          </button>
          <IconButton v-if="name" class="kb-rename" :icon="Pencil" size="sm" :aria-label="'管理分类 ' + name" :action="() => beginCategory(name)" />
        </div>
        <IconButton v-if="editingCategory === null" class="mt-2 ml-1" :icon="FolderPlus" size="sm" aria-label="新建分类" :action="() => beginCategory()" />
        <form v-else class="sticky bottom-0 grid gap-1 bg-secondary py-2" @submit.prevent="commitCategory()">
          <Input v-model="categoryName" aria-label="分类名称" placeholder="分类名称" />
          <div class="flex flex-wrap">
            <template v-if="editingCategory">
              <IconButton :icon="ArrowUp" size="sm" aria-label="上移" :action="() => moveCategory(-1)" />
              <IconButton :icon="ArrowDown" size="sm" aria-label="下移" :action="() => moveCategory(1)" />
              <IconButton :icon="Trash2" size="sm" tone="danger" aria-label="删除分类" :action="() => commitCategory(true)" />
            </template>
            <IconButton :icon="X" size="sm" aria-label="取消" :action="() => editingCategory = null" />
            <IconButton :icon="Check" size="sm" tone="primary" aria-label="保存分类" :disabled="!categoryName.trim() || busy" :action="() => commitCategory()" />
          </div>
        </form>
      </nav>
      <section class="kb-browser">
        <div class="flex gap-1">
          <Input :model-value="query" type="search" placeholder="搜索" aria-label="搜索知识库" @update:model-value="handleSearch" />
          <IconButton :icon="ListChecks" class="shrink-0 self-center" size="sm" aria-label="多选" :active="multi" :action="toggleMulti" />
        </div>
        <div v-if="multi" class="flex flex-wrap items-center gap-2 text-xs">
          <button @click="checked = checked.length === items.length ? [] : items.map(e => e.id)">全选 ({{ checked.length }})</button>
          <template v-if="view !== 'rules'">
            <select v-model="destination" aria-label="目标分类" class="w-24 rounded bg-secondary p-1">
              <option value="">未分类</option><option v-for="name in store.categories" :key="name">{{ name }}</option>
            </select>
            <IconButton :icon="FolderInput" size="sm" aria-label="移动" :disabled="!checked.length || busy" :action="() => change(checked, { category: destination })" />
          </template>
          <IconButton :icon="Trash2" size="sm" tone="danger" aria-label="批量删除" :disabled="!checked.length || busy" :action="() => change(checked, null)" />
        </div>
        <KnowledgeList :items="items" :selected="draft?.id" :checked="multi ? checked : undefined" :draggable="view !== 'rules'"
          @check="check" @select="select" @edit="select" @star="star" @duplicate="create(duplicateEntry($event))" @copy="copyCommand($event.command)" />
      </section>
      <section class="kb-detail">
        <KnowledgeEditor v-if="draft" :key="revision" ref="editor" :entry="draft" @busy="busy = $event"
          @cancel="cancel" @saved="saved" @deleted="resetSelection" />
        <div v-else class="grid h-full place-items-center text-xs text-muted-foreground">{{ multi ? '已选择 ' + checked.length + ' 条' : '暂无条目' }}</div>
      </section>
    </div>
    <KnowledgeTransfer ref="transfer" v-model:previewing="previewing" @imported="resetSelection" />
  </section>
</template>

<style scoped>
.kb-manager { display: flex; flex-direction: column; flex: 1; width: 100%; min-height: 0; overflow: hidden; outline: none; background: var(--app-panel-bg); }
.kb-manager header { flex-shrink: 0; }
.kb-columns { display: grid; grid-template-columns: clamp(152px, 18%, 204px) minmax(230px, 32%) 1fr; grid-template-rows: minmax(0, 1fr); min-height: 0; flex: 1; position: relative; }
.kb-manager :deep(.kb-folders) { display: none; }
nav { overflow: auto; padding: 10px 7px; background: hsl(var(--secondary)); font-size: 12px; }
nav > button:not(.icon-button), .kb-folder > button:not(.icon-button) { display: flex; width: 100%; min-width: 0; gap: 6px; align-items: center; padding: 7px 9px; border-radius: 6px; }
nav button:hover { background: var(--app-btn-hover); }
nav button[aria-pressed=true], .kb-browser :deep(.icon-button[aria-pressed=true]) { background: var(--app-selection-bg); color: var(--app-selection-text); }
.kb-folder { display: flex; align-items: center; }
small { margin-left: auto; color: var(--app-text-muted); font-size: 11px; }
.kb-folder :deep(.kb-rename) { flex-shrink: 0; opacity: 0; }
.kb-folder:hover :deep(.kb-rename), .kb-folder:focus-within :deep(.kb-rename) { opacity: 1; }
.kb-browser { display: flex; flex-direction: column; gap: 10px; min-width: 0; padding: 12px 8px 8px; border-right: 1px solid var(--app-panel-divider); }
.kb-detail { padding: 12px; min-width: 0; }
@media (max-width: 850px) {
  .kb-columns { grid-template-columns: minmax(235px, 40%) 1fr; }
  .kb-manager :deep(.kb-folders) { display: inline-flex; }
  nav { display: none; position: absolute; inset: 0 auto 0 0; width: 200px; z-index: 2; box-shadow: 4px 0 15px #0001; }
  .folders nav { display: block; }
}
@media (max-width: 630px) {
  .kb-columns { display: block; }
  .kb-detail, .editing .kb-browser { display: none; }
  .editing .kb-detail { display: block; }
  .kb-detail, .kb-browser { height: 100%; }
}
</style>
