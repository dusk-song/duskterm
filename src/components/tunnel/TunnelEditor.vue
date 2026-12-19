<script setup>
import { computed, onUnmounted, reactive, ref } from 'vue';
import { ArrowLeft, Play, RefreshCw, Save } from '@lucide/vue';
import Button from '@/components/ui/button/Button.vue';
import IconButton from '@/components/common/IconButton.vue';
import Input from '@/components/ui/input/Input.vue';
import Checkbox from '@/components/ui/checkbox/Checkbox.vue';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import TunnelSessionTreeSelect from './TunnelSessionTreeSelect.vue';
import TunnelRoute from './TunnelRoute.vue';
import { useTunnelStore } from '@/stores/tunnels';
import { TUNNEL_MODES, parseTunnelPort } from '@/utils/tunnelPresentation';
import { toast } from '@/composables/useToast';

const props = defineProps({
  config: { type: Object, default: null },
  sessions: { type: Array, required: true },
  groupOrder: { type: Array, default: () => [] },
  groupPrefs: { type: Object, default: () => ({}) },
  preferredSessionId: { type: String, default: '' },
  runtimeSession: { type: Object, default: null },
  temporary: Boolean,
});
const emit = defineEmits(['cancel', 'complete']);
const store = useTunnelStore();
const initial = props.config || {};
const matchingSessionId = (props.config ? [initial.sessionId] : [props.preferredSessionId])
  .find((id) => props.sessions.some((session) => session.id === id));
const draft = reactive({
  id: initial.id || '',
  sessionId: initial.id
    ? initial.sessionId
    : matchingSessionId || (props.config ? '' : props.sessions[0]?.id || ''),
  name: initial.name || '',
  mode: initial.mode || 'local',
  life: props.temporary ? 'temporary' : 'saved',
  listenHost: initial.listenHost || '127.0.0.1',
  listenPort: initial.listenPort ? String(initial.listenPort) : '',
  targetHost: initial.targetHost || '127.0.0.1',
  targetPort: initial.targetPort ? String(initial.targetPort) : '',
  serverAliveInterval: String(initial.serverAliveInterval || 0),
  allowPublicBind: !!initial.allowPublicBind,
  accessScheme: initial.accessScheme || '',
  createdAt: initial.createdAt || 0,
  updatedAt: initial.updatedAt || 0,
});
const busy = ref(false);
const error = ref('');
const draftError = ref('');
let alive = true;
onUnmounted(() => { alive = false; });

const temporary = computed(() => draft.life === 'temporary');
const canUseTemporary = computed(() => props.runtimeSession?.status === 'connected');
const hasTarget = computed(() => draft.mode !== 'dynamic');
const remote = computed(() => draft.mode === 'remote');
const listenPortLabel = computed(() => remote.value ? '远端监听端口' : draft.mode === 'dynamic' ? 'SOCKS5 端口' : '本机端口');
const connectedProfile = computed(() => props.sessions.find((session) => session.id === draft.sessionId));
const sessionLabel = computed(() => temporary.value
  ? props.runtimeSession?.name
  : connectedProfile.value?.name || connectedProfile.value?.host);
const preview = computed(() => ({
  ...draft,
  listenPort: parseTunnelPort(draft.listenPort, true) ?? '待填写',
  targetPort: parseTunnelPort(draft.targetPort),
}));

function payload() {
  const listenPort = parseTunnelPort(draft.listenPort, true);
  const targetPort = hasTarget.value ? parseTunnelPort(draft.targetPort) : null;
  const keepAlive = Number(draft.serverAliveInterval);
  if (temporary.value ? !canUseTemporary.value : !connectedProfile.value) {
    throw new Error(temporary.value ? '当前 SSH 会话已断开' : '请选择 SSH 会话');
  }
  if (listenPort === null || (hasTarget.value && targetPort === null)) {
    throw new Error('端口必须为 1–65535 的整数，监听端口可留空自动分配');
  }
  if (!/^\d{1,3}$/.test(draft.serverAliveInterval.trim()) || (keepAlive !== 0 && (keepAlive < 10 || keepAlive > 120))) {
    throw new Error('保活间隔必须为 0（禁用）或 10–120 秒');
  }
  if (hasTarget.value && !draft.targetHost.trim()) throw new Error('请输入目标主机');
  return {
    id: draft.id,
    sessionId: draft.sessionId,
    name: draft.name.trim(),
    mode: draft.mode,
    listenHost: draft.listenHost.trim() || '127.0.0.1',
    listenPort,
    targetHost: hasTarget.value ? draft.targetHost.trim() : null,
    targetPort,
    serverAliveInterval: keepAlive,
    allowPublicBind: draft.allowPublicBind,
    accessScheme: draft.mode === 'local' ? draft.accessScheme || null : null,
    createdAt: draft.createdAt,
    updatedAt: draft.updatedAt,
  };
}

