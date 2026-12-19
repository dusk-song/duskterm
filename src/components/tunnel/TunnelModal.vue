<script setup>
import '@/components/ui/dialog/management-dialog.css';
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import { ArrowLeft, Copy, ExternalLink, FilePlus, Info, LoaderCircle, Pencil, Play, Plus, RefreshCw, Save, Square, Trash2, Activity, Terminal } from '@lucide/vue';
import Dialog from '@/components/ui/dialog/Dialog.vue';
import DialogContent from '@/components/ui/dialog/DialogContent.vue';
import DialogHeader from '@/components/ui/dialog/DialogHeader.vue';
import DialogTitle from '@/components/ui/dialog/DialogTitle.vue';
import DialogDescription from '@/components/ui/dialog/DialogDescription.vue';
import Input from '@/components/ui/input/Input.vue';
import IconButton from '@/components/common/IconButton.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import TunnelEditor from './TunnelEditor.vue';
import TunnelRoute from './TunnelRoute.vue';
import TunnelSessionTree from './TunnelSessionTree.vue';
import { useSshStore } from '@/stores/ssh';
import { useTunnelStore } from '@/stores/tunnels';
import { useVirtualList } from '@/composables/useVirtualList';
import { confirm } from '@/composables/useConfirm';
import { toast } from '@/composables/useToast';
import {
  formatAddress, isSshProfile, tunnelAccessAddress, tunnelAccessHost, tunnelHasError, tunnelModeLabel,
  tunnelTargetAddress, tunnelTargetStatus, TUNNEL_STATUS_LABELS,
} from '@/utils/tunnelPresentation';

const props = defineProps({
  visible: Boolean,
  preferredSessionId: { type: String, default: '' },
  preferredRuntimeSessionId: { type: String, default: '' },
  openMode: { type: String, default: '' },
});
const emit = defineEmits(['update:visible']);
const dialogOpen = computed({ get: () => props.visible, set: (value) => emit('update:visible', value) });
const store = useTunnelStore();
const sshStore = useSshStore();
const view = ref('list');
const search = ref('');
const sessionFilter = ref('');
const expandedGroups = ref(['ungrouped']);
const statusFilter = ref('all');
const selectedKey = ref('');
const editorConfig = ref(null);
const editorTemporary = ref(false);
const listViewport = ref(null);
let observer;
let openId = 0;

const savedSessions = computed(() => sshStore.savedSessions.filter(isSshProfile));
const sessionById = computed(() => new Map(savedSessions.value.map((session) => [session.id, session])));
const runtimeSession = computed(() => sshStore.getSession(props.preferredRuntimeSessionId));
const statusOptions = [
  { value: 'all', label: '全部状态' },
  { value: 'running', label: '运行中' },
  { value: 'failed', label: '异常' },
  { value: 'stopped', label: '已停止' },
];

function sessionName(rule) {
  const profile = sessionById.value.get(rule.profileId);
  return profile?.name || profile?.host || rule.sessionName || rule.host || '—';
}

function rank(rule) {
  if (tunnelHasError(rule)) return 0;
  return ['running', 'starting', 'stopping'].includes(rule.status) ? 1 : 2;
}

const filteredRows = computed(() => {
  const terms = search.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
  return store.rows.filter((rule) => {
    if (sessionFilter.value && rule.profileId !== sessionFilter.value) return false;
    if (statusFilter.value === 'failed' && !tunnelHasError(rule)) return false;
    if (statusFilter.value !== 'all' && statusFilter.value !== 'failed' && rule.status !== statusFilter.value) return false;
    const profile = sessionById.value.get(rule.profileId);
    const text = [
      rule.name, sessionName(rule), profile?.host, profile?.group, rule.host,
      tunnelModeLabel(rule.mode), formatAddress(rule.listenHost, rule.listenPort), tunnelTargetAddress(rule),
    ].join(' ').toLowerCase();
    return terms.every((term) => text.includes(term));
  }).sort((a, b) => rank(a) - rank(b) || a.name.localeCompare(b.name, 'zh-CN'));
});
const errorCount = computed(() => store.rows.filter(tunnelHasError).length);
const stoppingAllDisabled = computed(() => store.rows.some((rule) => store.isPending(rule.key) || rule.status === 'starting'));
const selected = computed(() => store.rows.find((rule) => rule.key === selectedKey.value));
const { rowHeight, scrollTop, totalHeight, visibleItems, translateY, onScroll, resetScroll, setViewportHeight } =
  useVirtualList({ items: filteredRows, rowHeight: 52, overscan: 5 });

