<script setup>
import { TooltipProvider } from "reka-ui";
import { provide, toRef } from "vue";
import { useEventListener } from "@vueuse/core";
import { createTooltipInteraction, TOOLTIP_DELAY, tooltipInteractionKey } from "./tooltipInteraction";

const props = defineProps({
  delayDuration: { type: Number, required: false, default: TOOLTIP_DELAY },
  skipDelayDuration: { type: Number, required: false, default: 0 },
  disableHoverableContent: { type: Boolean, required: false, default: true },
  disableClosingTrigger: { type: Boolean, required: false },
  disabled: { type: Boolean, required: false },
  ignoreNonKeyboardFocus: { type: Boolean, required: false, default: true },
  content: { type: Object, required: false },
});

const interaction = createTooltipInteraction();
provide(tooltipInteractionKey, { ...interaction, delayDuration: toRef(props, "delayDuration") });

useEventListener(window, ['blur', 'resize', 'pagehide'], interaction.dismiss);
useEventListener(document, ['pointerdown', 'pointercancel', 'dragstart', 'wheel', 'scroll'], interaction.dismiss, { capture: true });
useEventListener(document, 'visibilitychange', () => {
  if (document.hidden) interaction.dismiss();
});
useEventListener(document, 'keydown', (event) => {
  if (event.key === 'Escape') interaction.dismiss();
}, { capture: true });
</script>

<template>
  <TooltipProvider v-bind="props">
    <slot />
  </TooltipProvider>
</template>
