<script setup>
import { computed, defineAsyncComponent, nextTick, provide, ref, shallowRef, watch } from 'vue';
import { onClickOutside } from '@vueuse/core';
import { ChevronDown, Copy, Maximize2, Pencil, Play, Plus, Search, Send, X } from '@lucide/vue';
import Button from '@/components/ui/button/Button.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import IconButton from '@/components/common/IconButton.vue';
import { toast } from '@/composables/useToast';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { canExecuteKnowledge, parameterNames, resolveTemplate } from '@/utils/knowledgeTemplate';
import { copyCommand, duplicateEntry, toggleFavorite } from './knowledgeActions';
import KnowledgeList from './KnowledgeList.vue';
// 快捷建议只需要参数输入，管理和导入组件留到首次放大再加载。
const KnowledgeManager = defineAsyncComponent(() => import('./KnowledgeManager.vue'));

const props = defineProps({ visible: Boolean, maximized: Boolean, sessionId: String, request: Object });
const emit = defineEmits(['close', 'insert-command', 'execute-command', 'handled', 'maximize']);
const store = useCommandKnowledgeStore();
const search = ref(null);
const query = ref('');
const view = ref('all');
const category = ref(null);
const picker = ref(null);
const picking = ref(false);
const categoryQuery = ref('');
const selectedId = ref('');
const manager = ref(null);
const managerMounted = ref(false);
const pendingEdit = shallowRef(null);
const prompt = shallowRef(null);
const cancelButton = ref(null);

// 在当前面板内确认操作，隐藏面板或切换会话时取消待确认的请求。
function confirm(options) {
  if (prompt.value) return Promise.reject();
  const origin = document.activeElement;
  return new Promise((resolve, reject) => {
    prompt.value = { ...options, finish(accept) {
      prompt.value = null;
      nextTick(() => {
        if (props.visible && origin?.isConnected) origin.focus();
        if (accept) resolve();
        else reject();
      });
    } };
    nextTick(() => cancelButton.value?.focus());
  });
}
provide('knowledgeConfirm', confirm);
watch([() => props.visible, () => props.sessionId, () => props.maximized], () => {
  prompt.value?.finish(false);
});
const params = ref(null);
const values = ref({});
const confirming = ref(false);
const expanded = ref(false);
const terminalEntryId = ref('');
const items = computed(() => {
  const matches = store.search(query.value, { view: view.value, category: category.value });
  // 从终端进入时临时把目标放在首行。搜索、筛选、关闭均恢复原序，不改变知识库排序。
  const target = terminalEntryId.value && store.index.entriesById.get(terminalEntryId.value);
  if (!target || target.ruleKind) return matches;
  return [target, ...matches.filter(entry => entry.id !== target.id)];
});
const selected = computed(() => items.value.find(e => e.id === selectedId.value) || items.value[0]);
const names = computed(() => parameterNames(selected.value));
const resolved = computed(() => resolveTemplate(selected.value, values.value));
const categories = computed(() => store.categories.filter(name => name.toLowerCase().includes(categoryQuery.value.toLowerCase())));

onClickOutside(picker, () => { picking.value = false; });
function setCategory(name) {
  category.value = name;
  picking.value = false;
  search.value?.focus();
}
function togglePicker() {
  categoryQuery.value = '';
  picking.value = !picking.value;
  if (picking.value) nextTick(() => picker.value?.querySelector('input')?.focus());
}

// 参数只属于当前会话，切换目标后须重新填写。
watch(() => props.sessionId, () => { values.value = { ...selected.value?.parameterDefaults }; });
watch(() => selected.value?.id, () => {
  expanded.value = false;
  values.value = { ...selected.value?.parameterDefaults };
}, { immediate: true });
watch([query, view, category], () => {
  terminalEntryId.value = '';
  selectedId.value = '';
}, { flush: 'sync' });

function reveal(entry, fromTerminal = false) {
  if (!entry) return;
  terminalEntryId.value = '';
  if (!items.value.some(e => e.id === entry.id)) {
    query.value = '';
    category.value = null;
    view.value = 'all';
  }
  if (fromTerminal) terminalEntryId.value = entry.id;
  selectedId.value = entry.id;
  values.value = { ...entry.parameterDefaults };
}
function startEdit(entry) {
  if (!store.loaded || props.maximized) return;
  pendingEdit.value = entry || { category: category.value || '' };
  emit('maximize');
}
function focusParameter() {
  const fields = [...(params.value?.querySelectorAll('input') || [])];
  const target = fields.find(field => !field.value.trim()) || fields[0];
  if (!target) return;
  target.focus({ preventScroll: true });
  target.select();
  target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}

