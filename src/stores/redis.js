import { defineStore } from 'pinia';
import { reactive } from 'vue';
import { invokeCommand } from '@/utils/ipc';
import { toast } from '@/composables/useToast';
import { isRedisConnectionError, redisErrorMessage, sameRedisPrimary } from '@/components/redis/redisRecovery';
import { useWorkspaceStore } from './workspace';
import { useSshStore } from './ssh';
import { loadMainUiSettings } from '@/utils/mainUi';

export const isRedisProfile = config => String(config?.protocol || '').trim().toLowerCase() === 'redis';
export const redisModeLabels = { standalone: '单机', sentinel: '哨兵', cluster: '集群' };

function writeTarget(config, db) {
  return JSON.stringify([config.id, config.host, config.port, config.redis?.mode ?? 'standalone',
    config.redis?.sentinelService ?? '', config.redis?.sshSessionId ?? '', config.redis?.nodeMappings ?? [], db]);
}

export const useRedisStore = defineStore('redis', () => {
  const workspace = useWorkspaceStore();
  const sessions = reactive({});
  const connections = new Map();
  const guards = new Map();
  const closing = new Set();
  const writes = reactive(new Map());

  function getWrite(config, db) {
    return writes.get(writeTarget(config, db));
  }

  async function executeWrite(config, db, targets, send) {
    const target = writeTarget(config, db);
    if (config.redis?.readOnly) throw new Error('当前 Redis 会话为只读');
    if (writes.has(target)) throw new Error('请先处理此数据库正在执行或待核实的写入');
    const operationId = crypto.randomUUID();
    const record = { operationId, targets, pending: true };
    writes.set(target, record);
    try {
      const result = await send(operationId);
      const unknown = Array.isArray(result) ? new Set(result.filter(row => row.status === 'unknown').map(row => row.key)) : null;
      if (unknown?.size) {
        writes.set(target, { ...record, targets: targets.filter(item => unknown.has(item.key)), pending: false });
      } else {
        writes.delete(target);
      }
      return result;
    } catch (error) {
      if (error?.code === 'command_rejected' || error?.code === 'TAURI_UNAVAILABLE') {
        writes.delete(target);
        throw error;
      }
      writes.set(target, { ...record, pending: false });
      if (error?.code === 'write_unknown') throw error;
      throw new Error('Redis 写入结果未知，请重新读取目标键后核实');
    }
  }

  function confirmWrite(config, db, operationId) {
    const target = writeTarget(config, db);
    const record = writes.get(target);
    if (!record || record.operationId !== operationId || record.pending) return false;
    return writes.delete(target);
  }

  async function connect(id, { automatic = false } = {}) {
    const session = sessions[id];
    if (!session || closing.has(id) || connections.has(id)) return;
    const reconnecting = session.generation > 0;
    const key = `redis-connect:${id}`;
    const loadingToast = automatic ? null : toast.loading({
      content: `${session.name} · ${reconnecting ? '正在重连…' : '正在连接…'}`, key, duration: 0,
    });
    session.status = 'connecting';
    session.error = '';
    session.errorCode = null;
    const pending = (async () => {
      try {
        if (reconnecting) await invokeCommand('redis_disconnect', { id });
        if (session.closing) return;
        const health = await invokeCommand('redis_connect', { id, profileId: session.config.id, endpoint: session.config });
        if (session.closing) {
          // IPC 可能乱序，连接请求晚于取消登记时再释放一次。
          await invokeCommand('redis_disconnect', { id });
          return;
        }
        session.primary = health?.primary ?? null;
        session.capabilities = health?.capabilities ?? null;
        session.generation += 1;
        session.status = 'connected';
        if (sessions[id]) {
          toast.success({ content: `${session.name} · ${reconnecting ? '已恢复连接' : '连接成功'}`, key });
        }
        const recent = loadMainUiSettings().recentSessions;
        if (recent.enabled && !automatic) {
          void invokeCommand('record_session_connection', { id: session.config.id, limit: recent.limit })
            .then(() => useSshStore().loadSavedSessions({ force: true }))
            .catch(error => toast.warning(`连接成功，最近会话记录更新失败：${redisErrorMessage(error)}`));
        }
      } catch (error) {
        if (session.closing) return;
        session.error = redisErrorMessage(error);
        session.errorCode = error?.code;
        session.status = 'disconnected';
        if (sessions[id] && (!automatic || !isRedisConnectionError(error, true))) {
          toast.error({ content: `${session.name} · ${session.error}`, key, duration: 4000 });
        }
      } finally {
        if (session.closing && loadingToast !== null) toast.remove(loadingToast);
      }
    })();
    connections.set(id, pending);
    await pending;
    connections.delete(id);
  }

  function reportFailure(id, generation, cause, includeTimeout = false) {
    const session = sessions[id];
    if (session?.status !== 'connected' || session.generation !== generation ||
      !isRedisConnectionError(cause, includeTimeout)) return;
    session.error = redisErrorMessage(cause);
    session.errorCode = cause?.code;
    session.status = 'disconnected';
    toast.warning({ content: `${session.name} · ${session.error}`, key: `redis-connect:${id}`, duration: 4000 });
  }

  function reportHealth(id, generation, health) {
    const session = sessions[id];
    if (session?.status !== 'connected' || session.generation !== generation ||
      !health?.primary || sameRedisPrimary(session.primary, health.primary)) return;
    const previousPrimary = session.primary;
    session.primary = health.primary;
    session.generation += 1;
    if (previousPrimary) toast.info(`${session.name} · 主节点已切换`);
  }

  function open(config) {
    const id = crypto.randomUUID();
    sessions[id] = { id, kind: 'redis', name: config.name, config, status: 'connecting', primary: null, capabilities: null, generation: 0, error: '' };
    workspace.add(id, 'redis');
    void connect(id);
    return id;
  }

  function guardClose(id, guard) {
    if (guard) guards.set(id, guard);
    else guards.delete(id);
  }

  async function close(id) {
    const session = sessions[id];
    if (!session || closing.has(id)) return false;
    closing.add(id);
    try {
      const guard = guards.get(id);
      if (guard && !await guard()) return false;
      session.closing = true;
      // 先通知后端取消建连。迟到的响应由 connect 中的 closing 校验丢弃。
      await invokeCommand('redis_disconnect', { id });
      delete sessions[id];
      workspace.remove(id);
      return true;
    } catch (error) {
      session.status = 'disconnected';
      session.error = redisErrorMessage(error);
      toast.error(`关闭 Redis 会话失败：${session.error}`);
      return false;
    } finally {
      if (sessions[id]) session.closing = false;
      closing.delete(id);
    }
  }

  function activate(id) {
    workspace.activeId = id;
  }

  return { sessions, open, connect, reportFailure, reportHealth, close, guardClose, activate,
    getWrite, executeWrite, confirmWrite };
});
