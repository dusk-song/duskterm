<script setup>
import { TooltipTrigger } from "reka-ui";
import { inject } from "vue";
import { tooltipTriggerKey } from "./tooltipInteraction";

const props = defineProps({
  reference: { type: null, required: false },
  asChild: { type: Boolean, required: false },
  as: { type: null, required: false },
});
const interaction = inject(tooltipTriggerKey, null);
</script>

<template>
  <TooltipTrigger data-slot="tooltip-trigger" v-bind="props"
    @pointerenter="interaction?.activate($event)" @focus.capture="interaction?.activate($event)"
    @pointerleave="interaction?.close()" @blur="interaction?.close()">
    <slot />
  </TooltipTrigger>
</template>
