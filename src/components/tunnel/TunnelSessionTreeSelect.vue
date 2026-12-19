<script setup>
import '@/components/ui/dialog/management-dialog.css';
import Button from '@/components/ui/button/Button.vue';
import { ChevronDown } from '@lucide/vue';
import { computed, ref } from 'vue';
import { PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from 'reka-ui';
import TunnelSessionTree from './TunnelSessionTree.vue';

defineOptions({ inheritAttrs: false });

const props = defineProps({
  modelValue: { type: String, default: '' },
  sessions: { type: Array, default: () => [] },
  groupOrder: { type: Array, default: () => [] },
  groupPrefs: { type: Object, default: () => ({}) },
  compact: Boolean,
  disabled: Boolean,
});
const emit = defineEmits(['update:modelValue']);
const open = ref(false);
const expandedGroups = ref(['ungrouped']);
const selectedSession = computed(() => props.sessions.find((session) => session.id === props.modelValue));
const selectedLabel = computed(() => {
  if (!selectedSession.value) return '选择已保存的 SSH 会话';
  const session = selectedSession.value;
  const name = session.name || `${session.username || 'user'}@${session.host || 'host'}`;
  return session.group ? `${session.group} / ${name}` : name;
});

function selectSession(sessionId) {
  emit('update:modelValue', sessionId);
  open.value = false;
}
</script>

<template>
  <PopoverRoot v-model:open="open">
    <PopoverTrigger as-child>
      <Button v-bind="$attrs" type="button" :size="compact ? 'sm' : 'default'" variant="outline"
        class="w-full justify-between border-input bg-[var(--app-input-bg)] font-normal"
        :disabled="disabled" aria-label="选择已保存的 SSH 会话">
        <span class="truncate">{{ selectedLabel }}</span>
        <ChevronDown class="size-4 shrink-0 text-muted-foreground" />
      </Button>
    </PopoverTrigger>

    <PopoverPortal>
      <PopoverContent side="bottom" align="start" :side-offset="4" :collision-padding="16"
        class="management-dialog-options z-[var(--z-select)] flex max-h-[320px] w-[var(--reka-popover-trigger-width)] min-w-[min(280px,calc(100vw_-_32px))] max-w-[calc(100vw_-_32px)] flex-col overflow-hidden rounded-[10px] border border-[var(--app-border-dark)] bg-popover p-1 text-popover-foreground shadow-[var(--niri-shadow-dialog)] outline-none">
        <TunnelSessionTree :model-value="modelValue" :sessions="sessions" :group-order="groupOrder"
          :group-prefs="groupPrefs" v-model:expanded-groups="expandedGroups" @update:model-value="selectSession" />
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
