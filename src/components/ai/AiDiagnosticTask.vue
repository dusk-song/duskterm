<script setup>
import { computed, ref } from 'vue';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
const props = defineProps({ task: Object, busy: Boolean, canContinue: Boolean, hasError: Boolean });
defineEmits(['continued']);
const answer = ref('');
const note = computed(() => {
  if (props.task.status === 'blocked') return '所需检查未取得结果，任务尚未完成。';
  if (props.task.pauseReason) return props.task.pauseReason;
  if (props.task.evidenceStatus === 'user_verified') return '相关操作已人工核实。';
  if (props.task.status === 'paused' && !props.hasError) return '任务已暂停。';
  return '';
});
</script>

<template>
  <div v-if="note || task.question || canContinue" class="task-note">
    <p v-if="note" role="status">{{ note }}</p>
    <p v-if="task.question" class="task-question">{{ task.question.prompt }}</p>
    <div v-if="canContinue && task.question?.options?.length" class="task-actions">
      <Button v-for="option in task.question.options" :key="option" type="button" variant="outline" size="sm"
        :disabled="busy" @click="$emit('continued', option)">{{ option }}</Button>
    </div>
    <form v-if="canContinue" class="task-answer" @submit.prevent="$emit('continued', answer.trim())">
      <Input v-model="answer" :disabled="busy" maxlength="2000"
        :aria-label="task.question ? '你的回答' : '补充信息'" :placeholder="task.question ? '输入你的回答' : '补充信息（选填）'" />
      <Button type="submit" size="sm" :disabled="busy || (task.question && !answer.trim())">
        {{ task.question ? '回答并继续' : '继续任务' }}
      </Button>
    </form>
  </div>
</template>

<style scoped>
.task-note{display:grid;gap:8px;margin-top:8px;font-size:12px;color:var(--app-text-muted)}
.task-actions,.task-answer{display:flex;align-items:center;flex-wrap:wrap;gap:6px 10px}
.task-answer input{flex:1;min-width:10rem}
.task-question{font-weight:600;color:var(--app-text)}
</style>