// 建议命中时数据已在内存中。先切换选中项，再进行一次 DOM 更新，避免搜索框短暂抢焦点。
watch([() => props.visible, () => props.request], async ([visible, request], [wasVisible], onCleanup) => {
  let stale = false;
  onCleanup(() => { stale = true; });
  if (!visible) {
    picking.value = false;
    terminalEntryId.value = '';
    values.value = { ...selected.value?.parameterDefaults };
    return;
  }
  // 消费请求后父组件会清空 request，不要把参数焦点重新移回搜索框。
  if (wasVisible && !request) return;
  if (!store.loaded) await store.loadEntries();
  if (stale || !props.visible) return;
  if (request) {
    if (request.sessionId === props.sessionId && store.loaded) {
      if (request.entryId) {
        const entry = store.index.entriesById.get(request.entryId);
        if (entry && !entry.ruleKind) {
          picking.value = false;
          reveal(entry, true);
          await nextTick();
          if (stale || request.sessionId !== props.sessionId || !props.visible) return;
          focusParameter();
        }
      } else if (request.command) startEdit({ command: request.command, category: category.value || '' });
    }
    if (!stale) emit('handled');
    return;
  }
  await nextTick();
  if (stale || props.maximized) return;
  search.value?.focus();
  search.value?.select();
}, { immediate: true });

async function send(execute = false) {
  const entry = selected.value;
  if (!entry || !store.loaded || confirming.value || entry.ruleKind) return;
  if (resolved.value.error) return;
  if (resolved.value.missing) return focusParameter();
  const sessionId = props.sessionId;
  if (!sessionId) return toast.info('当前没有可用的终端会话');
  const detail = { id: entry.id, command: resolved.value.command, parameters: { ...values.value } };
  if (execute) {
    if (!canExecuteKnowledge(entry)) return;
    confirming.value = true;
    try {
      await confirm({ title: entry.safetyLevel === 'sensitive' ? '执行敏感命令？' : '执行命令？', content: detail.command, okText: '执行' });
    } catch { return; }
    finally { confirming.value = false; }
    if (!props.visible || props.maximized || sessionId !== props.sessionId || selected.value?.id !== entry.id) return;
    emit('execute-command', { ...detail, securityConfirmed: true });
  } else emit('insert-command', detail);
}
async function activate(entry) {
  selectedId.value = entry.id;
  await nextTick();
  if (names.value.length) focusParameter();
  else send();
}
function handleKeys(event) {
  if (event.isComposing || event.defaultPrevented) return;
  if (prompt.value) {
    if (event.key === 'Escape') {
      prompt.value.finish(false);
      event.preventDefault();
      event.stopPropagation();
    }
    return;
  }
  if (props.maximized) return;
  const ctrl = event.ctrlKey || event.metaKey;
  if (event.key === 'Escape') {
    if (picking.value) setCategory(category.value);
    else emit('close');
  } else if (picking.value) return;
  else if (ctrl && event.key.toLowerCase() === 'n') startEdit();
  else if (event.key === 'F2' && selected.value) startEdit(selected.value);
  else if (event.key === 'Enter' && event.target.tagName === 'INPUT') {
    if (!event.repeat) send(ctrl);
  } else if (['ArrowDown', 'ArrowUp'].includes(event.key) && !params.value?.contains(event.target)) {
    const index = items.value.indexOf(selected.value) + (event.key === 'ArrowDown' ? 1 : -1);
    if (items.value[index]) selectedId.value = items.value[index].id;
    search.value?.focus();
  } else return;
  event.preventDefault();
  event.stopPropagation();
}
async function restore() {
  try {
    await confirm({ title: '恢复上一版知识库？', content: '当前文件会另存到本机。', okText: '恢复' });
    await store.restoreBackup();
    reveal(store.entries.find(e => !e.ruleKind));
    toast.success('知识库已恢复');
  } catch (e) { if (e) toast.error('恢复失败 · ' + e); }
}
watch(() => props.maximized, async (maximized, wasMaximized) => {
  if (maximized) {
    managerMounted.value = true;
    picking.value = false;
  } else if (wasMaximized && props.visible) {
    if (category.value && !store.categories.includes(category.value)) category.value = null;
    await nextTick();
    search.value?.focus();
  }
}, { immediate: true });

