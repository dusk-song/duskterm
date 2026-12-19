<script setup>
import { computed } from 'vue';
import { ChevronDown } from '@lucide/vue';
import { Button } from '@/components/ui/button';
import { DropdownMenu, DropdownMenuItem } from '@/components/ui/dropdown-menu';

const props = defineProps({ kind: String, disabled: Boolean });
const view = defineModel({ type: String, default: '' });
const options = computed(() => props.kind === 'string' ? [
  { value: 'bitmap', label: '按 Bitmap 解析' },
  { value: 'hyperloglog', label: '按 HyperLogLog 解析' },
] : props.kind === 'zset' ? [{ value: 'geo', label: '按 Geo 坐标解析' }] : []);
</script>

<template>
  <DropdownMenu v-if="options.length" align="end">
    <template #trigger>
      <Button size="xs" variant="ghost" :disabled="disabled" aria-label="高级解析">
        高级解析 <ChevronDown />
      </Button>
    </template>
    <DropdownMenuItem v-if="view" @select="view = ''">普通视图</DropdownMenuItem>
    <DropdownMenuItem v-for="option in options" :key="option.value" :disabled="view === option.value"
      @select="view = option.value">{{ option.label }}</DropdownMenuItem>
  </DropdownMenu>
</template>