async function submit(start) {
  if (busy.value) return;
  error.value = '';
  draftError.value = '';
  busy.value = true;
  try {
    const config = payload();
    if (temporary.value) {
      const result = await store.startTemporary(config, props.runtimeSession);
      if (result && alive) {
        toast.success('临时隧道已启动');
        emit('complete', result.id);
      }
      return;
    }
    if (start && !await store.confirmStart(config)) return;
    const saved = await store.saveRule(config);
    draft.id = saved.id;
    if (start) {
      const result = await store.startSaved(saved, { confirmed: true });
      if (!result) throw new Error('该规则正在启动或已运行');
      if (alive) toast.success('隧道已启动');
    } else if (alive) toast.success('隧道规则已保存');
    if (alive) emit('complete', saved.id);
  } catch (cause) {
    if (alive) {
      error.value = String(cause?.message || cause);
      if (/端口.*占用/.test(error.value)) draftError.value = 'port-conflict';
    }
  } finally {
    busy.value = false;
  }
}

function autoPort() {
  draft.listenPort = '';
  error.value = '';
  draftError.value = '';
}
</script>

<template>
  <form class="tunnel-editor" @submit.prevent="submit(true)">
    <div class="tunnel-editor-body">
      <section class="tunnel-editor-fields">
        <div class="tunnel-field">
          <span class="management-label">转发类型</span>
          <div class="management-segmented" role="group" aria-label="转发类型">
            <Button v-for="mode in TUNNEL_MODES" :key="mode.value" type="button" variant="ghost"
              :aria-pressed="draft.mode === mode.value" :disabled="busy" @click="draft.mode = mode.value">{{ mode.label }}</Button>
          </div>
        </div>
        <div class="tunnel-field">
          <span class="management-label">经由 SSH</span>
          <span v-if="temporary" class="tunnel-session-label">{{ runtimeSession?.name }}</span>
          <TunnelSessionTreeSelect v-else v-model="draft.sessionId" :sessions="sessions" :group-order="groupOrder"
            :group-prefs="groupPrefs" :disabled="!!draft.id || busy" compact />
        </div>
        <div class="tunnel-field">
          <span class="management-label">生命周期</span>
          <SettingsSelect v-model="draft.life" aria-label="生命周期" :disabled="!!draft.id || busy" :options="[
            { value: 'saved', label: '独立规则' },
            { value: 'temporary', label: '随当前 SSH 会话', disabled: !canUseTemporary },
          ]" />
        </div>
        <label class="tunnel-field">
          <span class="management-label">{{ listenPortLabel }}</span>
          <Input v-model="draft.listenPort" type="text" inputmode="numeric" autocomplete="off" placeholder="留空自动分配"
            :disabled="busy" class="font-mono" />
        </label>
        <label v-if="hasTarget" class="tunnel-field">
          <span class="management-label">{{ remote ? '本机目标端口' : '远端目标端口' }}</span>
          <Input v-model="draft.targetPort" type="text" inputmode="numeric" autocomplete="off" :disabled="busy" class="font-mono" />
        </label>
        <label v-if="hasTarget" class="tunnel-field">
          <span class="management-label">{{ remote ? '本机目标主机' : '远端目标主机' }}</span>
          <Input v-model="draft.targetHost" :disabled="busy" class="font-mono" />
        </label>
        <label class="tunnel-field">
          <span class="management-label">名称</span>
          <Input v-model="draft.name" :disabled="busy" placeholder="可选，默认使用访问地址" />
        </label>
        <div v-if="draft.mode === 'local'" class="tunnel-field">
          <span class="management-label">访问协议</span>
          <SettingsSelect v-model="draft.accessScheme" aria-label="访问协议" :disabled="busy" :options="[
            {value: '', label: '普通 TCP'},
            {value: 'http', label: 'HTTP'},
            {value: 'https', label: 'HTTPS'},
          ]" />
        </div>
        <details class="tunnel-advanced">
          <summary>高级选项</summary>
          <label class="tunnel-field">
            <span class="management-label">监听地址</span>
            <Input v-model="draft.listenHost" :disabled="busy" class="font-mono" />
          </label>
          <label class="tunnel-field">
            <span class="management-label">保活间隔（秒）</span>
            <Input v-model="draft.serverAliveInterval" type="text" inputmode="numeric" autocomplete="off" :disabled="busy" class="font-mono" />
          </label>
          <label class="tunnel-public">
            <Checkbox :model-value="draft.allowPublicBind" :disabled="busy" @update:model-value="draft.allowPublicBind = !!$event" />
            <span>允许非回环地址监听（高风险）</span>
          </label>
        </details>
      </section>
      <TunnelRoute class="tunnel-preview" :rule="preview" :session-label="sessionLabel" />
    </div>
    <footer class="tunnel-editor-footer">
      <div v-if="error" class="tunnel-editor-error" role="alert">
        <span>{{ error }}</span>
        <IconButton v-if="draftError === 'port-conflict'" :icon="RefreshCw" size="sm" aria-label="改用自动端口" :action="autoPort" />
      </div>
      <div class="tunnel-editor-actions">
        <IconButton :icon="ArrowLeft" size="sm" tooltip-side="top" aria-label="返回列表" :disabled="busy" :action="() => emit('cancel')" />
        <IconButton v-if="!temporary" :icon="Save" size="sm" tooltip-side="top" aria-label="仅保存" :disabled="busy" :action="() => submit(false)" />
        <IconButton :icon="Play" size="sm" tooltip-side="top" :aria-label="temporary ? '启动转发' : '保存并启动'" :disabled="busy" :action="() => submit(true)" />
        <button type="submit" hidden :disabled="busy" />
      </div>
    </footer>
  </form>
