<script setup>
import { ArrowLeftRight, Braces, Clock3, FileDiff, Regex } from '@lucide/vue';
import { defineAsyncComponent, nextTick, ref, watch } from 'vue';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs';

const props = defineProps({ active: Boolean });
const root = ref(null);
const currentTool = ref('timestamp');
const visited = ref(new Set(['timestamp']));
const tools = [
  { id: 'timestamp', label: '时间戳', icon: Clock3, view: defineAsyncComponent(() => import('./TimestampTool.vue')) },
  { id: 'json', label: 'JSON', icon: Braces, view: defineAsyncComponent(() => import('./JsonTool.vue')) },
  { id: 'regex', label: '正则', icon: Regex, tracksActivity: true, view: defineAsyncComponent(() => import('./RegexTool.vue')) },
  { id: 'encoding', label: '编码转换', icon: ArrowLeftRight, view: defineAsyncComponent(() => import('./EncodingTool.vue')) },
  { id: 'text-diff', label: '文本对比', icon: FileDiff, tracksActivity: true, view: defineAsyncComponent(() => import('./TextDiffTool.vue')) },
];

watch(currentTool, (id) => { visited.value.add(id); });
watch(() => props.active, async (active) => {
  if (!active) return;
  await nextTick();
  if (props.active && !root.value?.contains(document.activeElement)) {
    root.value?.querySelector('[role="tab"][aria-selected="true"]')?.focus({ preventScroll: true });
  }
}, { immediate: true });
</script>

<template>
  <section ref="root" data-toolbox aria-label="工具箱" class="flex h-full min-h-0 flex-col">
    <Tabs v-model="currentTool" :unmount-on-hide="false" class="h-full min-h-0 gap-0">
      <TabsList variant="line" aria-label="本地工具" class="h-auto max-w-full shrink-0 flex-wrap justify-start border-b border-border px-2 pr-12">
        <TabsTrigger v-for="tool in tools" :key="tool.id" :value="tool.id" class="flex-none gap-1.5 px-2.5">
          <component :is="tool.icon" :size="14" aria-hidden="true" />
          {{ tool.label }}
        </TabsTrigger>
      </TabsList>
      <TabsContent v-for="tool in tools" :key="tool.id" :value="tool.id"
        :hidden="currentTool !== tool.id" class="min-h-0 overflow-auto p-3">
        <component :is="tool.view" v-if="visited.has(tool.id)"
          v-bind="tool.tracksActivity ? { active: active && currentTool === tool.id } : {}" />
      </TabsContent>
    </Tabs>
  </section>
</template>
