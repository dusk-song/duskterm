<script setup>
import { computed, ref } from 'vue';
import { open, save } from '@tauri-apps/plugin-dialog';
import Button from '@/components/ui/button/Button.vue';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { toast } from '@/composables/useToast';

const emit = defineEmits(['imported']);
const store = useCommandKnowledgeStore();
const previewing = defineModel('previewing', { type: Boolean });
const preview = ref(null);
function cancel() {
  if (busy.value) return;
  previewing.value = false;
  preview.value = null;
}
const strategy = ref('skip');
const busy = ref(false);
const count = computed(() => preview.value.added.length + (strategy.value === 'skip' ? 0 : preview.value.conflicts.length));
const filters = [{ name: 'JSON', extensions: ['json'] }];

async function exportFile(ids) {
  if (busy.value) return;
  busy.value = true;
  try {
    const path = await save({ defaultPath: 'command-knowledge.json', filters });
    if (!path) return;
    await store.exportTo(path.path || path, ids);
    toast.success('知识库已导出');
  } catch (e) { toast.error('导出失败 · ' + e); }
  finally { busy.value = false; }
}
async function importFile() {
  if (busy.value) return;
  busy.value = true;
  try {
    const path = await open({ multiple: false, directory: false, filters });
    if (!path) return;
    strategy.value = 'skip';
    preview.value = await store.previewImport(path.path || path);
    previewing.value = true;
  } catch (e) { toast.error('读取失败 · ' + e); }
  finally { busy.value = false; }
}
async function apply() {
  if (busy.value || !count.value) return;
  busy.value = true;
  try {
    await store.applyImport(preview.value, strategy.value);
    toast.success('已导入 ' + count.value + ' 条');
    preview.value = null;
    previewing.value = false;
    emit('imported');
  } catch (e) { toast.error('导入失败 · ' + e); }
  finally { busy.value = false; }
}
defineExpose({ exportFile, importFile });
</script>

<template>
  <section v-if="preview && previewing" class="mx-auto flex min-h-0 w-full max-w-3xl flex-1 flex-col gap-4 overflow-auto p-5">
    <div class="flex flex-wrap gap-4 text-xs">
      <span>新增 {{ preview.added.length }}</span><span>重复 {{ preview.duplicates.length }}</span>
      <span>冲突 {{ preview.conflicts.length }}</span><span>无效 {{ preview.invalid }}</span>
    </div>
    <div class="flex-1 overflow-auto text-xs">
      <div v-for="({ entry, existing }, i) in preview.conflicts" :key="i" class="pb-3">
        <strong>{{ existing.title }} → {{ entry.title }}</strong>
        <pre class="whitespace-pre-wrap break-all text-muted-foreground">{{ existing.command }}</pre>
        <pre class="whitespace-pre-wrap break-all">{{ entry.command }}</pre>
      </div>
      <div v-for="entry in preview.added" :key="entry.id" class="flex gap-3 py-1">
        <span class="truncate">{{ entry.title }}</span><code class="truncate text-muted-foreground">{{ entry.command }}</code>
      </div>
      <details v-if="preview.duplicates.length"><summary>已跳过的重复项</summary>
        <p v-for="(entry, i) in preview.duplicates" :key="i">{{ entry.title }}</p>
      </details>
    </div>
    <div v-if="preview.conflicts.length" class="flex gap-3 text-xs">
      <label v-for="(label, key) in { skip: '跳过冲突', overwrite: '覆盖本地', copy: '保留副本' }" :key="key">
        <input v-model="strategy" type="radio" :value="key" :disabled="busy" /> {{ label }}
      </label>
    </div>
    <div class="flex justify-end gap-2">
      <Button size="sm" variant="outline" :disabled="busy" @click="cancel">取消</Button>
      <Button size="sm" :disabled="busy || !count" @click="apply">导入 {{ count }} 条</Button>
    </div>
  </section>
</template>
