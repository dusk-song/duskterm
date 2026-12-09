<script setup>
import { onMounted, ref } from 'vue';
import { Check, X } from '@lucide/vue';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import RedisIconButton from './RedisIconButton.vue';
import { byteLabel } from './redisBytes';

defineProps({
  entry: { type: Object, required: true },
  busy: Boolean,
  saveDisabled: Boolean,
});
const emit = defineEmits(['save', 'cancel', 'update-field']);
const form = ref(null);

onMounted(() => form.value?.querySelector('[data-entry-focus]')?.focus({ preventScroll: true }));

function update(name, value) {
  emit('update-field', name, value);
}

function save() {
  emit('save');
}
</script>

<template>
  <form ref="form" class="grid gap-3" :aria-label="entry.title"
    autocomplete="off" @submit.prevent="save">
      <div v-if="entry.kind === 'hash'" class="grid gap-1">
        <span>字段名</span>
        <Input v-if="!entry.row" data-entry-focus aria-label="字段名" :model-value="entry.field"
          :disabled="busy" @update:model-value="update('field', $event)" />
        <code v-else class="break-all rounded-md bg-muted/35 px-2 py-1.5">{{ byteLabel(entry.row.field) }}</code>
      </div>
      <p v-else-if="entry.kind === 'list' && entry.row" class="text-muted-foreground">索引 {{ entry.row.index }}</p>
      <label class="grid gap-1">
        <span>{{ entry.kind === 'hash' ? '值' : entry.kind === 'list' ? '元素' : '成员' }}</span>
        <Textarea :data-entry-focus="entry.kind !== 'hash' || entry.row ? '' : undefined" :model-value="entry.value"
          rows="4" class="min-h-20 font-mono" :disabled="busy" @update:model-value="update('value', $event)"
          @keydown.ctrl.enter.stop.prevent="save" @keydown.meta.enter.stop.prevent="save" />
      </label>
      <label v-if="entry.kind === 'zset'" class="grid gap-1">
        <span>分数</span>
        <Input :model-value="entry.score" inputmode="decimal" :disabled="busy" @update:model-value="update('score', $event)" />
      </label>
    <div class="flex justify-end gap-1.5">
      <RedisIconButton label="取消" :disabled="busy" @click="emit('cancel')"><X /></RedisIconButton>
      <RedisIconButton type="submit" label="保存成员" variant="default" :disabled="saveDisabled"><Check /></RedisIconButton>
    </div>
  </form>
</template>
