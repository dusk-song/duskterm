<script setup>
import { computed, nextTick, ref, watch } from 'vue';
import { useResizeObserver } from '@vueuse/core';
import { TooltipHint } from '@/components/ui/tooltip';
import IconButton from '@/components/common/IconButton.vue';
import { AlertTriangle, Star } from '@lucide/vue';
import { useVirtualList } from '@/composables/useVirtualList';
import ContextMenu from '@/components/ui/context-menu/ContextMenu.vue';
import ContextMenuTrigger from '@/components/ui/context-menu/ContextMenuTrigger.vue';
import ContextMenuContent from '@/components/ui/context-menu/ContextMenuContent.vue';
import ContextMenuItem from '@/components/ui/context-menu/ContextMenuItem.vue';

const props = defineProps({
  quick: Boolean,
  items: { type: Array, required: true },
  selected: String,
  checked: Array,
  draggable: Boolean,
  empty: { type: String, default: '没有匹配的命令' },
});
const emit = defineEmits(['select', 'activate', 'star', 'check', 'edit', 'duplicate', 'copy']);
const viewport = ref(null);
const list = useVirtualList({ items: computed(() => props.items), rowHeight: 54, overscan: 3 });
const contextEntry = ref(null);
const { visibleItems, totalHeight, translateY } = list;
useResizeObserver(viewport, () => {
  if (!viewport.value?.clientHeight) return;
  list.setViewportHeight(viewport.value.clientHeight);
  reveal();
});

function reveal() {
  const el = viewport.value;
  if (!el?.clientHeight || !props.selected) return;
  const index = props.items.findIndex(e => e.id === props.selected);
  const top = Math.max(0, index) * list.rowHeight;
  if (top < el.scrollTop) el.scrollTop = top;
  else if (top + list.rowHeight > el.scrollTop + el.clientHeight) el.scrollTop = top + list.rowHeight - el.clientHeight;
  list.setScrollTop(el.scrollTop);
}

// 收藏和统计刷新不应使正在浏览的列表跳回顶部。
watch([() => props.selected, () => props.items.findIndex(e => e.id === props.selected)], () => nextTick(reveal), { immediate: true });
function drag(event, entry) {
  const ids = props.checked?.includes(entry.id) ? props.checked : [entry.id];
  event.dataTransfer.setData('application/x-duskterm-commands', JSON.stringify(ids));
  event.dataTransfer.effectAllowed = 'move';
}
</script>

<template>
  <ContextMenu @update:open="!$event && (contextEntry = null)">
    <ContextMenuTrigger as-child>
      <div ref="viewport" class="kb-list" @scroll="list.onScroll" @contextmenu="!contextEntry && $event.preventDefault()">
        <div v-if="!items.length" class="grid h-full place-items-center text-xs text-muted-foreground">{{ empty }}</div>
        <div v-else :style="{ height: totalHeight + 'px' }">
          <div :style="{ transform: 'translateY(' + translateY + 'px)' }">
            <div v-for="entry in visibleItems" :key="entry.id"
              v-memo="[entry, selected === entry.id, !!checked, checked?.includes(entry.id), draggable]"
              class="kb-row" @contextmenu="contextEntry = entry" :class="{ chosen: selected === entry.id, marked: checked?.includes(entry.id) }"
              :draggable="draggable" @dragstart="drag($event, entry)">
              <input v-if="checked" type="checkbox" :checked="checked.includes(entry.id)"
                :aria-label="'选择 ' + entry.title" @change="emit('check', entry)" />
              <TooltipHint :text="[entry.title, entry.command, entry.description].filter(Boolean).join('\n')" side="left">
                <button type="button" class="kb-main" :aria-pressed="selected === entry.id"
                  @click="emit('select', entry)"
                  @keydown.enter.prevent="!$event.repeat && emit(quick ? 'activate' : 'select', entry)"
                  @dblclick="emit('activate', entry)">
                  <span class="flex min-w-0 items-center gap-2">
                    <AlertTriangle v-if="entry.safetyLevel !== 'normal'" class="size-3.5 shrink-0"
                      :class="entry.safetyLevel === 'dangerous' ? 'text-destructive' : 'text-[var(--app-risk-warning)]'"
                      :aria-label="entry.safetyLevel === 'dangerous' ? '高危' : '敏感'" />
                    <strong class="truncate font-semibold">{{ entry.title }}</strong>
                    <code v-if="entry.trigger" class="ml-auto max-w-[42%] truncate text-[11px] text-muted-foreground">{{ entry.trigger }}</code>
                  </span>
                  <code class="block truncate text-xs text-muted-foreground">{{ entry.command }}</code>
                </button>
              </TooltipHint>
              <IconButton v-if="!entry.ruleKind && !checked" :icon="Star" size="sm" class="kb-star" :active="entry.favorite"
                :aria-label="entry.favorite ? '取消收藏' : '收藏命令'" :action="() => emit('star', entry)" />
            </div>
          </div>
        </div>
      </div>
    </ContextMenuTrigger>
    <ContextMenuContent v-if="contextEntry">
      <ContextMenuItem @select="emit('copy', contextEntry)">复制内容</ContextMenuItem>
      <ContextMenuItem @select="emit('edit', contextEntry)">编辑</ContextMenuItem>
      <ContextMenuItem @select="emit('duplicate', contextEntry)">创建副本</ContextMenuItem>
    </ContextMenuContent>
  </ContextMenu>
</template>

<style scoped>
.kb-list { container-type: inline-size; min-height: 0; flex: 1; overflow: auto; scrollbar-gutter: stable; }
.kb-row { display: flex; align-items: center; gap: 6px; height: 54px; padding: 0 6px 0 10px; border-radius: 7px; }
.kb-row:hover, .marked { background: var(--app-btn-hover); }
.chosen { background: var(--app-selection-bg); box-shadow: inset 3px 0 hsl(var(--primary)); }
.kb-main { display: grid; gap: 3px; min-width: 0; flex: 1; height: 100%; align-content: center; text-align: left; font-size: 13px; }
.kb-main > * { min-width: 0; }
.kb-main code { font-family: var(--font-mono); }
.kb-row :deep(.kb-star) { flex-shrink: 0; opacity: .5; }
.kb-row :deep(.kb-star:is(:hover, :focus-visible, .active)) { color: hsl(var(--primary)); opacity: 1; }
.kb-row :deep(.kb-star.active .icon-svg) { fill: currentColor; }
@container (max-width: 270px) {
  .kb-main span code { display: none; }
}
</style>
