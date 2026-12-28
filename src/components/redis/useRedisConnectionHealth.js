import { ref, watch } from 'vue';
import { invokeCommand } from '@/utils/ipc';
import { redisReconnectDelay } from './redisRecovery';

// 只在可见面板探测。切换会话、关闭或卸载时由 watcher 清理旧定时器。
export function useRedisConnectionHealth(props, redis, db, connected, saving, dbPending) {
  const retryDelay = ref(null);
  let retryAttempts = 0;
  watch([() => props.active, () => props.session.status, () => props.session.closing], ([active, status, closing], _, onCleanup) => {
    retryDelay.value = null;
    if (!active || closing) return;
    let timer;
    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
      clearTimeout(timer);
    });

    if (status === 'disconnected') {
      retryDelay.value = redisReconnectDelay(props.session, retryAttempts);
      if (retryDelay.value === null) return;
      const retry = () => {
        if (saving.value || dbPending.value) {
          timer = setTimeout(retry, 1000);
          return;
        }
        retryAttempts += 1;
        void redis.connect(props.session.id, { automatic: true });
      };
      timer = setTimeout(retry, retryDelay.value);
      return;
    }

    if (status !== 'connected') return;
    retryAttempts = 0;
    const probe = async () => {
      if (!saving.value && !dbPending.value) {
        const id = props.session.id;
        const generation = props.session.generation;
        const targetDb = db.value;
        try {
          const health = await invokeCommand('redis_ping', { id, db: targetDb });
          if (!cancelled && targetDb === db.value) redis.reportHealth(id, generation, health);
        } catch (cause) {
          if (!cancelled && targetDb === db.value) redis.reportFailure(id, generation, cause, true);
        }
      }
      if (!cancelled && connected.value) timer = setTimeout(probe, 15000);
    };
    timer = setTimeout(probe, 15000);
  }, { immediate: true });
  return retryDelay;
}
