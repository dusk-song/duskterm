<script setup>
import { computed, onMounted, ref } from 'vue';
import { CheckCircle2, Download, LoaderCircle, RotateCcw } from '@lucide/vue';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import Button from '@/components/ui/button/Button.vue';
import { confirm } from '@/composables/useConfirm';
import { useAppUpdateStore } from '@/stores/appUpdate';

const props = defineProps({ visible: Boolean, activeWork: Boolean });
const emit = defineEmits(['update:visible']);
const update = useAppUpdateStore();
const confirming = ref(false);
const installing = computed(() => update.status === 'installing');
const statusText = computed(() => ({
  idle: '检查是否有可用更新',
  checking: '正在检查更新…',
  current: '暂无可用更新',
  available: `发现新版本 v${update.info?.version}`,
  downloading: '正在下载并验证更新…',
  ready: '更新包已准备就绪',
  installing: '正在安装更新…',
  error: update.error,
}[update.status]));

const downloadText = computed(() => {
  const downloaded = (update.downloaded / 1024 / 1024).toFixed(1);
  if (!update.total) return `${downloaded} MB`;
  return `${downloaded} / ${(update.total / 1024 / 1024).toFixed(1)} MB · ${update.percent}%`;
});

const changeVisible = (value) => {
  if (!installing.value) emit('update:visible', value);
};

async function install() {
  if (confirming.value || installing.value) return;
  if (props.activeWork) {
    confirming.value = true;
    try {
      await confirm({
        title: '重启并安装更新',
        content: '当前存在活动会话、隧道、文件传输或助手任务。继续更新将关闭这些任务并重新启动 DuskTerm。',
        okText: '继续安装',
        cancelText: '稍后',
      });
    } catch {
      return;
    } finally {
      confirming.value = false;
    }
  }
  void update.install();
}

function retry() {
  if (update.failedAction === 'install') return install();
  if (update.failedAction === 'download') return update.download();
  return update.check();
}

onMounted(() => { void update.loadVersion(); });
</script>

<template>
  <Dialog :open="visible" @update:open="changeVisible">
    <DialogContent class="max-w-sm gap-3" :show-close-button="!installing"
      @escape-key-down="installing && $event.preventDefault()">
      <DialogHeader>
        <DialogTitle>关于 DuskTerm</DialogTitle>
        <DialogDescription class="sr-only">版本信息及软件更新</DialogDescription>
      </DialogHeader>
      <div class="about-brand">
        <img src="/tauri.svg" alt="" class="about-logo" />
        <div>
          <div class="about-name">DuskTerm</div>
          <div class="text-xs text-muted-foreground">当前版本 {{ update.currentVersion ? `v${update.currentVersion}` : '—' }}</div>
        </div>
      </div>
      <div class="about-update" aria-live="polite">
        <div class="flex items-center gap-2" :class="{ 'text-destructive': update.status === 'error' }">
          <LoaderCircle v-if="update.busy" class="size-4 shrink-0 animate-spin" />
          <CheckCircle2 v-else-if="update.status === 'current' || update.status === 'ready'" class="size-4 shrink-0 text-emerald-500" />
          <Download v-else class="size-4 shrink-0" />
          <span>{{ statusText }}</span>
        </div>
        <div v-if="update.info?.notes && update.status !== 'current'" class="about-notes">{{ update.info.notes }}</div>
        <div v-if="update.status === 'downloading'" class="space-y-1">
          <progress class="about-progress" :value="update.percent ?? undefined" max="100" :aria-label="downloadText" />
          <div class="text-right text-xs text-muted-foreground tabular-nums">{{ downloadText }}</div>
        </div>
        <div class="flex justify-end gap-2">
          <Button v-if="update.status === 'idle' || update.status === 'current'" variant="outline" @click="update.check()">
            <RotateCcw /> 检查更新
          </Button>
          <Button v-if="update.status === 'available'" @click="update.download()"><Download /> 立即更新</Button>
          <Button v-if="update.status === 'ready'" :disabled="confirming" @click="install">重启并安装</Button>
          <Button v-if="update.status === 'error' && update.failedAction !== 'check'" variant="ghost" @click="update.check()">重新检查</Button>
          <Button v-if="update.status === 'error'" :disabled="confirming" variant="outline" @click="retry">重试</Button>
        </div>
      </div>
      <label class="flex items-center gap-2 text-xs text-muted-foreground cursor-pointer">
        <input type="checkbox" class="accent-current" :checked="update.autoCheck" @change="update.setAutoCheck($event.target.checked)" />
        启动时自动检查更新
      </label>
    </DialogContent>
  </Dialog>
</template>

<style scoped>
.about-brand { display: flex; align-items: center; gap: 12px; padding: 8px 0; }
.about-logo { width: 44px; height: 44px; object-fit: contain; }
.about-name { font-weight: 650; font-size: 20px; line-height: 1.3; }
.about-update { display: grid; gap: 10px; padding: 12px; border: 1px solid var(--app-border-dark); border-radius: 8px; }
.about-notes { white-space: pre-wrap; overflow-wrap: anywhere; max-height: 160px; overflow-y: auto; color: hsl(var(--muted-foreground)); font-size: 12px; }
.about-progress { width: 100%; height: 6px; accent-color: hsl(var(--primary)); }
</style>