// 异步组件首次加载时模板引用会稍后就绪。收起后不处理迟到的编辑请求。
watch([manager, () => props.maximized], ([instance, maximized]) => {
  if (!maximized) pendingEdit.value = null;
  else if (instance) {
    instance.open(pendingEdit.value, selected.value);
    pendingEdit.value = null;
  }
}, { flush: 'post' });
</script>

<template>
  <aside class="command-knowledge-panel" aria-label="命令知识库" data-knowledge @keydown="handleKeys">
    <div v-if="prompt" class="kb-prompt" role="alert">
      <strong>{{ prompt.title }}</strong>
      <pre v-if="prompt.content">{{ prompt.content }}</pre>
      <div class="flex justify-end gap-2">
        <button ref="cancelButton" class="rounded px-3 hover:bg-accent" @click="prompt.finish(false)">取消</button>
        <Button size="sm" :variant="prompt.danger ? 'destructive' : 'default'" @click="prompt.finish(true)">{{ prompt.okText }}</Button>
      </div>
    </div>
    <KnowledgeManager v-if="managerMounted" v-show="maximized" ref="manager" :inert="!!prompt"
      @minimize="emit('maximize')" @close="emit('close')" @saved="reveal" @restored="reveal" />
    <section v-show="!maximized" class="kb-quick" :inert="!!prompt">
      <div class="flex items-center gap-0.5">
        <label class="kb-search">
          <Search class="size-3.5 shrink-0 text-muted-foreground" />
          <input ref="search" v-model="query" aria-label="搜索命令" placeholder="搜索命令" type="search" />
        </label>
        <IconButton :icon="Plus" size="sm" aria-label="新增命令" :disabled="!store.loaded" :action="() => startEdit()" />
        <IconButton :icon="Maximize2" size="sm" aria-label="工作区内最大化" :disabled="!store.loaded" :action="() => emit('maximize')" />
        <IconButton :icon="X" size="sm" aria-label="关闭知识库" :action="() => emit('close')" />
      </div>
      <div class="kb-tabs">
        <button v-for="(label, key) in { all: '全部', favorites: '收藏', recent: '最近' }" :key="key"
          :aria-pressed="view === key" @click="view = key">{{ label }}</button>
        <div ref="picker" class="ml-auto min-w-0">
          <button class="flex max-w-full items-center" aria-label="筛选分类" :aria-expanded="picking" @click="togglePicker">
            <span class="truncate">{{ category === null ? '分类' : category || '未分类' }}</span><ChevronDown class="size-3.5 shrink-0" />
          </button>
          <div v-if="picking" class="kb-picker">
            <input v-model="categoryQuery" type="search" placeholder="查找分类" aria-label="查找分类" />
            <button :aria-pressed="category === null" @click="setCategory(null)">全部分类</button>
            <button v-for="name in categories" :key="name" :aria-pressed="category === name" @click="setCategory(name)">{{ name }}</button>
            <button :aria-pressed="category === ''" @click="setCategory('')">未分类</button>
          </div>
        </div>
      </div>
      <div v-if="store.lastError || store.loading" class="m-auto grid gap-3 p-2 text-xs">
        {{ store.loading ? '正在加载…' : store.lastError }}
        <div v-if="!store.loading" class="flex flex-wrap gap-2">
          <Button size="sm" @click="store.loadEntries({ force: true })">重试</Button>
          <Button size="sm" variant="outline" @click="restore">恢复上一版</Button>
        </div>
      </div>
      <template v-else>
        <KnowledgeList quick :items="items" :selected="selected?.id" :empty="store.entries.length ? '没有匹配的命令' : '知识库为空'"
          @select="selectedId = $event.id" @activate="activate" @star="toggleFavorite(store, $event)"
          @edit="startEdit" @duplicate="startEdit(duplicateEntry($event))" @copy="copyCommand($event.command)" />
        <footer v-if="selected">
          <div ref="params" class="kb-params">
            <button v-if="names.length || selected.command.length > 38 || selected.command.includes('\n')" class="kb-preview"
              :class="{ expanded }" @click="expanded = !expanded">{{ resolved.command }}</button>
            <label v-for="name in names" :key="name">
              <TooltipHint :text="name"><span class="truncate">{{ name }}</span></TooltipHint>
              <input v-model="values[name]" :aria-label="name" spellcheck="false" autocomplete="off"
                :inputmode="/(^|_)port$/.test(name) ? 'numeric' : 'text'" />
            </label>
            <p v-if="resolved.error" class="text-xs text-destructive">{{ resolved.error }}</p>
          </div>
          <div class="flex flex-wrap items-center justify-end gap-1">
            <span v-if="selected.safetyLevel !== 'normal'" class="mr-auto text-xs text-destructive">{{ selected.safetyLevel === 'dangerous' ? '高危' : '敏感' }}</span>
            <IconButton :icon="Pencil" size="sm" tooltip-side="top" aria-label="编辑命令" :action="() => startEdit(selected)" />
            <IconButton :icon="Copy" size="sm" tooltip-side="top" aria-label="复制命令" :action="() => copyCommand(resolved.command)" />
            <IconButton v-if="canExecuteKnowledge(selected)" :icon="Play" size="sm" tooltip-side="top" aria-label="确认后执行"
              :disabled="!resolved.ready || confirming" :action="() => send(true)" />
            <IconButton :icon="Send" size="sm" tone="primary" tooltip-side="top" aria-label="填入终端（不执行）"
              :disabled="!!resolved.error || confirming" :action="() => send()" />
          </div>
        </footer>
      </template>
    </section>
  </aside>
