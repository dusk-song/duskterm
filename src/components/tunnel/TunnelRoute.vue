<script setup>
import { computed } from 'vue';
import { ArrowDown, Globe, Monitor, Server } from '@lucide/vue';
import { formatAddress, tunnelTargetAddress } from '@/utils/tunnelPresentation';

const props = defineProps({
  rule: { type: Object, required: true },
  sessionLabel: { type: String, default: '' },
});

const nodes = computed(() => {
  const remote = props.rule.mode === 'remote';
  return [
    {
      icon: remote ? Server : Monitor,
      label: remote ? 'SSH 主机侧监听' : '本机监听',
      value: formatAddress(props.rule.listenHost || '127.0.0.1', props.rule.listenPort),
    },
    { icon: Server, label: '经由 SSH', value: props.sessionLabel || '请选择 SSH 会话' },
    {
      icon: props.rule.mode === 'dynamic' ? Globe : remote ? Monitor : Server,
      label: remote ? '本机目标' : '远端目标',
      value: props.rule.mode === 'dynamic'
        ? tunnelTargetAddress(props.rule)
        : formatAddress(props.rule.targetHost || '待填写', props.rule.targetPort || '待填写'),
    },
  ];
});
const hint = computed(() => {
  if (props.rule.mode === 'dynamic') return '将监听地址填写到应用的 SOCKS5 代理设置。';
  if (props.rule.mode === 'remote') return '从 SSH 主机一侧访问监听地址，流量通过 SSH 转发到本机目标。';
  return '从本机访问监听地址，目标主机地址由 SSH 主机访问。';
});
</script>

<template>
  <section class="tunnel-route" aria-label="转发路径">
    <h3 class="management-section-title">转发路径</h3>
    <ol class="tunnel-route-list">
      <li v-for="(node, index) in nodes" :key="node.label">
        <ArrowDown v-if="index" class="tunnel-route-arrow" :size="16" aria-hidden="true" />
        <div class="tunnel-route-node">
          <component :is="node.icon" class="tunnel-route-icon" :size="18" aria-hidden="true" />
          <div class="tunnel-route-text">
            <span class="management-caption">{{ node.label }}</span>
            <strong class="font-mono">{{ node.value }}</strong>
          </div>
        </div>
      </li>
    </ol>
    <p class="management-caption">{{ hint }}</p>
  </section>
</template>

<style scoped>
.tunnel-route { display: flex; min-width: 0; flex-direction: column; gap: 10px; }
.tunnel-route-list { display: flex; flex-direction: column; gap: 8px; padding: 0; margin: 0; list-style: none; }
.tunnel-route-list li { display: flex; flex-direction: column; gap: 8px; }
.tunnel-route-node { display: flex; align-items: center; gap: 12px; min-width: 0; min-height: 58px; padding: 10px; border: 1px solid var(--app-border-shadow); border-radius: 8px; background: hsl(var(--muted) / .3); }
.tunnel-route-icon { flex-shrink: 0; color: hsl(var(--primary)); }
.tunnel-route-arrow { margin-left: 11px; color: hsl(var(--primary)); }
.tunnel-route-text { display: grid; min-width: 0; gap: 2px; }
.tunnel-route-text strong { overflow-wrap: anywhere; font-weight: 500; }
</style>
