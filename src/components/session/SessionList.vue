<script setup>
import ContextMenu from '@/components/ui/context-menu/ContextMenu.vue';
import ContextMenuContent from '@/components/ui/context-menu/ContextMenuContent.vue';
import ContextMenuItem from '@/components/ui/context-menu/ContextMenuItem.vue';
import ContextMenuSeparator from '@/components/ui/context-menu/ContextMenuSeparator.vue';
import ContextMenuTrigger from '@/components/ui/context-menu/ContextMenuTrigger.vue';
import Input from '@/components/ui/input/Input.vue';
import { confirm } from '@/composables/useConfirm';
import { toast } from '@/composables/useToast';
import {
  Code2,
  Database,
  Download,
  Folder,
  Lock,
  GripVertical,
  Pin,
  Plus,
  Server,
  Upload,
  X,
  Usb
} from '@lucide/vue';
import { open, save } from '@tauri-apps/plugin-dialog';
import { v4 as uuidv4 } from 'uuid';
import { computed, h, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { useVirtualList } from '@/composables/useVirtualList';
import { useSshStore } from '@/stores/ssh';
import { isRedisProfile, useRedisStore } from '@/stores/redis';
import { invokeCommand } from '@/utils/ipc';
import { loadPreference, savePreference } from '@/utils/preferences';
import { sortSessionsByHost } from '@/utils/sessionSort';
import IconButton from '@/components/common/IconButton.vue';
import { TooltipHint } from '@/components/ui/tooltip';

const props = defineProps({
  width: {
    type: [String, Number],
    default: '100%'
  }
});
const emit = defineEmits(['open-create', 'open-edit', 'close']);

const sshStore = useSshStore();
const redisStore = useRedisStore();

const connectSavedSession = (id) => {
  const profile = sshStore.savedSessions.find(session => session.id === id);
  if (isRedisProfile(profile)) redisStore.open(profile);
  else void sshStore.connectStoredSession(id);
};
const savedExpandedKeys = loadPreference('sessionList').expandedGroupKeys;
const expandedKeys = ref(Array.isArray(savedExpandedKeys)
  ? [...new Set(savedExpandedKeys.filter((key) => typeof key === 'string' && key.startsWith('group-')))]
  : []);
const searchKeyword = ref('');
const panelContentRef = ref(null);
const localShellProfiles = ref([]);
const localShellPlatform = ref('');
const openingLocalProfileId = ref('');
let resizeObserver = null;

const panelWidthStyle = computed(() => {
  if (props.width === undefined || props.width === null) {
    return { width: '100%' };
  }

  if (typeof props.width === 'number') {
    return { width: `${props.width}px` };
  }

  return { width: String(props.width) };
});

const normalizedKeyword = computed(() => searchKeyword.value.trim().toLowerCase());
// 搜索期间的展开操作不覆盖普通浏览时的分组状态。
const searchExpandedKeys = ref([]);
const activeExpandedKeys = computed(() => normalizedKeyword.value ? searchExpandedKeys.value : expandedKeys.value);
const localShellButtons = computed(() => {
  if (localShellPlatform.value === 'windows') {
    return localShellProfiles.value.filter((profile) => ['powershell', 'cmd'].includes(profile.id));
  }
  return localShellProfiles.value.slice(0, 1);
});

const loadLocalShellProfiles = async () => {
  try {
    const result = await invokeCommand('list_local_shell_profiles');
    localShellPlatform.value = String(result?.platform || '');
    localShellProfiles.value = Array.isArray(result?.profiles) ? result.profiles : [];
  } catch (error) {
    localShellProfiles.value = [];
    console.error('Failed to load local shell profiles:', error);
  }
};

const openLocalShell = async (profile) => {
  if (!profile?.id || openingLocalProfileId.value) return;
  openingLocalProfileId.value = profile.id;
  try {
    await sshStore.openLocalTerminal(profile);
  } finally {
    openingLocalProfileId.value = '';
  }
};

const getProtocol = (session) => String(session?.protocol || 'ssh').toLowerCase();

const getSessionIcon = (session) => {
  switch (getProtocol(session)) {
    case 'redis':
      return Database;
    case 'telnet':
      return Server;
    case 'serial':
      return Usb;
    default:
      return Code2;
  }
};

const getSessionMeta = (session) => {
  switch (getProtocol(session)) {
    case 'redis':
      return session?.host ? `${session.host}:${session.port || 6379}` : 'Redis';
    case 'serial':
      return session?.serial_path || '串口';
    case 'telnet':
      return session?.host ? `${session.host}:${session.port || 23}` : 'Telnet';
    case 'local':
      return session?.local_shell_name || (session?.local_profile === 'cmd' ? 'CMD' : 'PowerShell');
    default:
      return session?.host || 'SSH';
  }
};

const sortedSessions = computed(() => sortSessionsByHost(sshStore.savedSessions));

const sessionSearchIndex = computed(() => sortedSessions.value.map((session) => {
  const searchText = [
    session?.name,
    session?.host,
    session?.username,
    session?.group,
    session?.serial_path,
    session?.protocol || 'ssh'
  ]
    .map((value) => String(value || '').toLowerCase())
    .join('\u0000');

  return {
    session,
    searchText
  };
}));

const filteredSessions = computed(() => {
  const kw = normalizedKeyword.value;
  if (!kw) return sortedSessions.value;
  return sessionSearchIndex.value
    .filter(({ searchText }) => searchText.includes(kw))
    .map(({ session }) => session);
});

const treeData = computed(() => {
  const list = filteredSessions.value;
  const groups = {};
  const ungrouped = [];

  list.forEach(s => {
    if (s.group && s.group.trim() !== '') {
      if (!groups[s.group]) groups[s.group] = [];
      groups[s.group].push(s);
    } else {
      ungrouped.push(s);
    }
  });

  const treeNodes = [];

  const order = (sshStore.groupOrder || []).filter(Boolean);
  const existing = Object.keys(groups).sort();
  const baseGroups = [...order.filter(g => existing.includes(g)), ...existing.filter(g => !order.includes(g))];
  const prefs = sshStore.groupPrefs || {};
  const pinnedGroups = baseGroups.filter(g => prefs[g]?.pinned);
  const normalGroups = baseGroups.filter(g => !prefs[g]?.pinned);
  const orderedGroups = [...pinnedGroups, ...normalGroups];

  if (ungrouped.length > 0 || !normalizedKeyword.value) {
    treeNodes.push({
      title: '未分组',
      key: 'group-__ungrouped__',
      icon: () => h(Folder),
      selectable: false,
      isLeaf: false,
      groupName: '',
      children: ungrouped.map(s => ({
        title: s.name,
        key: s.id,
        icon: () => h(getSessionIcon(s)),
        isLeaf: true,
        data: s
      }))
    });
  }

  const rootMap = new Map();
  const ensureRoot = (part, fullPath) => {
    if (!rootMap.has(part)) {
      const locked = !!prefs[fullPath]?.locked;
      const pinned = !!prefs[fullPath]?.pinned;
      const node = {
        title: part,
        key: 'group-' + fullPath,
        icon: () => h(Folder),
        selectable: false,
        isLeaf: false,
        data: { groupName: fullPath, draggable: !locked, locked, pinned },
        children: []
      };
      node.__childMap = new Map();
      rootMap.set(part, node);
      treeNodes.push(node);
    }
    return rootMap.get(part);
  };

  const ensureChild = (parentNode, part, fullPath) => {
    const map = parentNode.__childMap || (parentNode.__childMap = new Map());
    if (!map.has(part)) {
      const locked = !!prefs[fullPath]?.locked;
      const pinned = !!prefs[fullPath]?.pinned;
      const node = {
        title: part,
        key: 'group-' + fullPath,
        icon: () => h(Folder),
        selectable: false,
        isLeaf: false,
        data: { groupName: fullPath, draggable: !locked, locked, pinned },
        children: []
      };
      node.__childMap = new Map();
      map.set(part, node);
      parentNode.children.push(node);
    }
    return map.get(part);
  };

  orderedGroups.forEach(groupName => {
    const parts = String(groupName).split('/').filter(Boolean);
    if (parts.length === 0) return;

    let currentNode = null;
    let fullPath = '';

    parts.forEach((part, index) => {
      fullPath = fullPath ? `${fullPath}/${part}` : part;
      currentNode = currentNode ? ensureChild(currentNode, part, fullPath) : ensureRoot(part, fullPath);

      if (index === parts.length - 1) {
        const leafSessions = (groups[groupName] || []);
        if (leafSessions.length === 0 && normalizedKeyword.value) return;
        currentNode.children.push(
          ...leafSessions.map(s => ({
            title: s.name,
            key: s.id,
            icon: () => h(getSessionIcon(s)),
            isLeaf: true,
            data: s
          }))
        );
      }
    });
  });

  return treeNodes;
});

watch(treeData, (nodes) => {
  const keys = [];
  if (normalizedKeyword.value) {
    const collectGroups = (items) => {
      for (const node of items) {
        if (node.isLeaf) continue;
        keys.push(node.key);
        if (node.children) collectGroups(node.children);
      }
    };
    collectGroups(nodes);
  }
  searchExpandedKeys.value = keys;
});

// Flatten treeData into visible items using the current browsing/search state.
const flatList = computed(() => {
  const result = [];
  const expanded = new Set(activeExpandedKeys.value);
  const walk = (nodes, depth) => {
    for (const node of nodes) {
      const key = node.key;
      result.push({ ...node, _depth: depth, _isGroup: !node.isLeaf });
      if (node.children && node.children.length > 0 && expanded.has(key)) {
        walk(node.children, depth + 1);
      }
    }
  };
  walk(treeData.value, 0);
  return result;
});

// Virtual scroll
const viewportRef = ref(null);
const { visibleItems, totalHeight, translateY, onScroll: onVirtualScroll, setViewportHeight, resetScroll } = useVirtualList({
  items: flatList,
  rowHeight: 34,
});
watch(normalizedKeyword, () => {
  resetScroll();
  if (viewportRef.value) viewportRef.value.scrollTop = 0;
});
const contextMenuNode = ref(null);
const selectedNodeKey = ref('');

function handleTreeKeydown(event) {
  if (event.isComposing || event.target instanceof HTMLInputElement) return;
  const items = flatList.value;
  if (!items.length) return;
  let index = Math.max(0, items.findIndex((item) => item.key === selectedNodeKey.value));
  const current = items[index];
  if (event.key === 'ArrowDown') index = Math.min(items.length - 1, index + 1);
  else if (event.key === 'ArrowUp') index = Math.max(0, index - 1);
  else if (event.key === 'Home') index = 0;
  else if (event.key === 'End') index = items.length - 1;
  else if (event.key === 'Enter') {
    if (current.isLeaf) connectSavedSession(current.key);
    else toggleGroup(current.key);
  } else if (event.key === 'ArrowRight' && current._isGroup) {
    if (!activeExpandedKeys.value.includes(current.key)) toggleGroup(current.key);
    else index = Math.min(items.length - 1, index + 1);
  } else if (event.key === 'ArrowLeft') {
    if (current._isGroup && activeExpandedKeys.value.includes(current.key)) toggleGroup(current.key);
    else {
      for (let parent = index - 1; parent >= 0; parent--) {
        if (items[parent]._depth < current._depth) { index = parent; break; }
      }
    }
  } else return;
  event.preventDefault();
  event.stopPropagation();
  selectedNodeKey.value = items[index]?.key || '';
  const viewport = viewportRef.value;
  if (viewport) {
    const top = index * 34;
    if (top < viewport.scrollTop) viewport.scrollTop = top;
    else if (top + 34 > viewport.scrollTop + viewport.clientHeight) viewport.scrollTop = top + 34 - viewport.clientHeight;
  }
}

function prepareContextMenu(event) {
  const row = event.target instanceof Element
    ? event.target.closest('[data-session-context-key]')
    : null;
  const key = row?.getAttribute('data-session-context-key') || '';
  contextMenuNode.value = visibleItems.value.find(item => item.key === key) || null;
  if (!contextMenuNode.value) event.preventDefault();
}

// Drag reorder for groups only
const draggingGroupName = ref('');
const dragOverGroupName = ref('');
let groupDragPointerId = null;

const parentGroupPath = (name) => String(name || '').split('/').slice(0, -1).join('/');
const isSiblingGroup = (source, target) => (
  !!source && !!target && source !== target && parentGroupPath(source) === parentGroupPath(target)
);

const onGroupPointerMove = (e) => {
  if (groupDragPointerId !== e.pointerId || !draggingGroupName.value) return;
  const row = document.elementFromPoint(e.clientX, e.clientY)?.closest?.('.tree-row[data-group-name]');
  const targetGroupName = row?.dataset?.groupName || '';
  dragOverGroupName.value = isSiblingGroup(draggingGroupName.value, targetGroupName)
    ? targetGroupName
    : '';
};

const cleanupGroupPointerDrag = () => {
  window.removeEventListener('pointermove', onGroupPointerMove);
  window.removeEventListener('pointerup', onGroupPointerUp);
  window.removeEventListener('pointercancel', cleanupGroupPointerDrag);
  groupDragPointerId = null;
  draggingGroupName.value = '';
  dragOverGroupName.value = '';
};

const onGroupPointerUp = (e) => {
  if (groupDragPointerId !== e.pointerId) return;
  const targetGroupName = dragOverGroupName.value;
  if (targetGroupName) onGroupDrop(targetGroupName);
  cleanupGroupPointerDrag();
};

const onGroupPointerDown = (groupName, e) => {
  if (!groupName || e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  draggingGroupName.value = groupName;
  groupDragPointerId = e.pointerId;
  window.addEventListener('pointermove', onGroupPointerMove);
  window.addEventListener('pointerup', onGroupPointerUp);
  window.addEventListener('pointercancel', cleanupGroupPointerDrag);
};

const onGroupDrop = (targetGroupName) => {
  const src = draggingGroupName.value;
  if (!src || src === targetGroupName) { draggingGroupName.value = ''; dragOverGroupName.value = ''; return; }
  if (!isSiblingGroup(src, targetGroupName)) {
    draggingGroupName.value = '';
    dragOverGroupName.value = '';
    return;
  }
  const order = (sshStore.groupOrder || []).filter(Boolean);
  const allGroups = [...new Set((sshStore.savedSessions || []).map(s => s.group).filter(Boolean))];
  const base = [...order.filter(g => allGroups.includes(g)), ...allGroups.filter(g => !order.includes(g))];
  const belongsToGroup = (groupName, directoryName) => (
    groupName === directoryName || groupName.startsWith(`${directoryName}/`)
  );
  const sourceBlock = base.filter(groupName => belongsToGroup(groupName, src));
  const targetBlock = base.filter(groupName => belongsToGroup(groupName, targetGroupName));
  if (!sourceBlock.length || !targetBlock.length) {
    draggingGroupName.value = '';
    dragOverGroupName.value = '';
    return;
  }
  const sourceSet = new Set(sourceBlock);
  const next = base.filter(groupName => !sourceSet.has(groupName));
  const targetIdx = next.indexOf(targetBlock[0]);
  if (targetIdx === -1) {
    draggingGroupName.value = '';
    dragOverGroupName.value = '';
    return;
  }
  next.splice(targetIdx, 0, ...sourceBlock);
  sshStore.setGroupOrder(next);
  draggingGroupName.value = '';
  dragOverGroupName.value = '';
};

const onCtxMenuClick = (action, node) => {
  if (!node) return;
  if (action === 'connect') connectSavedSession(node.key);
  else if (action === 'edit') emit('open-edit', node.data);
  else if (action === 'duplicate') duplicateSession(node.data);
  else if (action === 'delete') handleDelete(node.key);
  else if (action === 'rename') startRenameGroup(node.key, node.data.groupName);
  else if (action === 'pin') togglePinned(node.data.groupName);
  else if (action === 'lock') toggleLocked(node.data.groupName);
  else if (action === 'delete-group') handleRemoveGroup(node.data.groupName);
};

const handleDelete = (id) => {
  confirm({
    title: '确认删除',
    content: '确定要删除这个会话吗？此操作不可撤销。',
    okText: '删除',
    cancelText: '取消',
    onOk() {
      sshStore.deleteSessionFromStorage(id);
    }
  });
};

const duplicateSession = async (session) => {
  if (!session?.id) return;
  try {
    if (isRedisProfile(session)) {
      const host = session.host || 'unknown';
      const count = (sshStore.savedSessions || []).filter(item => item.host === host).length;
      await invokeCommand('redis_duplicate_profile', { sourceId: session.id, name: `${host} (${count + 1})` });
      await sshStore.loadSavedSessions({ force: true });
      toast.success('会话已复制');
      return;
    }
    const decrypted = await invokeCommand('get_decrypted_session', { id: session.id });
    const host = decrypted.host || 'unknown';
    // Count existing sessions with the same IP to generate suffix (1), (2)...
    const sameHostCount = (sshStore.savedSessions || []).filter(s => s.host === host).length;
    const clone = {
      ...decrypted,
      id: uuidv4(),
      name: `${host} (${sameHostCount + 1})`,
      last_connected: null,
      local_forward: null,
      remote_forward: null,
      login_script: null,
      remarks: null,
    };
    await invokeCommand('save_session', { session: clone });
    await sshStore.loadSavedSessions({ force: true });
    toast.success('会话已复制，请在编辑中修改 IP');
  } catch (e) {
    toast.error(`复制失败: ${e}`);
  }
};

const splitTitle = (text) => {
  const kw = normalizedKeyword.value;
  if (!kw) return [{ text, match: false }];
  const lower = text.toLowerCase();
  const idx = lower.indexOf(kw);
  if (idx === -1) return [{ text, match: false }];
  return [
    { text: text.slice(0, idx), match: false },
    { text: text.slice(idx, idx + kw.length), match: true },
    { text: text.slice(idx + kw.length), match: false }
  ];
};

onMounted(() => {
  void loadLocalShellProfiles();
  resizeObserver = new ResizeObserver(() => {
    if (viewportRef.value) {
      setViewportHeight(viewportRef.value.clientHeight);
    }
  });
  if (panelContentRef.value) resizeObserver.observe(panelContentRef.value);
});

onUnmounted(() => {
  cleanupGroupPointerDrag();
  if (resizeObserver) resizeObserver.disconnect();
});

const togglePinned = (groupName) => {
  const prefs = sshStore.groupPrefs || {};
  const current = !!prefs[groupName]?.pinned;
  sshStore.setGroupPinned(groupName, !current);
};

const toggleLocked = (groupName) => {
  const prefs = sshStore.groupPrefs || {};
  const current = !!prefs[groupName]?.locked;
  sshStore.setGroupLocked(groupName, !current);
};

const handleRemoveGroup = (groupName) => {
  confirm({
    title: '删除分组',
    content: `分组下的会话将移到“未分组”。确认删除 ${groupName} 吗？`,
    okText: '确认',
    cancelText: '取消',
    onOk() {
      return sshStore.removeGroup(groupName);
    }
  });
};

// --- Renaming Logic ---
const editingNodeKey = ref(null);
const editingName = ref('');
const editingOldName = ref('');
const renameInputRef = ref(null);
const isRenaming = ref(false);

const startRenameGroup = (nodeKey, groupName) => {
  // 模拟点击 body 关闭可能存在的 Dropdown
  document.body.click();

  // 延时执行，确保 Dropdown 有时间完成关闭动作，避免 DOM 瞬间变化导致 Dropdown 状态卡住
  setTimeout(() => {
    editingNodeKey.value = nodeKey;
    editingOldName.value = groupName;
    editingName.value = groupName;
    nextTick(() => {
      if (renameInputRef.value) {
        renameInputRef.value.focus();
        renameInputRef.value.select();
      }
    });
  }, 0);
};

const confirmRename = async () => {
  if (!editingNodeKey.value || isRenaming.value) return;
  isRenaming.value = true;

  try {
    const newName = editingName.value.trim();
    const oldName = editingOldName.value;

    if (newName && newName !== oldName) {
      await sshStore.renameGroup(oldName, newName);
    }
    cancelRename();
  } finally {
    isRenaming.value = false;
  }
};

const cancelRename = () => {
  editingNodeKey.value = null;
  editingName.value = '';
  editingOldName.value = '';
};

const toggleGroup = (key) => {
  const keys = activeExpandedKeys.value;
  const idx = keys.indexOf(key);
  if (idx > -1) keys.splice(idx, 1);
  else keys.push(key);

  // 搜索中的展开和折叠只用于本次搜索，保存普通浏览的手动操作。
  if (normalizedKeyword.value) return;
  try {
    savePreference('sessionList', { expandedGroupKeys: expandedKeys.value });
  } catch (error) {
    console.error('Failed to persist session group expansion:', error);
  }
};

const onTreeRowClick = (item) => {
  if (item?._isGroup && !draggingGroupName.value) {
    toggleGroup(item.key);
  }
};

const handleExportSessions = async () => {
  try {
    const output = await save({
      defaultPath: 'duskterm-sessions.json',
      filters: [{ name: 'JSON', extensions: ['json'] }]
    });
    if (!output) return;
    const targetPath = typeof output === 'string' ? output : output.path;
    await invokeCommand('export_sessions_to', { targetPath });
    toast.success('会话已导出');
  } catch (err) {
    toast.error(`导出失败: ${err}`);
  }
};

const handleImportSessions = async () => {
  try {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }]
    });
    if (!selected) return;
    const sourcePath = typeof selected === 'string' ? selected : selected.path;
    await invokeCommand('import_sessions_from', { sourcePath });
    await sshStore.loadSavedSessions({ force: true });
    toast.success('会话已导入');
  } catch (err) {
    toast.error(`导入失败: ${err}`);
  }
};