</template>

<style scoped>
.command-knowledge-panel, .kb-quick { display: flex; flex-direction: column; width: 100%; height: 100%; min-width: 0; min-height: 0; color: var(--app-text); font-size: 12px; overflow: hidden; }
.kb-quick :deep(.icon-button) { flex-shrink: 0; }
.kb-quick { gap: 7px; padding: 8px; }
.kb-prompt { display: grid; gap: 6px; background: hsl(var(--secondary)); padding: 10px 14px; border-bottom: 1px solid var(--app-panel-divider); max-height: 60%; overflow: auto; flex: none; }
.kb-prompt pre { white-space: pre-wrap; overflow-wrap: anywhere; user-select: text; }
input, .kb-search { background: var(--app-input-bg); border: 1px solid var(--app-input-border); height: 30px; padding: 0 8px; border-radius: 8px; min-width: 0; width: 100%; outline: none; }
input:focus, .kb-search:focus-within { box-shadow: var(--app-focus-shadow); border-color: var(--app-focus-border); }
.kb-search { display: flex; gap: 6px; align-items: center; margin-right: 4px; }
.kb-search input { height: 100%; padding: 0; background: none; border: 0; box-shadow: none; }
.kb-tabs { position: relative; display: flex; align-items: center; gap: 2px; padding-bottom: 6px; border-bottom: 1px solid var(--app-panel-divider); }
.kb-tabs button { padding: 4px 7px; color: var(--app-text-muted); border-radius: 6px; flex-shrink: 0; }
.kb-tabs button:hover { background: var(--app-btn-hover); }
.kb-tabs [aria-pressed=true] { color: var(--app-selection-text); font-weight: 600; background: var(--app-selection-bg); }
.kb-picker { position: absolute; right: 0; top: 100%; z-index: 2; padding: 6px; width: min(220px, 100%); max-height: min(270px, 54vh); overflow: auto; border-radius: 9px; background: hsl(var(--popover)); border: 1px solid var(--app-panel-border); box-shadow: 0 6px 24px #0002; }
.kb-picker button { width: 100%; text-align: left; overflow-wrap: anywhere; }
footer { display: flex; flex-direction: column; gap: 7px; max-height: 46%; min-height: 0; flex: none; border-top: 1px solid var(--app-panel-divider); padding-top: 6px; }
.kb-params { overflow: auto; min-height: 0; }
.kb-params:empty { display: none; }
.kb-params label { display: grid; grid-template-columns: minmax(0, 28%) 1fr; align-items: center; gap: 8px; margin: 5px 2px; font-family: var(--font-mono); }
.kb-preview { text-align: left; display: block; width: 100%; font: 12px/1.55 var(--font-mono); user-select: text; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.kb-preview.expanded { white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