function syncListViewport() {
  observer?.disconnect();
  if (!listViewport.value) return;
  const element = listViewport.value;
  observer = new ResizeObserver(() => setViewportHeight(element.clientHeight - 32));
  observer.observe(element);
  setViewportHeight(element.clientHeight - 32);
  element.scrollTop = scrollTop.value;
}
watch(listViewport, syncListViewport, { flush: 'post' });
watch([search, sessionFilter, statusFilter], () => {
  resetScroll();
  if (listViewport.value) listViewport.value.scrollTop = 0;
});
watch(selected, (rule) => {
  if (!rule && view.value === 'detail') view.value = 'list';
});

async function refresh() {
  try { await store.refresh(); }
  catch (error) { toast.error(`读取隧道失败：${error?.message || error}`); }
}

watch(() => props.visible, async (visible) => {
  const id = ++openId;
  if (!visible) return;
  view.value = 'list';
  if (props.preferredSessionId) {
    sessionFilter.value = props.preferredSessionId;
    search.value = '';
    statusFilter.value = 'all';
  } else sessionFilter.value = '';
  await Promise.all([sshStore.loadSavedSessions({ ifNeeded: true }), refresh()]);
  if (id !== openId || !props.visible) return;
  if (sessionFilter.value && !sessionById.value.has(sessionFilter.value)) sessionFilter.value = '';
  if (props.openMode === 'temporary') openEditor(null, true);
}, { immediate: true });

onUnmounted(() => {
  observer?.disconnect();
  openId += 1;
});

function openEditor(config = null, temporary = false) {
  editorConfig.value = config;
  editorTemporary.value = temporary;
  view.value = 'editor';
}

function duplicate(rule) {
  const source = rule.config || rule;
  openEditor({
    ...source,
    id: '',
    sessionId: rule.profileId || '',
    listenPort: source.requestedListenPort ?? source.listenPort,
    name: rule.temporary ? source.name : `${source.name} 副本`,
    createdAt: 0,
    updatedAt: 0,
  });
}

function showDetails(rule) {
  selectedKey.value = rule.key;
  view.value = 'detail';
}

async function returnToList() {
  view.value = 'list';
  await nextTick();
  syncListViewport();
}

function onEditorComplete(key) {
  selectedKey.value = key;
  view.value = 'detail';
}

function canOpenWeb(rule) {
  return rule.status === 'running' && rule.mode === 'local' && ['http', 'https'].includes(rule.accessScheme);
}

async function operate(operation, successMessage) {
  try {
    const result = await operation();
    if (successMessage && result !== null) toast.success(successMessage);
  } catch (error) {
    toast.error(String(error?.message || error));
  }
}

async function remove(rule) {
  if (!rule.configId || store.isPending(rule.key)) return;
  try {
    await confirm({
      title: '删除隧道配置',
      content: rule.runtimeId ? `“${rule.name}”正在运行，删除前将停止隧道。` : `确定删除“${rule.name}”吗？`,
      okText: rule.runtimeId ? '停止并删除' : '删除',
      cancelText: '取消',
      danger: true,
    });
  } catch { return; }
  await operate(() => store.deleteRule(rule), '隧道规则已删除');
}

async function stopAll() {
  try {
    await confirm({ title: '停止全部隧道', content: '确定停止所有正在运行的隧道吗？', okText: '停止全部', danger: true });
  } catch { return; }
  await operate(() => store.stopAll(), '全部隧道已停止');
}

async function copyForwardInfo(rule) {
  await navigator.clipboard.writeText(rule.commandPreview);
  toast.success('转发信息已复制');
}
</script>

