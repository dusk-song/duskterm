import { toast } from '@/composables/useToast';
import { mergeImport, planImport } from '@/utils/knowledgeImport';
import { defineStore } from 'pinia';
import { computed, ref } from 'vue';
import { invokeCommand } from '@/utils/ipc';
import {
  buildCommandKnowledgeIndex,
  deriveKnowledgeSensitiveRules,
  matchKnowledgeTriggers,
  migrateLegacyKnowledgeEntries,
  normalizeKnowledgeEntry,
  searchKnowledgeEntries,
} from '@/utils/commandKnowledge';

const LEGACY_QUICK_COMMANDS_KEY = 'quick-commands-v1';
const LEGACY_BLACKLIST_KEY = 'ssh-command-blacklist';
const MIGRATION_KEY = 'command-knowledge-migrated-v1';

const readLocalJson = (key, fallback) => {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw);
    return parsed ?? fallback;
  } catch {
    return fallback;
  }
};

export const useCommandKnowledgeStore = defineStore('commandKnowledge', () => {
  const entries = ref([]);
  const loaded = ref(false);
  const loading = ref(false);
  const lastError = ref('');

  // 仅空分类与自定义排列属于本机偏好，条目分类随 JSON 导出。
  const categoryKey = 'command-knowledge-categories-v1';
  const storedOrder = readLocalJson(categoryKey, []);
  const categoryOrder = ref(Array.isArray(storedOrder) ? storedOrder.filter(name => typeof name === 'string' && name) : []);
  const categories = computed(() => {
    const names = entries.value.filter(e => !e.ruleKind && e.category).map(e => e.category);
    return [...new Set([...categoryOrder.value, ...names.sort((a, b) => a.localeCompare(b, 'zh-CN'))])];
  });
  function setCategoryOrder(names) {
    const order = [...new Set(names.filter(Boolean))];
    localStorage.setItem(categoryKey, JSON.stringify(order));
    categoryOrder.value = order;
  }

  const index = computed(() => buildCommandKnowledgeIndex(entries.value));
  const sensitiveRules = computed(() => {
    const rules = deriveKnowledgeSensitiveRules(entries.value);
    // 文件读取失败时，对手动提交的命令保留确认步骤，避免空规则静默放行。
    if (lastError.value && !rules.length) rules.push({ pattern: '.+', severity: 'warning' });
    return rules;
  });
  let loadPromise = null;
  let mutationQueue = Promise.resolve();

  function setEntries(nextEntries) {
    entries.value = (nextEntries || []).map((entry) => normalizeKnowledgeEntry(entry));
  }

  function enqueueMutation(task) {
    const operation = mutationQueue.then(task, task);
    mutationQueue = operation.catch(() => {});
    return operation;
  }

  async function persistAllNow(nextEntries) {
    const saved = await invokeCommand('replace_command_knowledge_entries', { entries: nextEntries });
    setEntries(saved || nextEntries);
    return entries.value;
  }

  async function migrateLegacyIfNeeded() {
    if (localStorage.getItem(MIGRATION_KEY) === '1') return false;

    const quickCommands = readLocalJson(LEGACY_QUICK_COMMANDS_KEY, []);
    const blacklistRules = readLocalJson(LEGACY_BLACKLIST_KEY, []);
    if (!Array.isArray(quickCommands) && !Array.isArray(blacklistRules)) {
      localStorage.setItem(MIGRATION_KEY, '1');
      return false;
    }

    const migrated = migrateLegacyKnowledgeEntries({
      existingEntries: entries.value,
      quickCommands: Array.isArray(quickCommands) ? quickCommands : [],
      blacklistRules: Array.isArray(blacklistRules) ? blacklistRules : [],
    });

    if (migrated.length !== entries.value.length) {
      await persistAllNow(migrated);
    }
    localStorage.setItem(MIGRATION_KEY, '1');
    return true;
  }

  async function loadEntries({ force = false } = {}) {
    if (loadPromise) {
      await loadPromise;
      if (!force) return entries.value;
    }
    if (loaded.value && !force) return entries.value;

    loading.value = true;
    lastError.value = '';
    loadPromise = (async () => {
      try {
        const data = await invokeCommand('load_command_knowledge');
        if (!Array.isArray(data)) throw new Error('命令知识库格式错误');
        setEntries(data);
        await migrateLegacyIfNeeded();
        loaded.value = true;
        return entries.value;
      } catch (error) {
        loaded.value = false;
        lastError.value = String(error || '');
        console.error('Load command knowledge failed:', error);
        toast.error('加载命令知识库失败');
        return entries.value;
      } finally {
        loading.value = false;
        loadPromise = null;
      }
    })();
    return loadPromise;
  }

  async function ensureReady() {
    await loadEntries();
    if (!loaded.value) throw new Error(lastError.value || '知识库未就绪');
  }

  function saveEntry(entry) {
    return enqueueMutation(async () => {
      await ensureReady();
      const live = entries.value.find(e => e.id === entry.id);
      if (entry.id && !live) throw new Error('条目已被删除');
      // 编辑期间可能已填入过命令，不用旧草稿覆盖统计。
      const normalized = normalizeKnowledgeEntry(live
        ? { ...entry, usageCount: live.usageCount, lastUsedAt: live.lastUsedAt } : entry);
      const saved = normalizeKnowledgeEntry(await invokeCommand('save_command_knowledge_entry', { entry: normalized }));
      if (live) entries.value.splice(entries.value.indexOf(live), 1, saved);
      else entries.value.unshift(saved);
      return saved;
    });
  }

  function deleteEntry(id) {
    return enqueueMutation(async () => {
      await ensureReady();
      await invokeCommand('delete_command_knowledge_entry', { id });
      entries.value = entries.value.filter(entry => entry.id !== id);
    });
  }

  function recordUsage(id) {
    return enqueueMutation(async () => {
      await ensureReady();
      const entry = entries.value.find(item => item.id === id);
      if (!entry || entry.ruleKind) return;
      const stats = await invokeCommand('record_command_knowledge_usage', { id, usageCount: entry.usageCount });
      Object.assign(entry, stats);
    });
  }

  function changeEntries(ids, patch) {
    const selected = new Set(ids);
    return enqueueMutation(async () => {
      await ensureReady();
      const next = entries.value.flatMap(entry => {
        if (!selected.has(entry.id)) return [entry];
        return patch ? [{ ...entry, ...patch, updatedAt: Date.now() }] : [];
      });
      await persistAllNow(next);
    });
  }

  function search(query, options) {
    return searchKnowledgeEntries(index.value, query, Infinity, options);
  }

  function matchTriggers(query, limit) {
    return matchKnowledgeTriggers(index.value, query, limit);
  }

  function exportTo(targetPath, ids) {
    return enqueueMutation(async () => {
      await ensureReady();
      await invokeCommand('export_command_knowledge_to', { targetPath, ids });
    });
  }

  async function previewImport(sourcePath) {
    await ensureReady();
    const file = await invokeCommand('preview_command_knowledge_import', { sourcePath });
    return { ...planImport(entries.value, file.entries), invalid: file.invalid };
  }

  function applyImport(preview, strategy) {
    return enqueueMutation(async () => {
      await ensureReady();
      await persistAllNow(mergeImport(entries.value, preview, strategy));
    });
  }

  function restoreBackup() {
    return enqueueMutation(async () => {
      if (loadPromise) await loadPromise;
      setEntries(await invokeCommand('restore_command_knowledge'));
      loaded.value = true;
      lastError.value = '';
    });
  }

  return {
    entries,
    loaded,
    loading,
    lastError,
    index,
    sensitiveRules,
    loadEntries,
    saveEntry,
    deleteEntry,
    recordUsage,
    search,
    matchTriggers,
    exportTo,
    previewImport,
    applyImport,
    changeEntries,
    restoreBackup,
    categories,
    setCategoryOrder,
  };
});