</script>

<template>
  <div class="session-panel" :style="panelWidthStyle">
    <div class="panel-content" ref="panelContentRef">
      <div class="session-heading"><strong>会话</strong><div class="search-actions">
        <IconButton :icon="Plus" size="sm" aria-label="新建会话" :action="() => $emit('open-create')" />
        <IconButton :icon="Upload" size="sm" aria-label="导入会话" :action="handleImportSessions" />
        <IconButton :icon="Download" size="sm" aria-label="导出会话" :action="handleExportSessions" />
        <IconButton :icon="X" size="sm" aria-label="关闭面板" :action="() => $emit('close')" />
      </div></div>
      <div class="search-bar">
        <Input v-model="searchKeyword" placeholder="搜索会话、主机、分组…" aria-label="搜索会话" size="sm" class="session-search-input" />
      </div>
      <div v-if="localShellButtons.length" class="local-shell-launcher">
        <button v-for="profile in localShellButtons" :key="profile.id" type="button"
          class="local-shell-button" :disabled="Boolean(openingLocalProfileId)"
          @click="openLocalShell(profile)">
          <Code2 />
          <span>{{ profile.name }}</span>
        </button>
      </div>
      <ContextMenu v-if="sshStore.savedSessions.length > 0">
        <ContextMenuTrigger as-child>
          <div ref="viewportRef" class="session-tree-viewport" tabindex="0" role="tree" aria-label="已保存的会话"
            :aria-activedescendant="selectedNodeKey ? `session-tree-${selectedNodeKey}` : undefined"
            @keydown="handleTreeKeydown" @scroll="onVirtualScroll" @contextmenu.capture="prepareContextMenu">
            <div v-if="!filteredSessions.length" class="empty-tip">没有匹配的会话，试试其他关键词</div>
            <div :style="{ height: totalHeight + 'px', position: 'relative' }">
              <div :style="{ transform: `translateY(${translateY}px)` }">
                <div v-for="item in visibleItems" :key="item.key" class="tree-row"
                  :id="`session-tree-${item.key}`" role="treeitem" :aria-level="item._depth + 1"
                  :aria-selected="selectedNodeKey === item.key" :aria-expanded="item._isGroup ? activeExpandedKeys.includes(item.key) : undefined"
                  :class="{
                    'drag-over': dragOverGroupName === (item.data?.groupName || item.title),
                    'is-dragging': draggingGroupName === (item.data?.groupName || item.title)
                  }"
                  :data-session-context-key="item.key"
                  :data-group-name="item._isGroup ? (item.data?.groupName || item.title) : null"
                  :style="{ paddingLeft: (item._depth * 16 + 4) + 'px', height: '34px' }"
                  @click="selectedNodeKey = item.key; onTreeRowClick(item)"
                  @dblclick="item.isLeaf ? connectSavedSession(item.key) : null">

                  <span v-if="item._isGroup" class="tree-arrow"
                    :class="{ expanded: activeExpandedKeys.includes(item.key) }">▶</span>
                  <span v-else class="tree-arrow" style="visibility:hidden">▶</span>

                  <component :is="item.isLeaf ? getSessionIcon(item.data) : Folder"
                    style="margin-right: 5px; flex-shrink: 0" />

                  <span v-if="editingNodeKey === item.key" @click.stop class="flex-1 min-w-0">
                    <Input ref="renameInputRef" v-model="editingName" @blur="confirmRename"
                      @keydown.enter="confirmRename" @keydown.esc="cancelRename" size="sm"
                      class="w-full max-w-[180px]" />
                  </span>
                  <span v-else class="tree-node-title flex-1 min-w-0">
                    <template v-if="typeof item.title === 'string'">
                      <template v-for="(part, idx) in splitTitle(item.title)" :key="idx">
                        <mark v-if="part.match" class="match-mark">{{ part.text }}</mark>
                        <span v-else>{{ part.text }}</span>
                      </template>
                    </template>
                    <template v-else>{{ item.title }}</template>

                    <Lock v-if="item._isGroup && item.data?.locked"
                      style="margin-left: 6px; color: var(--app-text-muted, #ABB2BF); flex-shrink: 0" />
                    <Pin v-if="item._isGroup && item.data?.pinned"
                      style="margin-left: 6px; color: var(--app-text-muted, #ABB2BF); flex-shrink: 0" />

                    <span v-if="item.isLeaf" class="node-meta">({{ getSessionMeta(item.data) }})</span>
                  </span>

                  <TooltipHint v-if="item._isGroup && item.key !== 'group-__ungrouped__'" text="拖动目录排序">
                    <span class="tree-drag-handle" :class="{ disabled: item.data?.locked }"
                      role="button" tabindex="0" aria-label="拖动目录排序" @click.stop
                      @pointerdown="!item.data?.locked && onGroupPointerDown(item.data?.groupName || item.title, $event)">
                      <GripVertical />
                    </span>
                  </TooltipHint>
                </div>
              </div>
            </div>
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent v-if="contextMenuNode">
          <template v-if="contextMenuNode.isLeaf">
            <ContextMenuItem @select="onCtxMenuClick('connect', contextMenuNode)">连接</ContextMenuItem>
            <ContextMenuItem @select="onCtxMenuClick('edit', contextMenuNode)">编辑</ContextMenuItem>
            <ContextMenuItem @select="onCtxMenuClick('duplicate', contextMenuNode)">复制会话</ContextMenuItem>
            <ContextMenuSeparator />
            <ContextMenuItem variant="destructive" @select="onCtxMenuClick('delete', contextMenuNode)">删除
            </ContextMenuItem>
          </template>
          <template v-else>
            <ContextMenuItem @select="onCtxMenuClick('rename', contextMenuNode)">重命名</ContextMenuItem>
            <ContextMenuItem @select="onCtxMenuClick('pin', contextMenuNode)">{{ contextMenuNode.data?.pinned ? '取消置顶' : '置顶' }}
            </ContextMenuItem>
            <ContextMenuItem @select="onCtxMenuClick('lock', contextMenuNode)">{{ contextMenuNode.data?.locked ? '解除锁定' : '锁定' }}
            </ContextMenuItem>
            <ContextMenuSeparator />
            <ContextMenuItem variant="destructive" @select="onCtxMenuClick('delete-group', contextMenuNode)">删除分组
            </ContextMenuItem>
          </template>
        </ContextMenuContent>
      </ContextMenu>
      <div v-else class="empty-tip">
        暂无会话
      </div>

    </div>
  </div>
