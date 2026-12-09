<script setup>
const active = defineModel({ type: String, required: true });
defineProps({
  sections: { type: Array, required: true },
  disabled: Boolean,
});
</script>

<template>
  <nav aria-label="会话设置分类"
    class="flex w-[100px] shrink-0 flex-col gap-0.5 pr-1 pt-1 max-[700px]:mb-2.5 max-[700px]:w-full max-[700px]:flex-row max-[700px]:flex-wrap">
    <button v-for="item in sections" :key="item.key" type="button"
      class="whitespace-nowrap rounded px-2 py-1.5 text-left text-sm outline-none transition-[background,color,box-shadow] focus-visible:[box-shadow:var(--app-focus-shadow)] disabled:pointer-events-none disabled:opacity-45"
      :class="active === item.key ? 'bg-primary/15 font-semibold text-primary' : 'text-muted-foreground hover:bg-[var(--app-btn-hover)] hover:text-foreground active:bg-[var(--app-btn-pressed)]'"
      :aria-current="active === item.key ? 'true' : undefined" :disabled="disabled"
      @click="active = item.key">{{ item.label }}</button>
  </nav>
</template>
