<script setup>
import { FileDiff, parseDiffFromFile } from '@pierre/diffs';
import { GitCompareArrows } from '@lucide/vue';
import { onBeforeUnmount, ref, shallowRef, watch } from 'vue';
import IconButton from '@/components/common/IconButton.vue';
import Textarea from '@/components/ui/textarea/Textarea.vue';
import Checkbox from '@/components/ui/checkbox/Checkbox.vue';
import { useTheme } from '@/composables/useTheme';

const props = defineProps({ active: Boolean });
const { theme } = useTheme();
const baseline = ref('');
const target = ref('');
const onlyChanges = ref(false);
const outcome = shallowRef(null);
const stale = ref(false);
const error = ref('');
const container = ref(null);
let viewer;

function clearViewer() {
  viewer?.cleanUp();
  viewer = null;
  container.value?.replaceChildren();
}

function compare() {
  error.value = '';
  stale.value = false;
  if (baseline.value === target.value) {
    outcome.value = { identical: true };
    return;
  }
  try {
    outcome.value = { diff: parseDiffFromFile(
      { name: 'baseline.txt', contents: baseline.value },
      { name: 'target.txt', contents: target.value },
    ) };
  } catch {
    outcome.value = null;
    error.value = '无法比较当前文本，请缩小对比范围后重试';
  }
}

watch([baseline, target], () => {
  stale.value = Boolean(outcome.value);
  error.value = '';
});

watch([outcome, onlyChanges, theme, () => props.active], () => {
  clearViewer();
  if (!props.active || !outcome.value?.diff || !container.value) return;
  try {
    viewer = new FileDiff({ diffStyle: 'split', themeType: theme.value, disableFileHeader: true,
      expandUnchanged: !onlyChanges.value, collapsedContextThreshold: onlyChanges.value ? 0 : undefined,
      disableErrorHandling: true });
    viewer.render({ fileDiff: outcome.value.diff, containerWrapper: container.value });
    error.value = '';
  } catch {
    clearViewer();
    error.value = '无法显示差异，请重新对比';
  }
}, { flush: 'post' });
onBeforeUnmount(clearViewer);
</script>

<template>
  <div class="grid gap-3" @keydown.ctrl.enter.prevent="compare">
    <div class="grid grid-cols-1 gap-2 lg:grid-cols-2">
      <label class="grid min-w-0 gap-1.5">基准文本<Textarea v-model="baseline" spellcheck="false" rows="6" class="font-mono" /></label>
      <label class="grid min-w-0 gap-1.5">待对比文本<Textarea v-model="target" spellcheck="false" rows="6" class="font-mono" /></label>
    </div>
    <section aria-label="文本差异" class="min-w-0">
      <header class="mb-2 flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2"><h3 class="font-medium">差异结果</h3><span v-if="stale" class="text-xs text-muted-foreground" role="status">输入已更改，请重新对比</span></div>
        <div class="flex items-center gap-2">
          <label for="toolbox-diff-only" class="flex items-center gap-1.5 text-sm"><Checkbox id="toolbox-diff-only" v-model="onlyChanges" />折叠未改动行</label>
          <IconButton :icon="GitCompareArrows" size="sm" tone="primary" aria-label="运行文本对比（Ctrl+Enter）" :action="compare" />
        </div>
      </header>
      <p v-if="error" class="text-destructive" role="alert">{{ error }}</p>
      <p v-else-if="outcome?.identical" class="rounded-md border border-border p-3 text-muted-foreground" role="status">两份文本一致</p>
      <div v-show="outcome?.diff && !error" ref="container" class="max-w-full overflow-auto rounded-md border border-border" />
    </section>
  </div>
</template>