</template>

<style scoped>
.session-heading { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; min-height: 36px; padding: 4px 8px; border-bottom: 1px solid var(--app-panel-divider); }
.session-heading strong { font-size: 13px; }
.tree-row[aria-selected="true"] { background: var(--app-selection-bg); box-shadow: inset 2px 0 var(--color-primary); }
.session-tree-viewport:focus-visible { outline: 1px solid var(--app-focus-border); outline-offset: -1px; }
.session-panel {
  display: flex;
  flex-direction: column;
  height: 100%;
  min-width: 0;
  background: transparent;
  overflow: hidden;
}

.panel-content {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding: 0;
  background: transparent;
}

.search-bar {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 6px 8px;
  background: transparent;
  border-bottom: 0;
  flex-wrap: nowrap;
  overflow-x: hidden;
}

.search-bar :deep(.session-search-input) {
  flex: 1 1 140px;
  min-width: 0;
  height: 30px;
  border-radius: 8px;
  font-size: 13px;
  color: var(--app-text);
}

.search-bar :deep(.session-search-input::placeholder) {
  color: var(--app-text-muted);
}

.search-actions {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  flex: 0 0 auto;
  /* 固定到右侧 */
  margin-left: auto;
}

.local-shell-launcher {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(112px, 100%), 1fr));
  gap: 6px;
  padding: 0 8px 6px;
  white-space: nowrap;
  overflow: hidden;
}

