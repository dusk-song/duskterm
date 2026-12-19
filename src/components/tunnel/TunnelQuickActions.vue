<script setup>
import { computed, ref, watch } from 'vue';
import { Copy, ExternalLink, List, LoaderCircle, Network, Play, Plus, Square } from '@lucide/vue';
import { PopoverAnchor, PopoverContent, PopoverPortal, PopoverRoot } from 'reka-ui';
import IconButton from '@/components/common/IconButton.vue';
import { TooltipHint } from '@/components/ui/tooltip';
import { useTunnelStore } from '@/stores/tunnels';
import { toast } from '@/composables/useToast';
import { formatAddress, tunnelAccessAddress, tunnelAccessHost, tunnelHasError, tunnelModeLabel, tunnelTargetStatus, TUNNEL_STATUS_LABELS } from '@/utils/tunnelPresentation';

const props = defineProps({ session: { type: Object, required: true } });
const open = ref(false);
const store = useTunnelStore();
const profileId = computed(() => props.session?.config?.id || '');
const rows = computed(() => store.rows.filter((rule) => rule.temporary
  ? rule.sessionId === props.session.id
  : !!profileId.value && rule.profileId === profileId.value).sort((a,b) => {
    const rank = (rule) => tunnelHasError(rule) ? 0 : rule.status === 'running' ? 1 : 2;
    return rank(a) - rank(b) || a.name.localeCompare(b.name, 'zh-CN');
  }));
const runningCount = computed(() => rows.value.filter((rule) => rule.status === 'running').length);
const errorCount = computed(() => rows.value.filter(tunnelHasError).length);

watch(() => props.session.id, () => { open.value = false; });
watch(open, async (visible) => {
  if (!visible) return;
  try { await store.refresh(); }
  catch (error) { toast.error(`读取隧道失败：${String(error)}`); }
});

function manage(mode) {
  open.value = false;
  window.dispatchEvent(new CustomEvent('app:open-tunnel', {
    detail: { mode, profileId: profileId.value, runtimeSessionId: props.session.id },
  }));
}
async function operate(action, message) {
  try {
    const result = await action();
    if (message && result !== null) toast.success(message);
  } catch (error) {
    toast.error(String(error?.message || error));
  }
}
</script>

<template>
  <div class="tunnel-quick-actions">
    <PopoverRoot v-model:open="open">
      <PopoverAnchor as-child>
        <span class="tunnel-quick-anchor">
          <TooltipHint text="当前会话隧道" side="bottom">
            <button type="button" class="tunnel-quick-trigger"
              :class="{ 'is-open': open, 'has-running': runningCount > 0 }"
              :aria-label="`当前会话隧道（${runningCount}/${rows.length} 运行中）`" :aria-expanded="open"
              aria-haspopup="dialog" @mousedown.stop @click.stop="open = !open">
              <Network :size="15" stroke-width="1.9" />
              <span v-if="runningCount || errorCount" class="tunnel-running-dot" :class="{ 'has-error': errorCount }" aria-hidden="true" />
            </button>
          </TooltipHint>
        </span>
      </PopoverAnchor>
      <PopoverPortal>
        <PopoverContent side="bottom" align="end" :side-offset="5" :collision-padding="12"
          class="tunnel-quick-popover" @mousedown.stop @open-auto-focus.prevent>
          <header class="tunnel-quick-header">
            <div>
              <strong>当前会话隧道</strong>
              <span class="tunnel-muted">{{ runningCount }} 个运行中</span>
            </div>
            <div class="tunnel-quick-row-actions">
              <IconButton :icon="Plus" size="sm" aria-label="临时转发" :disabled="session.status !== 'connected'" :action="() => manage('temporary')" />
              <IconButton :icon="List" size="sm" aria-label="管理当前会话规则" :action="() => manage('manage')" />
            </div>
          </header>

          <div class="tunnel-quick-list">
            <div v-for="rule in rows" :key="rule.key" class="tunnel-quick-row">
              <div class="tunnel-quick-main">
                <TooltipHint :text="rule.name"><strong class="tunnel-quick-name">{{ rule.name }}</strong></TooltipHint>
                <span class="tunnel-muted">{{ tunnelModeLabel(rule.mode) }} · {{ rule.temporary ? '临时' : '独立规则' }} ·
                  <span :class="{ 'tunnel-running': rule.status === 'running', 'tunnel-error': tunnelHasError(rule) }">{{ TUNNEL_STATUS_LABELS[rule.status] }}</span>
                </span>
                <TooltipHint :text="tunnelAccessAddress(rule)" align="start">
                  <span class="tunnel-quick-address font-mono">{{ formatAddress(tunnelAccessHost(rule.listenHost), rule.listenPort) }}</span>
                </TooltipHint>
                <TooltipHint v-if="tunnelHasError(rule)" :text="rule.error || rule.targetError">
                  <span class="tunnel-error tunnel-quick-address">{{ rule.error || tunnelTargetStatus(rule) }}</span>
                </TooltipHint>
              </div>
              <div class="tunnel-quick-row-actions">
                <IconButton v-if="rule.status === 'running'" :icon="Copy" size="sm" aria-label="复制访问地址" :action="() => operate(() => store.copyAddress(rule))" />
                <IconButton v-if="rule.status === 'running' && rule.mode === 'local' && rule.accessScheme" :icon="ExternalLink" size="sm" aria-label="打开网页" :action="() => operate(() => store.openWeb(rule))" />
                <IconButton v-if="store.isPending(rule.key) || rule.status === 'starting'" :icon="LoaderCircle" size="sm" aria-label="正在处理" disabled />
                <IconButton v-else-if="rule.status === 'running'" :icon="Square" size="sm" aria-label="停止隧道" :action="() => operate(() => store.stopRule(rule), '隧道已停止')" />
                <IconButton v-else-if="rule.config" :icon="Play" size="sm" aria-label="启动隧道" :action="() => operate(() => store.startSaved(rule.config), '隧道已启动')" />
              </div>
            </div>
            <p v-if="!rows.length" class="tunnel-quick-empty">{{ store.loading ? '正在读取隧道…' : '当前会话还没有隧道规则' }}</p>
          </div>
        </PopoverContent>
      </PopoverPortal>
    </PopoverRoot>
  </div>
