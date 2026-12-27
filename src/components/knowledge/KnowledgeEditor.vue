<script setup>
import { computed, inject, nextTick, onMounted, reactive, ref } from 'vue';
import { Save, Star, Trash2, X } from '@lucide/vue';
import IconButton from '@/components/common/IconButton.vue';
import Input from '@/components/ui/input/Input.vue';
import Textarea from '@/components/ui/textarea/Textarea.vue';
import { toast } from '@/composables/useToast';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { parameterNames, resolveTemplate } from '@/utils/knowledgeTemplate';
import { isRecordableCommandHistory } from '@/utils/terminalCommandHistory';

const confirm = inject('knowledgeConfirm');
const props = defineProps({ entry: { type: Object, required: true } });
const emit = defineEmits(['saved', 'cancel', 'deleted', 'busy']);
const store = useCommandKnowledgeStore();
const saving = ref(false);
const editorForm = ref(null);
function focusTitle() {
  editorForm.value?.querySelector('input')?.focus();
}
onMounted(() => { if (!props.entry.id) focusTitle(); });
// 父组件按编辑会话重新挂载，统计刷新不会重置草稿。
const form = reactive({
  title: '', command: '', category: '', trigger: '', description: '', favorite: false,
  safetyLevel: 'normal', executionPolicy: 'insertOnly', ...props.entry,
  tagsText: (props.entry.tags || []).join(', '),
  parameterDefaults: { ...props.entry.parameterDefaults },
});
const initial = JSON.stringify(form);
const dirty = computed(() => JSON.stringify(form) !== initial || (!form.id && !!props.entry.command));
const names = computed(() => parameterNames(form));
const conflict = computed(() => !form.ruleKind && form.trigger.trim() && store.entries.find(e =>
  e.id !== form.id && !e.ruleKind && e.trigger === form.trigger.trim().toLowerCase()));
const valid = computed(() => !!form.title.trim() && !!form.command.trim() && !saving.value);
const mode = computed({
  get: () => form.templateEnabled == null ? 'auto' : form.templateEnabled ? 'on' : 'off',
  set: value => { form.templateEnabled = value === 'auto' ? undefined : value === 'on'; },
});

async function allowDiscard() {
  if (saving.value) return false;
  if (!dirty.value) return true;
  return confirm({ title: '放弃未保存的修改？', content: form.title, okText: '放弃', danger: true })
    .then(() => true, () => false);
}

async function submit() {
  if (!valid.value) return;
  saving.value = true;
  emit('busy', true);
  try {
    const defaults = Object.fromEntries(names.value.filter(name => typeof form.parameterDefaults[name] === 'string' && form.parameterDefaults[name].trim())
      .map(name => [name, form.parameterDefaults[name].trim()]));
    const { error } = resolveTemplate(form, defaults);
    if (error) throw new Error(error);
    if (form.ruleKind && (form.command.trim().length > 180 || /[\n\r]/.test(form.command.trim()))) {
      throw new Error('安全规则须为单行，最多 180 个字符');
    }
    if (form.ruleKind === 'regex') new RegExp(form.command.trim(), 'i');
    if (!form.ruleKind && form.command.split(/\r?\n/).some(line => line.trim() && !isRecordableCommandHistory(line))) {
      await confirm({ title: '命令可能包含敏感信息', content: '知识库以明文保存，仍要继续吗？', okText: '继续保存', danger: true });
    }
    const saved = await store.saveEntry({
      ...form, category: form.category.trim(), parameterDefaults: defaults,
      tags: form.tagsText.split(/[,，]/), executionPolicy: form.safetyLevel === 'dangerous' ? 'blockDirectExecute' : form.executionPolicy,
    });
    emit('saved', saved);
  } catch (error) {
    if (error) toast.error('保存失败 · ' + error);
    // 先解除 fieldset 禁用，下一次渲染后再恢复键盘焦点。
    saving.value = false;
    await nextTick();
    focusTitle();
  } finally {
    saving.value = false;
    emit('busy', false);
  }
}

async function remove() {
  if (!form.id || saving.value) return;
  try {
    await confirm({ title: form.ruleKind ? '删除安全规则？' : '删除命令？', content: form.title, okText: '删除', danger: true });
    saving.value = true;
    emit('busy', true);
    await store.deleteEntry(form.id);
    emit('deleted', form.id);
  } catch (error) {
    if (error) toast.error('删除失败 · ' + error);
  } finally {
    saving.value = false;
    emit('busy', false);
  }
}
defineExpose({ allowDiscard, submit, dirty });
</script>