.local-shell-button {
  min-width: 0;
  height: 30px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 0 10px;
  border: 1px solid var(--app-btn-border);
  border-radius: 8px;
  background: var(--app-input-bg);
  color: var(--app-text);
  font-family: var(--app-font-family);
  font-size: 12px;
  cursor: pointer;
  transition: border-color 120ms ease, background-color 120ms ease, color 120ms ease;
}

.local-shell-button svg {
  width: 15px;
  height: 15px;
  flex: 0 0 auto;
}

.local-shell-button span {
  overflow: hidden;
  text-overflow: ellipsis;
}

.local-shell-button:hover:not(:disabled) {
  border-color: var(--app-focus-border);
  background: var(--app-btn-hover);
}

.local-shell-button:focus-visible {
  outline: 2px solid var(--app-focus-border);
  outline-offset: 1px;
}

.local-shell-button:active:not(:disabled) {
  background: var(--app-btn-pressed);
}

.local-shell-button:disabled {
  cursor: wait;
  opacity: 0.58;
}


.empty-tip {
  color: var(--app-text-muted);
  text-align: center;
  padding: 20px;
  font-size: 11px;
  font-family: var(--app-font-family);
}

/* ── Virtual tree list ── */
.session-tree-viewport {
  flex: 1;
  overflow-y: auto;
  overflow-x: hidden;
  background: transparent;
  scrollbar-width: thin;
  scrollbar-color: var(--scrollbar-thumb-default) transparent;
}

