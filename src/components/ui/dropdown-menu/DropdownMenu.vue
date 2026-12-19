<script setup>
import { cn } from '@/lib/utils';
import { shallowRef, ref } from 'vue';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { DropdownMenuRoot, DropdownMenuTrigger, DropdownMenuPortal, DropdownMenuContent } from 'reka-ui';

defineOptions({ inheritAttrs: false });
const props = defineProps({
  class: { type: String, default: '' },
  hint: { type: String, default: '' },
  side: { type: String, default: 'bottom' },
  align: { type: String, default: 'start' },
  sideOffset: { type: Number, default: 4 },
  collisionPadding: { type: Number, default: 8 },
});
const open = defineModel('open', { type: Boolean, default: false });
const emit = defineEmits(['closeAutoFocus']);
const tooltipRef = ref(null);
const tooltipAnchor = shallowRef(null);

function showHint(event) {
  const anchor = event.currentTarget;
  if (!props.hint || open.value || anchor.disabled || anchor.getAttribute('aria-disabled') === 'true') return;
  tooltipAnchor.value = anchor;
  tooltipRef.value?.openFromTrigger(event);
}

function hideHint() {
  tooltipRef.value?.close();
}
</script>

<template>
  <DropdownMenuRoot v-model:open="open">
    <DropdownMenuTrigger as-child :aria-description="props.hint || undefined"
      @pointerenter="showHint" @focus.capture="showHint" @pointerleave="hideHint" @blur="hideHint">
      <slot name="trigger" />
    </DropdownMenuTrigger>
    <DropdownMenuPortal>
      <DropdownMenuContent v-bind="$attrs" data-slot="dropdown-menu-content"
        :side="side" :align="align" :side-offset="sideOffset" :collision-padding="collisionPadding"
        :class="cn('app-context-menu-content', props.class)"
        @close-auto-focus="emit('closeAutoFocus', $event)">
        <slot />
      </DropdownMenuContent>
    </DropdownMenuPortal>
  </DropdownMenuRoot>
  <!-- Both Reka components provide a PopperRoot; keep their anchors independent. -->
  <Tooltip v-if="props.hint" ref="tooltipRef" :disabled="open">
    <TooltipTrigger as="span" :reference="tooltipAnchor" hidden aria-hidden="true" />
    <TooltipContent side="top" :side-offset="8" :collision-padding="8">{{ props.hint }}</TooltipContent>
  </Tooltip>
</template>

<style src="../menu.css"></style>
