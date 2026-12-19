<script setup>
import { cn } from "@/lib/utils";

const props = defineProps({
  class: { type: null, required: false },
});
</script>

<template>
  <div
    data-slot="dialog-header"
    :class="cn('gap-2 flex min-w-0 shrink-0 flex-col', props.class)"
  >
    <slot />
  </div>
</template>
