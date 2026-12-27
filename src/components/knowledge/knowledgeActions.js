import { toast } from '@/composables/useToast';

export async function copyCommand(command) {
  try {
    await navigator.clipboard.writeText(command);
    toast.success('命令已复制');
  } catch { toast.error('复制失败'); }
}

export async function toggleFavorite(store, entry) {
  try {
    await store.saveEntry({ ...entry, favorite: !entry.favorite });
  } catch (error) { toast.error('收藏更新失败 · ' + error); }
}

export function duplicateEntry(entry) {
  const { id, createdAt, updatedAt, usageCount, lastUsedAt, legacySource, ...draft } = entry;
  return { ...draft, title: entry.title + ' 副本', trigger: '', favorite: false };
}