<template>
  <Dialog v-model:open="dialogOpen" modal>
    <DialogContent showCloseButton draggable class="management-dialog tunnel-dialog tunnel-manager">
      <DialogHeader>
        <DialogTitle>隧道管理</DialogTitle>
        <DialogDescription class="sr-only">管理 SSH 隧道规则与运行状态</DialogDescription>
      </DialogHeader>

      <template v-if="view === 'list'">
        <div class="tunnel-list-layout">
          <aside class="tunnel-session-sidebar" aria-label="按 SSH 会话筛选">
            <div class="tunnel-session-heading"><strong>会话</strong></div>
            <TunnelSessionTree v-model="sessionFilter" v-model:expanded-groups="expandedGroups"
              :sessions="savedSessions" :group-order="sshStore.groupOrder" :group-prefs="sshStore.groupPrefs" allow-all />
          </aside>
          <section class="tunnel-list-main" aria-label="隧道规则">
            <div class="tunnel-toolbar">
              <span class="management-caption">
                {{ store.runningCount }} 个运行中<span v-if="errorCount" class="tunnel-error"> · {{ errorCount }} 个异常</span>
              </span>
              <div class="tunnel-actions">
                <IconButton v-if="store.runningCount" :icon="Square" size="sm" aria-label="停止全部隧道" :disabled="stoppingAllDisabled" :action="stopAll" tone="danger" />
                <IconButton :icon="RefreshCw" size="sm" aria-label="刷新状态" :disabled="store.loading" :action="refresh" />
                <IconButton :icon="Plus" size="sm" aria-label="新建隧道" :action="() => openEditor()" />
              </div>
            </div>

            <div class="tunnel-filters">
              <Input v-model="search" placeholder="搜索名称、主机、地址或端口" aria-label="搜索隧道" />
              <SettingsSelect v-model="statusFilter" :options="statusOptions" aria-label="按状态筛选" />
            </div>

            <div ref="listViewport" class="tunnel-list-viewport" @scroll="onScroll">
              <div class="tunnel-row tunnel-list-head" aria-hidden="true">
                <span>名称</span><span>访问地址</span><span>经由 / 目标</span><span>状态</span><span>操作</span>
              </div>
              <div v-if="filteredRows.length" class="tunnel-list-spacer" :style="{ height: totalHeight + 'px' }">
                <div class="tunnel-list-body" :style="{ transform: 'translateY(' + translateY + 'px)' }">
                  <div v-for="rule in visibleItems" :key="rule.key" class="tunnel-row" :style="{height: rowHeight + 'px'}">
                    <div class="tunnel-cell">
                      <TooltipHint :text="rule.name"><strong class="tunnel-ellipsis">{{ rule.name }}</strong></TooltipHint>
                      <span class="tunnel-secondary">{{ tunnelModeLabel(rule.mode) }} · {{ rule.temporary ? '临时转发' : '独立规则' }}</span>
                    </div>
                    <div class="tunnel-cell">
                      <TooltipHint :text="tunnelAccessAddress(rule)"><span class="tunnel-ellipsis font-mono">{{ formatAddress(tunnelAccessHost(rule.listenHost), rule.listenPort) }}</span></TooltipHint>
                      <span class="tunnel-secondary">{{ rule.mode === 'remote' ? 'SSH 主机侧' : '本机' }}{{ rule.mode === 'dynamic' ? ' · SOCKS5' : rule.accessScheme ? ' · ' + rule.accessScheme.toUpperCase() : '' }}</span>
                    </div>
                    <div class="tunnel-cell">
                      <TooltipHint :text="sessionName(rule)"><span class="tunnel-ellipsis">{{ sessionName(rule) }}</span></TooltipHint>
                      <TooltipHint :text="tunnelTargetAddress(rule)"><span class="tunnel-secondary tunnel-ellipsis font-mono">{{ tunnelTargetAddress(rule) }}</span></TooltipHint>
                    </div>
                    <div class="tunnel-cell">
                      <span :class="{ 'tunnel-running': rule.status === 'running', 'tunnel-error': rule.status === 'failed' }">{{ TUNNEL_STATUS_LABELS[rule.status] || rule.status }}</span>
                      <TooltipHint :text="rule.error || rule.targetError || tunnelTargetStatus(rule)">
                        <span class="tunnel-secondary tunnel-ellipsis" :class="{ 'tunnel-error': tunnelHasError(rule) }">{{ rule.error || tunnelTargetStatus(rule) }}</span>
                      </TooltipHint>
                    </div>
                    <div class="tunnel-actions">
                      <IconButton v-if="rule.status === 'running'" :icon="Copy" size="sm" aria-label="复制访问地址" :action="() => operate(() => store.copyAddress(rule))" />
                      <IconButton v-if="canOpenWeb(rule)" :icon="ExternalLink" size="sm" aria-label="打开网页" :action="() => operate(() => store.openWeb(rule))" />
                      <IconButton v-if="store.isPending(rule.key) || rule.status === 'starting'" :icon="LoaderCircle" size="sm" aria-label="正在处理" disabled />
                      <IconButton v-else-if="rule.status === 'running'" :icon="Square" size="sm" aria-label="停止隧道" :action="() => operate(() => store.stopRule(rule), '隧道已停止')" />
                      <IconButton v-else-if="rule.config" :icon="Play" size="sm" aria-label="启动隧道" :action="() => operate(() => store.startSaved(rule.config), '隧道已启动')" />
                      <IconButton v-if="rule.config && !rule.runtimeId" :icon="Pencil" size="sm" aria-label="编辑规则" :disabled="store.isPending(rule.key)" :action="() => openEditor(rule.config)" />
                      <IconButton :icon="Info" size="sm" aria-label="隧道详情" :action="() => showDetails(rule)" />
                    </div>
                  </div>
                </div>
              </div>
              <p v-else class="management-empty">{{ store.loading ? '正在读取隧道…' : '没有符合条件的隧道规则' }}</p>
            </div>
            <div class="tunnel-count management-caption">{{ filteredRows.length }} 条规则</div>
          </section>
        </div>
      </template>

      <TunnelEditor v-else-if="view === 'editor'" :config="editorConfig" :sessions="savedSessions"
        :group-order="sshStore.groupOrder" :group-prefs="sshStore.groupPrefs" :preferred-session-id="sessionFilter || runtimeSession?.config?.id || preferredSessionId"
        :runtime-session="runtimeSession" :temporary="editorTemporary" @cancel="returnToList" @complete="onEditorComplete" />

      <template v-else-if="selected">
        <div class="tunnel-detail">
          <section class="tunnel-detail-fields">
            <h3 class="management-section-title">{{ selected.name }}</h3>
            <dl>
              <dt>转发类型</dt><dd>{{ tunnelModeLabel(selected.mode) }}</dd>
              <dt>实际监听</dt><dd class="font-mono">{{ formatAddress(selected.listenHost, selected.listenPort) }}</dd>
              <dt>访问地址</dt><dd class="font-mono">{{ tunnelAccessAddress(selected) }}</dd>
              <dt>所属会话</dt><dd>{{ sessionName(selected) }}</dd>
              <dt>生命周期</dt><dd>{{ selected.temporary ? '随 SSH 会话结束' : '独立规则' }}</dd>
              <dt>状态</dt><dd :class="{ 'tunnel-error': selected.status === 'failed', 'tunnel-running': selected.status === 'running' }">{{ TUNNEL_STATUS_LABELS[selected.status] }}</dd>
              <dt v-if="selected.error">异常原因</dt><dd v-if="selected.error" class="tunnel-error">{{ selected.error }}</dd>
              <dt v-if="tunnelTargetStatus(selected)">目标检测</dt><dd v-if="tunnelTargetStatus(selected)" :class="{ 'tunnel-error': tunnelHasError(selected) }">{{ tunnelTargetStatus(selected) }}<span v-if="selected.targetError" class="tunnel-secondary">{{ selected.targetError }}</span></dd>
            </dl>
          </section>
          <TunnelRoute class="tunnel-detail-route" :rule="selected" :session-label="sessionName(selected)" />
        </div>
        <div class="tunnel-detail-footer">
          <IconButton :icon="ArrowLeft" size="sm" aria-label="返回列表" :action="returnToList" />
          <div class="tunnel-actions">
            <IconButton v-if="selected.status === 'running'" :icon="Copy" size="sm" aria-label="复制访问地址" :action="() => operate(() => store.copyAddress(selected))" />
            <IconButton v-if="selected.commandPreview" :icon="Terminal" size="sm" aria-label="复制转发信息" :action="() => operate(() => copyForwardInfo(selected))" />
            <IconButton v-if="canOpenWeb(selected)" :icon="ExternalLink" size="sm" aria-label="打开网页" :action="() => operate(() => store.openWeb(selected))" />
            <IconButton v-if="selected.status === 'running' && selected.mode !== 'dynamic'" :icon="Activity" size="sm" aria-label="检测目标" :disabled="store.isChecking(selected.key)" :action="() => operate(() => store.checkTarget(selected))" />
            <IconButton v-if="selected.status === 'running'" :icon="Square" size="sm" aria-label="停止隧道" :disabled="store.isPending(selected.key)" :action="() => operate(() => store.stopRule(selected), '隧道已停止')" />
            <IconButton v-if="selected.config && !selected.runtimeId" :icon="Play" size="sm" aria-label="启动隧道" :disabled="store.isPending(selected.key)" :action="() => operate(() => store.startSaved(selected.config), '隧道已启动')" />
            <IconButton v-if="selected.config && !selected.runtimeId" :icon="Pencil" size="sm" aria-label="编辑规则" :disabled="store.isPending(selected.key)" :action="() => openEditor(selected.config)" />
            <IconButton :icon="selected.temporary ? Save : FilePlus" size="sm" :aria-label="selected.temporary ? '另存为独立规则' : '复制规则'" :disabled="!savedSessions.length" :action="() => duplicate(selected)" />
            <IconButton v-if="selected.config" :icon="Trash2" size="sm" tone="danger" aria-label="删除规则" :disabled="store.isPending(selected.key)" :action="() => remove(selected)" />
          </div>
        </div>
      </template>
    </DialogContent>
  </Dialog>
