<script setup>
import { computed, ref, watch } from 'vue';
import { Code2, Folder, List, Lock, Pin } from '@lucide/vue';
import Input from '@/components/ui/input/Input.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import { sortSessionsByHost } from '@/utils/sessionSort';

const props = defineProps({
  modelValue: { type: String, default: '' },
  sessions: { type: Array, default: () => [] },
  groupOrder: { type: Array, default: () => [] },
  groupPrefs: { type: Object, default: () => ({}) },
  expandedGroups: { type: Array, default: () => [] },
  allowAll: Boolean,
});
const emit = defineEmits(['update:modelValue', 'update:expandedGroups']);

const search = ref('');
const collapsedWhileSearching = ref(new Set());
const keyword = computed(() => search.value.trim().toLowerCase());
const validSessions = computed(() => sortSessionsByHost(props.sessions.filter((session) =>
  typeof session?.id === 'string' && session.id.trim())));
const visibleSessions = computed(() => validSessions.value.filter((session) => [
  session.name, session.host, session.username, session.group,
].join(' ').toLowerCase().includes(keyword.value)));

const groupPaths = (value) => String(value || '').split('/').map((part) => part.trim()).filter(Boolean);
const fullGroupName = (session) => groupPaths(session.group).join('/');
const ungroupedKey = 'ungrouped';
const groupKey = (path) => 'group:' + path;
const getSessionName = (session) => session.name || `${session.username || 'user'}@${session.host || 'host'}`;

function createGroup(title, path, key = groupKey(path)) {
  return { title, path, key, groups: new Map(), sessions: [] };
}

const tree = computed(() => {
  const root = createGroup('', '');
  const groups = new Map();
  for (const session of visibleSessions.value) {
    const path = fullGroupName(session);
    if (!groups.has(path)) groups.set(path, []);
    groups.get(path).push(session);
  }

  if (groups.has('')) {
    const ungrouped = createGroup('未分组', '', ungroupedKey);
    ungrouped.sessions = groups.get('');
    root.groups.set(ungrouped.key, ungrouped);
    groups.delete('');
  }

  const existing = [...groups.keys()].sort((a, b) => a.localeCompare(b, 'zh-CN'));
  const ordered = [...props.groupOrder.filter((path) => groups.has(path)),
    ...existing.filter((path) => !props.groupOrder.includes(path))];
  const paths = [...ordered.filter((path) => props.groupPrefs[path]?.pinned),
    ...ordered.filter((path) => !props.groupPrefs[path]?.pinned)];

  for (const path of paths) {
    let parent = root;
    let fullPath = '';
    for (const part of groupPaths(path)) {
      fullPath = fullPath ? fullPath + '/' + part : part;
      const key = groupKey(fullPath);
      if (!parent.groups.has(key)) parent.groups.set(key, createGroup(part, fullPath));
      parent = parent.groups.get(key);
    }
    parent.sessions.push(...groups.get(path));
  }
  return root;
});

const selectedGroupKeys = computed(() => {
  const session = validSessions.value.find((item) => item.id === props.modelValue);
  if (!session) return [];
  const parts = groupPaths(session.group);
  return parts.length ? parts.map((_, index) => groupKey(parts.slice(0, index + 1).join('/'))) : [ungroupedKey];
});

watch(selectedGroupKeys, (keys) => {
  if (keys.some((key) => !props.expandedGroups.includes(key))) {
    emit('update:expandedGroups', [...new Set([...props.expandedGroups, ...keys])]);
  }
}, { immediate: true });
watch(keyword, () => { collapsedWhileSearching.value = new Set(); });

function isExpanded(key) {
  return keyword.value ? !collapsedWhileSearching.value.has(key) : props.expandedGroups.includes(key);
}

function toggleGroup(key) {
  if (keyword.value) {
    const next = new Set(collapsedWhileSearching.value);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    collapsedWhileSearching.value = next;
  } else {
    const next = new Set(props.expandedGroups);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    emit('update:expandedGroups', [...next]);
  }
}

const rows = computed(() => {
  const result = [];
  function walk(node, depth) {
    for (const group of node.groups.values()) {
      result.push({ type: 'group', key: group.key, depth, group });
      if (isExpanded(group.key)) walk(group, depth + 1);
    }
    for (const session of node.sessions) result.push({ type: 'session', key: 'session:' + session.id, depth, session });
  }
  walk(tree.value, 0);
  return result;
});
</script>

