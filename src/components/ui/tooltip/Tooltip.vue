<script setup>
import { TooltipRoot, useForwardProps } from "reka-ui";
import { computed, inject, onBeforeUnmount, provide, ref, watch } from "vue";
import { reactiveOmit } from "@vueuse/core";
import { createTooltipInteraction, TOOLTIP_DELAY, tooltipInteractionKey, tooltipTriggerKey } from "./tooltipInteraction";

const props = defineProps({
  defaultOpen: { type: Boolean, required: false },
  open: { type: Boolean, required: false, default: undefined },
  delayDuration: { type: Number, required: false },
  disableHoverableContent: { type: Boolean, required: false },
  disableClosingTrigger: { type: Boolean, required: false },
  disabled: { type: Boolean, required: false },
  ignoreNonKeyboardFocus: { type: Boolean, required: false },
});
const emits = defineEmits(["update:open"]);
const forwarded = useForwardProps(reactiveOmit(props, "open", "defaultOpen"));
const interaction = inject(tooltipInteractionKey, null) || createTooltipInteraction();
const localOpen = ref(props.defaultOpen);
const open = computed(() => !props.disabled && (props.open ?? localOpen.value));

let trigger = null;
let observer = null;
let pendingOpenTimer = null;
let hoverStartedAt = 0;
let keyboardActivated = false;

function setOpen(value) {
  if ((props.open ?? localOpen.value) === value) return;
  localOpen.value = value;
  emits("update:open", value);
}

function close() {
  interaction.release(close);
  clearTimeout(pendingOpenTimer);
  pendingOpenTimer = null;
  observer?.disconnect();
  observer = null;
  trigger = null;
  setOpen(false);
}

function isTriggerVisible() {
  return trigger?.isConnected && trigger.getClientRects().length > 0
    && getComputedStyle(trigger).visibility === 'visible' && !trigger.closest('[inert]');
}

function activate(event) {
  if (props.disabled || event.pointerType === 'touch') return false;
  if (event.type === 'focus' && !event.currentTarget.matches(':focus-visible')) return false;

  const element = event.currentTarget;
  keyboardActivated = event.type === 'focus';
  if (interaction.owns(close) && trigger === element) return true;
  interaction.claim(close);
  observer?.disconnect();
  trigger = element;
  hoverStartedAt = performance.now();
  // A teleported tooltip must disappear if its anchor is scrolled away or hidden.
  if (typeof IntersectionObserver !== 'undefined') {
    observer = new IntersectionObserver(([entry]) => {
      if (entry?.target === trigger && !entry.isIntersecting) close();
    });
    observer.observe(element);
  }
  return true;
}

function handleOpenChange(value) {
  if (!value) {
    close();
    return;
  }
  if (props.disabled || !interaction.owns(close) || !isTriggerVisible()) return;
  clearTimeout(pendingOpenTimer);
  pendingOpenTimer = null;

  // Reka may request an instant open during a transition between triggers.
  // Measure from this trigger's own entry so every hover receives its full delay.
  const delay = props.delayDuration ?? interaction.delayDuration?.value ?? TOOLTIP_DELAY;
  const remaining = keyboardActivated ? 0 : delay - (performance.now() - hoverStartedAt);
  if (remaining <= 0) {
    setOpen(true);
    return;
  }
  pendingOpenTimer = setTimeout(() => {
    pendingOpenTimer = null;
    if (interaction.owns(close) && !props.disabled && isTriggerVisible()) setOpen(true);
  }, remaining);
}

// A separate floating control (such as a menu) can provide the real trigger
// without placing its own PopperAnchor inside the tooltip's PopperRoot.
function openFromTrigger(event) {
  if (activate(event)) handleOpenChange(true);
}

defineExpose({ openFromTrigger, close });
provide(tooltipTriggerKey, { activate, close });
watch(() => props.disabled, (disabled) => {
  if (disabled) close();
});
onBeforeUnmount(close);
</script>

<template>
  <TooltipRoot v-slot="slotProps" data-slot="tooltip" v-bind="forwarded"
    :open="open" @update:open="handleOpenChange">
    <slot v-bind="slotProps" />
  </TooltipRoot>
</template>
