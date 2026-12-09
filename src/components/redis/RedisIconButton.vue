<script setup>
import { Button } from '@/components/ui/button';
import { TooltipHint } from '@/components/ui/tooltip';

defineOptions({ inheritAttrs: false });
defineProps({
  label: { type: String, required: true },
  variant: { type: String, default: 'secondary' },
  type: { type: String, default: 'button' },
});
</script>

<template>
  <TooltipHint :text="label">
    <Button v-bind="$attrs" :type="type" :variant="variant" size="icon-lg"
      class="[&_svg:not([class*=size-])]:size-4" :aria-label="label">
      <slot />
    </Button>
  </TooltipHint>
</template>