<template>
  <div class="tunnel-session-tree">
    <div class="tunnel-tree-search">
      <Input v-model="search" size="sm" placeholder="搜索会话、主机、分组…" aria-label="搜索会话" />
    </div>
    <div class="tunnel-tree-viewport" aria-label="SSH 会话">
      <button v-if="allowAll" type="button" class="tunnel-tree-row" :aria-pressed="modelValue === ''"
        @click="emit('update:modelValue', '')">
        <span class="tunnel-tree-arrow" aria-hidden="true" />
        <List class="tunnel-tree-icon" :size="16" />
        <span class="tunnel-tree-name">全部会话</span>
      </button>
      <template v-for="row in rows" :key="row.key">
        <button v-if="row.type === 'group'" type="button" class="tunnel-tree-row"
          :style="{ paddingLeft: (row.depth * 16 + 4) + 'px' }"
          :aria-expanded="isExpanded(row.group.key)" @click="toggleGroup(row.group.key)">
          <span class="tunnel-tree-arrow" :class="{ expanded: isExpanded(row.group.key) }" aria-hidden="true">▶</span>
          <Folder class="tunnel-tree-icon" :size="16" />
          <span class="tunnel-tree-name">{{ row.group.title }}</span>
          <Lock v-if="groupPrefs[row.group.path]?.locked" :size="13" class="tunnel-tree-meta-icon" />
          <Pin v-if="groupPrefs[row.group.path]?.pinned" :size="13" class="tunnel-tree-meta-icon" />
        </button>
        <TooltipHint v-else :text="getSessionName(row.session) + ' · ' + (row.session.host || 'SSH')" side="right">
          <button type="button" class="tunnel-tree-row"
            :style="{ paddingLeft: (row.depth * 16 + 4) + 'px' }"
            :aria-pressed="modelValue === row.session.id"
            @click="emit('update:modelValue', row.session.id)">
            <span class="tunnel-tree-arrow" aria-hidden="true" />
            <Code2 class="tunnel-tree-icon" :size="16" />
            <span class="tunnel-tree-name">{{ getSessionName(row.session) }}</span>
            <span v-if="row.session.host && row.session.name !== row.session.host" class="tunnel-tree-meta">({{ row.session.host }})</span>
          </button>
        </TooltipHint>
      </template>
      <p v-if="!visibleSessions.length" class="tunnel-tree-empty">
        {{ keyword ? '没有匹配的会话' : '还没有已保存的 SSH 会话' }}
      </p>
    </div>
  </div>
</template>

<style scoped>
.tunnel-session-tree { display: flex; flex: 1; min-width: 0; min-height: 0; flex-direction: column; overflow: hidden; }
.tunnel-tree-search { flex-shrink: 0; padding: 6px 4px; }
.tunnel-tree-viewport { flex: 1; min-height: 0; overflow-y: auto; overflow-x: hidden; scrollbar-width: thin; scrollbar-color: var(--scrollbar-thumb-default) transparent; }
.tunnel-tree-row { display: flex; width: 100%; height: 34px; align-items: center; gap: 2px; padding: 0 6px 0 4px; border: 1px solid transparent; background: transparent; text-align: left; color: var(--app-text); font-family: var(--app-font-family); font-size: var(--app-font-size); cursor: pointer; }
.tunnel-tree-row:hover { background: var(--app-btn-hover); }
.tunnel-tree-row[aria-pressed="true"] { background: var(--app-selection-bg); box-shadow: inset 2px 0 var(--color-primary); }
.tunnel-tree-row:focus-visible { outline: 1px solid var(--app-focus-border); outline-offset: -1px; }
.tunnel-tree-arrow { display: inline-flex; flex-shrink: 0; width: 16px; height: 16px; align-items: center; justify-content: center; font-size: 8px; color: var(--app-text-muted); transition: transform .15s; }
.tunnel-tree-arrow.expanded { transform: rotate(90deg); }
.tunnel-tree-icon { flex-shrink: 0; margin-right: 5px; }
.tunnel-tree-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tunnel-tree-meta { flex: 1 1 0; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--app-text-muted); font-size: .9em; margin-left: 5px; }
.tunnel-tree-meta-icon { flex-shrink: 0; color: var(--app-text-muted); margin-left: 4px; }
.tunnel-tree-empty { margin: 12px 6px; color: var(--app-text-secondary); font-size: var(--app-font-caption-size); }
</style>
