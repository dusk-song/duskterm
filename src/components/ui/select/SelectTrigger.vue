<script setup>
import { ChevronDownIcon } from "@lucide/vue";

import { reactiveOmit } from "@vueuse/core";
import { SelectIcon, SelectTrigger, useForwardProps } from "reka-ui";
import { cn } from "@/lib/utils";

const props = defineProps({
  disabled: { type: Boolean, required: false },
  reference: { type: null, required: false },
  asChild: { type: Boolean, required: false },
  as: { type: null, required: false },
  class: { type: null, required: false },
  size: { type: String, required: false, default: "default" },
});

const delegatedProps = reactiveOmit(props, "class", "size");
const forwardedProps = useForwardProps(delegatedProps);
</script>

<template>
  <SelectTrigger
    data-slot="select-trigger"
    :data-size="size"
    v-bind="forwardedProps"
    :class="
      cn(
        'border-input bg-[var(--app-input-bg)] data-[placeholder]:text-muted-foreground hover:bg-accent/50 focus-visible:border-[var(--app-focus-border)] focus-visible:[box-shadow:var(--app-focus-shadow)] aria-[invalid=true]:ring-destructive/20 dark:aria-[invalid=true]:ring-destructive/30 aria-[invalid=true]:border-destructive aria-[invalid=true]:focus-visible:border-destructive aria-[invalid=true]:focus-visible:[box-shadow:inset_0_0_0_1px_hsl(var(--destructive)/0.25)] gap-1.5 rounded-[8px] border py-0 pr-2 pl-2.5 text-[13px] leading-[var(--app-line-height-ui)] shadow-none transition-[background,border-color,box-shadow] data-[size=default]:h-[30px] data-[size=sm]:h-7 data-[size=sm]:text-xs [&>[data-slot=select-value]]:gap-1.5 [&_svg:not([class*=size-])]:size-3.5 flex w-fit items-center justify-between whitespace-nowrap outline-none disabled:cursor-not-allowed disabled:opacity-50 [&>[data-slot=select-value]]:min-w-0 [&>[data-slot=select-value]]:truncate [&_svg]:pointer-events-none [&_svg]:shrink-0',
        props.class,
      )
    "
  >
    <slot />
    <SelectIcon as-child>
      <ChevronDownIcon
        class="text-muted-foreground size-4 pointer-events-none"
      />
    </SelectIcon>
  </SelectTrigger>
</template>
