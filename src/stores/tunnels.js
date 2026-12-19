import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { openUrl } from '@tauri-apps/plugin-opener';
import { confirm } from '@/composables/useConfirm';
import { toast } from '@/composables/useToast';
import { invokeCommand, listenEvent } from '@/utils/ipc';
import { tunnelAccessAddress, tunnelPublicBind, tunnelRiskReasons } from '@/utils/tunnelPresentation';

export const useTunnelStore = defineStore('tunnels', () => {
  const configs = ref([]);
  const runtimes = ref([]);
  const failures = ref({});
  const pending = ref(new Set());
  const checking = ref(new Set());
  const loading = ref(false);
  let subscription = null;
  let loadId = 0;
  let configVersion = 0;
  let runtimeEvents = [];
  let loadingRuntime = false;
  const ended = new Set();

  function applyRuntime(info) {
    if (!info?.id) return;
    if (info.status === 'failed' || info.status === 'stopped') {
      const previous = runtimes.value.find((item) => item.id === info.id);
      if (info.temporary && info.status === 'failed' && previous?.status === 'running') {
        toast.error(`临时隧道 ${info.name} 已断开：${info.error}`);
      }
      ended.add(info.id);
      if (ended.size > 512) ended.delete(ended.values().next().value);
      runtimes.value = runtimes.value.filter((item) => item.id !== info.id);
      if (info.configId) {
        if (info.status === 'failed') failures.value[info.configId] = info.error || '隧道异常';
        else delete failures.value[info.configId];
      }
      return;
    }
    if (ended.has(info.id)) return;
    if (info.configId) delete failures.value[info.configId];
    const index = runtimes.value.findIndex((item) => item.id === info.id);
    if (index < 0) runtimes.value.push(info);
    else runtimes.value[index] = info;
  }

  function ensureListening() {
    if (!subscription) {
      subscription = listenEvent('tunnel-state-changed', (info) => {
        if (loadingRuntime) runtimeEvents.push(info);
        applyRuntime(info);
      }).catch((error) => {
        subscription = null;
        throw error;
      });
    }
    return subscription;
  }

  async function refresh() {
    const id = ++loadId;
    loading.value = true;
    try {
      await ensureListening();
      if (id !== loadId) return;
      loadingRuntime = true;
      const loadedConfigVersion = configVersion;
      runtimeEvents = [];
      const [saved, running] = await Promise.allSettled([
        invokeCommand('list_tunnel_configs'),
        invokeCommand('list_tunnels'),
      ]);
      if (id !== loadId) return;
      if (saved.status === 'fulfilled' && loadedConfigVersion === configVersion) {
        configs.value = saved.value;
        const ids = new Set(configs.value.map((config) => config.id));
        for (const key of Object.keys(failures.value)) {
          if (!ids.has(key)) delete failures.value[key];
        }
      }
      if (running.status === 'fulfilled') {
        runtimes.value = running.value.filter((item) => !ended.has(item.id));
        for (const info of runtimeEvents) applyRuntime(info);
      }
      if (saved.status === 'rejected') throw saved.reason;
      if (running.status === 'rejected') throw running.reason;
    } finally {
      if (id === loadId) {
        loadingRuntime = false;
        runtimeEvents = [];
        loading.value = false;
      }
    }
  }

  const rows = computed(() => {
    const byConfig = new Map(runtimes.value.filter((runtime) => runtime.configId)
      .map((runtime) => [runtime.configId, runtime]));
    const saved = configs.value.map((config) => {
      const runtime = byConfig.get(config.id);
      return {
        ...config,
        ...runtime,
        key: config.id,
        configId: config.id,
        profileId: config.sessionId,
        config,
        runtimeId: runtime?.id,
        status: runtime?.status || (failures.value[config.id] ? 'failed' : 'stopped'),
        error: runtime?.error || failures.value[config.id] || '',
        temporary: false,
      };
    });
    return [
      ...saved,
      ...runtimes.value.filter((runtime) => !runtime.configId || !configs.value.some((config) => config.id === runtime.configId))
        .map((runtime) => ({ ...runtime, key: runtime.id, runtimeId: runtime.id, temporary: !!runtime.temporary })),
    ];
  });

  const runningCount = computed(() => runtimes.value.filter((item) => item.status === 'running').length);
  const isPending = (key) => pending.value.has(key);
  const isChecking = (key) => checking.value.has(key);

  async function confirmStart(rule) {
    if (tunnelPublicBind(rule) && !rule.allowPublicBind) {
      throw new Error('请先在高级选项中允许非回环地址监听');
    }
    const reasons = tunnelRiskReasons(rule);
    if (!reasons.length) return true;
    try {
      await confirm({
        title: '确认高风险隧道配置',
        content: `检测到以下风险：${reasons.join('；')}。确认后继续启动。`,
        okText: '继续启动',
        cancelText: '取消',
        danger: true,
      });
      return true;
    } catch {
      return false;
    }
  }

  async function saveRule(config) {
    const saved = await invokeCommand('save_tunnel_config', { config });
    configVersion += 1;
    const index = configs.value.findIndex((item) => item.id === saved.id);
    if (index < 0) configs.value.push(saved);
    else configs.value[index] = saved;
    delete failures.value[saved.id];
    return saved;
  }

  async function startSaved(config, { confirmed = false } = {}) {
    const key = config.id;
    if (isPending(key) || runtimes.value.some((item) => item.configId === key)) return null;
    if (!confirmed && !await confirmStart(config)) return null;
    // The confirmation dialog itself may have been open while another view started this rule.
    if (isPending(key) || runtimes.value.some((item) => item.configId === key)) return null;
    pending.value.add(key);
    delete failures.value[key];
    try {
      await ensureListening();
      const info = await invokeCommand('start_tunnel_from_config', { configId: key });
      applyRuntime(info);
      return info;
    } catch (error) {
      failures.value[key] = String(error);
      throw error;
    } finally {
      pending.value.delete(key);
    }
  }

  async function startTemporary(rule, session) {
    if (!await confirmStart(rule)) return null;
    await ensureListening();
    const info = await invokeCommand('start_tunnel', {
      request: {
        ...rule,
        id: null,
        configId: null,
        temporary: true,
        sessionId: session.id,
        profileId: session.config?.id || null,
        sessionName: session.name,
        host: session.config.host,
        port: session.config.port,
        username: session.config.username,
      },
    });
    applyRuntime(info);
    return info;
  }

  async function stopRule(rule) {
    if (!rule.runtimeId || isPending(rule.key)) return;
    pending.value.add(rule.key);
    try {
      await invokeCommand('stop_tunnel', { id: rule.runtimeId });
      applyRuntime({ ...rule, id: rule.runtimeId, status: 'stopped' });
    } finally {
      pending.value.delete(rule.key);
    }
  }

  async function deleteRule(rule) {
    if (!rule.configId || isPending(rule.key)) return;
    pending.value.add(rule.key);
    try {
      const active = runtimes.value.find((item) => item.configId === rule.configId);
      if (active) {
        await invokeCommand('stop_tunnel', { id: active.id });
        applyRuntime({ ...active, status: 'stopped' });
      }
      await invokeCommand('delete_tunnel_config', { id: rule.configId });
      configVersion += 1;
      configs.value = configs.value.filter((item) => item.id !== rule.configId);
      delete failures.value[rule.configId];
    } finally {
      pending.value.delete(rule.key);
    }
  }

  async function checkTarget(rule) {
    if (!rule.runtimeId || isPending(rule.key) || isChecking(rule.key)) return null;
    checking.value.add(rule.key);
    try {
      const info = await invokeCommand('check_tunnel_target', { id: rule.runtimeId });
      applyRuntime(info);
      return info;
    } finally {
      checking.value.delete(rule.key);
    }
  }

  async function stopAll() {
    const current = rows.value.filter((rule) => rule.runtimeId);
    if (current.some((rule) => isPending(rule.key) || rule.status === 'starting')) return;
    for (const rule of current) pending.value.add(rule.key);
    try {
      await invokeCommand('stop_all_tunnels');
      await refresh();
    } finally {
      for (const rule of current) pending.value.delete(rule.key);
    }
  }

  async function copyAddress(rule) {
    await navigator.clipboard.writeText(tunnelAccessAddress(rule));
    toast.success('访问地址已复制');
  }

  async function openWeb(rule) {
    if (rule.mode !== 'local' || !['http', 'https'].includes(rule.accessScheme) || rule.status !== 'running') return;
    await openUrl(tunnelAccessAddress(rule));
  }

  return {
    configs, runtimes, rows, runningCount, loading, isPending, isChecking,
    refresh, confirmStart, saveRule, startSaved, startTemporary, stopRule, stopAll, deleteRule, checkTarget, copyAddress, openWeb,
  };
});
