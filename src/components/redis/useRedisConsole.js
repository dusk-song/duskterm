import { Channel } from '@tauri-apps/api/core';
import { computed, onBeforeUnmount, ref, shallowReactive, shallowRef, watch } from 'vue';
import { useSecurityStore } from '@/stores/security';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { toast } from '@/composables/useToast';
import { commandArgs, encodeText } from './redisBytes';
import { consoleVerificationTargets } from './redisVerification';
import { consoleRisk, privateCommand, syncKeyCommands } from './redisConsolePolicy';
import { redisErrorMessage } from './redisRecovery';

export function useRedisConsole({ props, db, page, connected, saving, allowed, redis, request, syncConsoleKey, switchDb }) {
  const knowledge = useCommandKnowledgeStore();
  const security = useSecurityStore();
  const states = new Map();
  const confirmation = shallowRef(null);
  const password = ref('');
  const verifying = ref(false);
  const remember = ref(true);
  let sequence = 0;
  const streaming = ref(false);
  async function stopFeed() {
    if (!streaming.value) return;
    try { await request('redis_stop_feed'); }
    catch (error) { if (connected.value) toast.error(redisErrorMessage(error)); }
  }
  onBeforeUnmount(stopFeed);
  const current = computed(() => {
    if (!states.has(db.value)) states.set(db.value, shallowReactive({ command: '', history: [], log: [] }));
    return states.get(db.value);
  });
  const valid = ctx => props.active && page.value === 'console' && connected.value
    && db.value === ctx.database && props.session.generation === ctx.generation;
  function cancel() {
    confirmation.value = null;
    password.value = '';
  }
  watch([() => props.active, page, db, connected, () => props.session.generation], () => { cancel(); void stopFeed(); });
  function toggleHistory() {
    remember.value = !remember.value;
    if (!remember.value) for (const state of states.values()) state.history = [];
  }

  async function run() {
    const state = current.value;
    const command = state.command.trim();
    const ctx = { database: db.value, generation: props.session.generation, command, state, expectedPrimary: props.session.primary };
    if (streaming.value && /^(?:P?UNSUBSCRIBE|QUIT|RESET)$/i.test(command)) return stopFeed();
    if (!valid(ctx) || streaming.value || !command || confirmation.value || state.log.at(-1)?.pending) return;
    try {
      ctx.args = commandArgs(command);
      if (!ctx.args[0]) throw new Error('请输入命令');
      if (!knowledge.loaded || knowledge.loading) await knowledge.loadEntries();
      if (!knowledge.loaded) throw new Error('无法读取知识库规则，请重试');
      if (!valid(ctx) || state.command.trim() !== command || state.log.at(-1)?.pending || confirmation.value) return;
      ctx.secret = privateCommand(ctx.args);
      const match = consoleRisk(command, ctx.args, knowledge.sensitiveRules);
      if (match) {
        confirmation.value = { ...ctx, critical: match.severity === 'critical' };
        return;
      }
      await execute(ctx);
    } catch (error) {
      toast.error(redisErrorMessage(error));
    }
  }

  async function confirm() {
    const ctx = confirmation.value;
    if (!ctx || !valid(ctx) || verifying.value) return;
    verifying.value = true;
    try {
      if (ctx.critical && (!security.hasPassword || !password.value || !await security.verifyPassword(password.value))) {
        toast.warning('请验证应用密码');
        return;
      }
      if (confirmation.value !== ctx || !valid(ctx)) return;
      cancel();
      await execute(ctx);
    } finally {
      password.value = '';
      verifying.value = false;
    }
  }

  async function execute({ state, database, generation, command, args, secret, expectedPrimary }) {
    const verb = args[0].toUpperCase();
    if (verb === 'SELECT') {
      if (args.length !== 2 || props.session.config.redis?.mode === 'cluster') return toast.warning('SELECT 需要一个 DB 编号，集群仅支持 DB 0');
      state.command = '';
      return switchDb(args[1]);
    }
    const entry = { id: ++sequence, command: secret ? verb + ' [已隐藏]' : command.slice(0, 2048), result: '执行中…', pending: true };
    state.log = [...state.log.slice(-19), entry];
    state.command = '';
    if (remember.value && !secret && command.length <= 8192) {
      state.history = [command, ...state.history.filter(item => item !== command)].slice(0, 50);
    }
    if (['SUBSCRIBE', 'PSUBSCRIBE', 'MONITOR'].includes(verb)) {
      const channel = new Channel();
      streaming.value = true;
      entry.result = '';
      channel.onmessage = text => {
        if (!streaming.value || !valid({ database, generation })) return;
        entry.result = (entry.result + text + '\n').slice(-65536);
        state.log = [...state.log];
      };
      try {
        await request('redis_feed', { args, channel }, database);
        entry.result += '已停止';
      } catch (cause) {
        entry.failed = true;
        entry.result += redisErrorMessage(cause);
      } finally {
        streaming.value = false;
        entry.pending = false;
        state.log = [...state.log];
      }
      return;
    }
    const canMutate = allowed.value;
    const send = operationId => request('redis_console', { args, operationId, expectedPrimary }, database);
    const keyCommand = args.length > 1 && syncKeyCommands.has(verb);
    const targets = keyCommand ? consoleVerificationTargets(args) : [{ command: verb }];
    if (canMutate) saving.value = true;
    try {
      const result = canMutate ? await redis.executeWrite(props.session.config, database, targets, send) : await send(null);
      entry.result = String(result ?? '');
      if (canMutate && keyCommand && result !== 'QUEUED') await syncConsoleKey(encodeText(args[1]), database, generation);
    } catch (error) {
      entry.result = redisErrorMessage(error);
      entry.failed = true;
    } finally {
      entry.pending = false;
      state.log = [...state.log];
      if (canMutate) saving.value = false;
    }
  }
  return { current, confirmation, streaming, stopFeed, run, confirm, cancel, password, security, verifying, remember, toggleHistory };
}