</template>

<style scoped>
.tunnel-quick-actions { position: absolute; z-index: 21; top: 8px; right: 52px; }
.tunnel-quick-anchor { display: inline-flex; }
.tunnel-quick-trigger {
  display: inline-flex; position: relative; align-items: center; justify-content: center;
  width: 28px; height: 28px; padding: 0; border: 1px solid var(--app-border-shadow); border-radius: 7px;
  color: var(--app-terminal-close-color); background: var(--app-terminal-close-bg); box-shadow: var(--app-control-shadow);
  opacity: .82; transition: color var(--app-motion-control), background var(--app-motion-control), opacity var(--app-motion-control);
}
.tunnel-quick-trigger:hover, .tunnel-quick-trigger:focus-visible, .tunnel-quick-trigger.is-open {
  color: var(--app-terminal-close-hover-color); background: var(--app-terminal-close-hover-bg); opacity: 1;
}
.tunnel-quick-trigger.is-open, .tunnel-quick-trigger.has-running { color: hsl(var(--primary)); }
.tunnel-quick-trigger:focus-visible { outline: none; box-shadow: var(--app-focus-shadow); }
.tunnel-running-dot { position: absolute; top: 4px; right: 4px; width: 5px; height: 5px; border-radius: 50%; background: var(--app-toast-success); }
.tunnel-running-dot.has-error { background: var(--color-danger); }
:global(.tunnel-quick-popover) {
  z-index: var(--z-select); width: min(370px, calc(100vw - 28px)); overflow: hidden;
  border: 1px solid var(--app-border-dark); border-radius: 11px; color: hsl(var(--popover-foreground));
  background: hsl(var(--popover)); box-shadow: var(--niri-shadow-dialog); outline: none;
}
.tunnel-quick-header { display: flex; align-items: center; justify-content: space-between; gap: 10px; border-bottom: 1px solid var(--app-border-shadow); padding: 10px 12px; }
.tunnel-quick-header strong { font-weight: 600; }
.tunnel-quick-header .tunnel-muted { margin-left: 8px; }
.tunnel-quick-list { max-height: min(360px, calc(100vh - 90px)); overflow-y: auto; }
.tunnel-quick-row { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 8px; align-items: center; padding: 9px 12px; border-bottom: 1px solid var(--app-border-shadow); }
.tunnel-quick-row:last-child { border-bottom: 0; }
.tunnel-quick-main { display: flex; min-width: 0; flex-direction: column; gap: 3px; }
.tunnel-quick-name { font-weight: 500; }
.tunnel-quick-name,.tunnel-quick-address { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.tunnel-quick-row-actions { display: flex; align-items: center; gap: 3px; }
.tunnel-muted,.tunnel-quick-empty { color: var(--app-text-secondary); font-size: var(--app-font-caption-size); }
.tunnel-running { color: var(--app-toast-success); }
.tunnel-error { color: var(--color-danger); }
.tunnel-quick-empty { padding: 16px 12px; }
</style>