.session-tree-viewport::-webkit-scrollbar-button,
.session-tree-viewport::-webkit-scrollbar-button:single-button {
  -webkit-appearance: none !important;
  width: 0 !important;
  height: 0 !important;
  display: none !important;
  background: transparent !important;
}

.tree-row {
  display: flex;
  align-items: center;
  gap: 2px;
  cursor: pointer;
  border: 1px solid transparent;
  transition: background-color 0.1s;
  font-family: var(--app-font-family);
  font-size: var(--app-font-size);
  color: var(--app-text);
  box-sizing: border-box;
}

.tree-row:hover {
  background-color: var(--app-btn-hover);
}

.tree-row[aria-selected="true"]:hover {
  background: var(--app-selection-bg);
}

.tree-row.drag-over,
.tree-row.drag-over:hover {
  border-color: hsl(var(--primary));
  background: color-mix(in srgb, hsl(var(--primary)) 12%, transparent);
}

.tree-row.is-dragging {
  opacity: 0.55;
}

.tree-arrow {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 16px;
  height: 16px;
  font-size: 8px;
  color: var(--app-text-muted);
  transition: transform 0.15s;
  flex-shrink: 0;
}

.tree-arrow.expanded {
  transform: rotate(90deg);
}

.tree-drag-handle {
  width: 24px;
  height: 24px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  margin-left: auto;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 5px;
  background: transparent;
  cursor: grab;
  touch-action: none;
  user-select: none;
  color: var(--app-text-muted);
  flex-shrink: 0;
  opacity: 0.42;
  transition: opacity 0.1s, color 0.1s, background-color 0.1s, border-color 0.1s;
}

.tree-drag-handle svg {
  width: 15px;
  height: 15px;
}

.tree-row:hover .tree-drag-handle,
.tree-drag-handle:focus-visible {
  opacity: 1;
  color: var(--app-text);
  border-color: var(--app-border-light);
  background: var(--app-btn-hover);
}

.tree-drag-handle:active {
  cursor: grabbing;
}

.tree-drag-handle.disabled {
  cursor: not-allowed;
  opacity: 0.2;
}

/* ── Existing tree node styling ── */

.tree-node-title {
  display: flex;
  align-items: center;
  width: 100%;
}

.node-meta {
  color: var(--app-text-muted);
  font-size: 0.9em;
  margin-left: 5px;
}

.match-mark {
  background: hsl(var(--primary) / 0.15);
  color: hsl(var(--foreground));
  padding: 0 1px;
  border-radius: 2px;
}

.dark .match-mark {
  background: color-mix(in srgb, hsl(var(--primary)) 65%, white);
  color: #241a0f;
}

</style>