</template>

<style scoped>
.tunnel-editor { display: flex; flex: 1; min-height: 0; flex-direction: column; gap: 12px; }
.tunnel-editor-body { display: grid; flex: 1; min-height: 0; grid-template-columns: minmax(0, 1fr) minmax(215px, .64fr); gap: 20px; overflow-y: auto; padding-right: 4px; }
.tunnel-editor-fields { display: flex; min-width: 0; flex-direction: column; gap: 9px; }
.tunnel-field { display: grid; grid-template-columns: 110px minmax(0, 1fr); gap: 12px; align-items: center; min-width: 0; }
.tunnel-preview { align-self: start; padding-left: 20px; border-left: 1px solid var(--app-border-shadow); }
.tunnel-session-label { overflow-wrap: anywhere; }
.tunnel-advanced { display: grid; gap: 9px; color: var(--app-text-secondary); }
.tunnel-advanced[open] > :not(summary) { margin-top: 9px; }
.tunnel-public { display: flex; gap: 8px; align-items: center; }
.tunnel-editor-footer { display: flex; flex-wrap: wrap; flex-shrink: 0; align-items: center; justify-content: space-between; gap: 12px; border-top: 1px solid var(--app-border-shadow); padding-top: 12px; }
.tunnel-editor-actions { margin-left: auto; display: flex; align-items: center; gap: 6px; }
.tunnel-editor-error { display: flex; min-width: 0; align-items: center; gap: 8px; color: var(--color-danger); overflow-wrap: anywhere; }
@media(max-width: 640px) {
  .tunnel-editor-body { grid-template-columns: 1fr; }
  .tunnel-preview { border-left: 0; border-top: 1px solid var(--app-border-shadow); padding: 12px 0 0; }
  .tunnel-field { grid-template-columns: min(96px, 30%) minmax(0, 1fr); }
}
</style>