</template>

<style scoped>
.tunnel-manager { gap: 12px; }
.tunnel-list-layout { display: grid; flex: 1; min-height: 0; grid-template-columns: clamp(172px, 21%, 220px) minmax(0, 1fr); gap: 14px; overflow: hidden; }
.tunnel-session-sidebar { display: flex; flex-direction: column; min-width: 0; min-height: 0; padding-right: 10px; border-right: 1px solid var(--app-border-shadow); overflow: hidden; }
.tunnel-session-heading { display: flex; align-items: center; min-height: 32px; padding: 4px 8px; border-bottom: 1px solid var(--app-panel-divider); }
.tunnel-session-heading strong { font-size: 13px; }
.tunnel-list-main { display: flex; min-width: 0; min-height: 0; flex-direction: column; gap: 10px; }
.tunnel-toolbar, .tunnel-detail-footer { display: flex; align-items: center; justify-content: space-between; flex-shrink: 0; gap: 8px; }
.tunnel-actions { display: flex; align-items: center; justify-content: flex-end; gap: 2px; flex-shrink: 0; }
.tunnel-filters { display: grid; grid-template-columns: minmax(0, 1fr) 130px; gap: 8px; flex-shrink: 0; align-items: center; }
.tunnel-list-viewport { min-height: 0; flex: 1; overflow: auto; scrollbar-gutter: stable; }
.tunnel-row { display: grid; grid-template-columns: minmax(105px,1fr) minmax(112px,1.05fr) minmax(112px,1.05fr) minmax(88px,.75fr) 128px; min-width: 580px; gap: 6px; align-items: center; padding: 6px 5px; border-bottom: 1px solid var(--app-border-shadow); }
.tunnel-list-head { position: sticky; top: 0; z-index: 1; height: 32px; background: var(--app-bg-dialog); font-size: var(--app-font-caption-size); color: var(--app-text-secondary); }
.tunnel-list-spacer { position: relative; }
.tunnel-list-body { position: absolute; top: 0; right: 0; left: 0; }
.tunnel-cell { display: flex; flex-direction: column; gap: 2px; min-width: 0; line-height: var(--app-line-height-ui); }
.tunnel-cell strong { font-weight: 600; }
.tunnel-row .tunnel-secondary { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tunnel-secondary { display: block; font-size: var(--app-font-caption-size); color: var(--app-text-secondary); }
.tunnel-ellipsis { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tunnel-running { color: var(--app-toast-success); }
.tunnel-error { color: var(--color-danger); }
.tunnel-count { flex-shrink: 0; border-top: 1px solid var(--app-border-shadow); padding-top: 8px; }
.tunnel-detail { display: grid; grid-template-columns: minmax(0,1fr) minmax(215px,.64fr); flex: 1; min-height: 0; gap: 20px; overflow-y: auto; }
.tunnel-detail-fields { min-width: 0; }
.tunnel-detail-fields dl { display: grid; grid-template-columns: 110px minmax(0,1fr); gap: 12px; margin-top: 16px; }
.tunnel-detail-fields dt { color: var(--app-text-secondary); }
.tunnel-detail-fields dd { margin: 0; overflow-wrap: anywhere; }
.tunnel-detail-route { align-self: start; border-left: 1px solid var(--app-border-shadow); padding-left: 20px; }
.tunnel-detail-footer { flex-wrap: wrap; padding-top: 12px; border-top: 1px solid var(--app-border-shadow); }
@media(max-width: 640px) {
  .tunnel-list-layout { grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(80px, .33fr) minmax(160px, 1fr); gap: 10px; overflow-y: auto; }
  .tunnel-session-sidebar { border-right: 0; padding-right: 0; border-bottom: 1px solid var(--app-border-shadow); padding-bottom: 8px; }
  .tunnel-filters { grid-template-columns: minmax(0, 1fr) 110px; }
  .tunnel-detail { grid-template-columns: 1fr; }
  .tunnel-detail-route { padding-left: 0; border-left: 0; }
}
</style>