<template>
  <form ref="editorForm" class="kb-editor" @submit.prevent="submit" @keydown.ctrl.s.prevent.stop="submit" @keydown.meta.s.prevent.stop="submit">
    <fieldset class="kb-fields" :disabled="saving">
      <div class="flex items-center gap-2">
        <Input v-model="form.title" placeholder="标题" aria-label="标题" class="h-9 text-sm font-semibold" required />
        <IconButton v-if="!form.ruleKind" :icon="Star" class="shrink-0" size="sm" :aria-label="form.favorite ? '取消收藏' : '收藏命令'"
          :active="form.favorite" :action="() => form.favorite = !form.favorite" />
      </div>
      <Textarea v-model="form.command" :aria-label="form.ruleKind ? '匹配内容' : '命令内容'"
        :placeholder="form.ruleKind ? '匹配内容' : '命令内容'" class="min-h-28 font-mono" spellcheck="false" required />
      <template v-if="form.ruleKind">
        <label>匹配方式<select v-model="form.ruleKind"><option value="literal">包含文本</option><option value="regex">正则表达式</option></select></label>
        <label>安全级别<select v-model="form.safetyLevel"><option value="sensitive">敏感</option><option value="dangerous">高危</option></select></label>
      </template>
      <template v-else>
        <div class="kb-pair">
          <label>分类<Input v-model="form.category" list="knowledge-categories" placeholder="未分类" /></label>
          <datalist id="knowledge-categories"><option v-for="name in store.categories" :key="name" :value="name" /></datalist>
          <label>触发词<Input v-model="form.trigger" /></label>
        </div>
        <p v-if="conflict" class="text-destructive">触发词也用于「{{ conflict.title }}」</p>
      </template>
      <label>说明<Textarea v-model="form.description" rows="2" class="min-h-14" /></label>
      <details v-if="!form.ruleKind">
        <summary>高级设置</summary>
        <div class="grid gap-3 pt-3">
          <label>标签<Input v-model="form.tagsText" placeholder="用逗号分隔" /></label>
          <div class="kb-pair">
            <label>安全级别<select v-model="form.safetyLevel">
              <option value="normal">普通</option><option value="sensitive">敏感</option><option value="dangerous">高危</option>
            </select></label>
            <label>执行策略<select v-if="form.safetyLevel !== 'dangerous'" v-model="form.executionPolicy">
              <option value="insertOnly">仅插入</option><option value="confirmBeforeExecute">执行前确认</option>
              <option value="blockDirectExecute">禁止直接执行</option>
            </select><select v-else disabled><option>禁止直接执行</option></select></label>
          </div>
          <label>参数识别<select v-model="mode">
            <option value="auto">自动</option><option value="on">模板</option><option value="off">纯文本</option>
          </select></label>
          <label v-for="name in names" :key="name">{{ name }}<Input v-model="form.parameterDefaults[name]" placeholder="默认值" /></label>
        </div>
      </details>
    </fieldset>
    <div class="flex flex-wrap items-center justify-end gap-2 pt-3">
      <IconButton v-if="form.id" :icon="Trash2" class="mr-auto" size="sm" tone="danger" tooltip-side="top" aria-label="删除" :disabled="saving" :action="remove" />
      <IconButton :icon="X" size="sm" tooltip-side="top" aria-label="取消" :disabled="saving" :action="() => emit('cancel')" />
      <IconButton :icon="Save" size="sm" tooltip-side="top" tone="primary" :aria-label="saving ? '保存中' : '保存'" :disabled="!valid" :action="submit" />
    </div>
  </form>
</template>

<style scoped>
.kb-editor :deep(.icon-button.active .icon-svg) { fill: currentColor; color: hsl(var(--primary)); }
.kb-editor { display: flex; flex-direction: column; min-height: 0; min-width: 0; height: 100%; font-size: 12px; }
.kb-fields { display: flex; flex-direction: column; gap: 14px; min-height: 0; min-width: 0; overflow: auto; padding: 3px; flex: 1; }
.kb-fields > * { flex-shrink: 0; }
.kb-pair { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(135px, 100%), 1fr)); gap: 10px; }
label { display: grid; gap: 5px; min-width: 0; color: var(--app-text-muted); }
label :is(input, textarea, select) { color: var(--app-text); }
select { min-width: 0; height: 30px; width: 100%; padding-inline: 7px; border-radius: 8px; background: var(--app-input-bg); border: 1px solid var(--app-input-border); }
summary { cursor: pointer; color: var(--app-text-muted); }
</style>
