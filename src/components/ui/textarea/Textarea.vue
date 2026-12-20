<script setup>
import { useVModel } from "@vueuse/core";
import { cn } from "@/lib/utils";

const props = defineProps({
  class: { type: null, required: false },
  defaultValue: { type: [String, Number], required: false },
  modelValue: { type: [String, Number], required: false },
});

const emits = defineEmits(["update:modelValue"]);

const modelValue = useVModel(props, "modelValue", emits, {
  passive: true,
  defaultValue: props.defaultValue,
});
</script>

<template>
  <textarea
    v-model="modelValue"
    data-slot="textarea"
    :class="
      cn(
        'border-input bg-[var(--app-input-bg)] focus-visible:border-[var(--app-focus-border)] focus-visible:[box-shadow:var(--app-focus-shadow)] aria-[invalid=true]:ring-destructive/20 dark:aria-[invalid=true]:ring-destructive/40 aria-[invalid=true]:border-destructive aria-[invalid=true]:focus-visible:border-destructive aria-[invalid=true]:focus-visible:[box-shadow:inset_0_0_0_1px_hsl(var(--destructive)/0.25)] rounded-[8px] border px-2.5 py-2 text-[13px] leading-[var(--app-line-height-ui)] shadow-none transition-[border-color,box-shadow] flex min-h-16 w-full resize-y outline-none placeholder:text-muted-foreground disabled:cursor-not-allowed disabled:opacity-50',
        props.class,
      )
    "
  />
</template>

<style scoped>
textarea[data-slot='textarea']::-webkit-resizer {
  background:
    linear-gradient(135deg, transparent 0 46%, var(--app-input-border) 47% 53%, transparent 54%),
    linear-gradient(135deg, transparent 0 62%, color-mix(in srgb, var(--app-text-muted) 36%, transparent) 63% 69%, transparent 70%);
  background-color: var(--app-input-bg);
  border: 0;
  border-bottom-right-radius: calc(var(--radius) - 2px);
}

textarea[data-slot='textarea']::-webkit-scrollbar-corner {
  background: transparent;
}
</style>
