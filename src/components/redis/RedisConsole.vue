<script setup>
import { onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { HelpCircle, Pause, Play, Trash2 } from '@lucide/vue';
import RedisIconButton from './RedisIconButton.vue';
import { Button } from '@/components/ui/button';
import { TooltipHint } from '@/components/ui/tooltip';

const props = defineProps({
  state: { type: Object, required: true },
  connected: Boolean,
  remember: Boolean,
  commandHelp: { type: String, required: true },
});
const emit = defineEmits(['execute', 'update-command', 'clear', 'toggle-history']);

const transcript = ref(null);
const editor = ref(null);
const notice = ref('');
let historyIndex = -1;
let historyDraft = '';
let focusFrame = 0;
let scrollFrame = 0;
let followOutput = true;

function resetHistory() {
  historyIndex = -1;
  historyDraft = '';
}

function scrollToPrompt() {
  if (scrollFrame || !followOutput) return;
  scrollFrame = requestAnimationFrame(() => {
    scrollFrame = 0;
    const element = transcript.value;
    if (followOutput && element) element.scrollTop = element.scrollHeight;
  });
}

function focusCommand() {
  cancelAnimationFrame(focusFrame);
  focusFrame = requestAnimationFrame(() => {
    const element = editor.value;
    if (!element) return;
    element.focus({ preventScroll: true });
    window.getSelection()?.collapse(element, element.childNodes.length);
    followOutput = true;
    scrollToPrompt();
  });
}

watch(() => props.state.command, value => {
  if (editor.value && editor.value.textContent !== value) {
    editor.value.textContent = value;
    if (document.activeElement === editor.value) {
      window.getSelection()?.collapse(editor.value, editor.value.childNodes.length);
    }
  }
}, { flush: 'post' });

watch(() => props.state, () => {
  resetHistory();
  notice.value = '';
  focusCommand();
}, { flush: 'post' });

watch(() => props.state.log, scrollToPrompt, { flush: 'post' });

onMounted(() => {
  editor.value.textContent = props.state.command;
  focusCommand();
});
onBeforeUnmount(() => {
  cancelAnimationFrame(focusFrame);
  cancelAnimationFrame(scrollFrame);
});

function trackScroll(event) {
  const { scrollHeight, scrollTop, clientHeight } = event.currentTarget;
  followOutput = scrollHeight - scrollTop - clientHeight < 24;
}

function updateCommand() {
  resetHistory();
  notice.value = '';
  emit('update-command', editor.value.textContent);
}

function recallCommand(value) {
  resetHistory();
  notice.value = '';
  emit('update-command', value);
  focusCommand();
}

function handleCommandKey(event) {
  if (event.isComposing || event.keyCode === 229) return;
  if (event.key === 'Enter') {
    event.preventDefault();
    if (event.repeat || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (props.connected && (!props.state.log.at(-1)?.pending || /^(?:P?UNSUBSCRIBE|QUIT|RESET)$/i.test(props.state.command.trim()))) {
      resetHistory();
      notice.value = '';
      followOutput = true;
      emit('execute');
    }
    return;
  }
  if ((event.key !== 'ArrowUp' && event.key !== 'ArrowDown') || !props.state.history.length ||
      event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
  event.preventDefault();
  if (historyIndex === -1) historyDraft = props.state.command;
  historyIndex = Math.max(-1, Math.min(props.state.history.length - 1,
    historyIndex + (event.key === 'ArrowUp' ? 1 : -1)));
  emit('update-command', historyIndex === -1 ? historyDraft : props.state.history[historyIndex]);
}

function blockLineBreak(event) {
  if (event.inputType === 'insertParagraph' || event.inputType === 'insertLineBreak') event.preventDefault();
}

function pasteCommand(event) {
  if (!/[\r\n]/u.test(event.clipboardData?.getData('text/plain') ?? '')) return;
  event.preventDefault();
  notice.value = '请一次粘贴一条命令';
}

defineExpose({ focusCommand });
</script>

<template>
  <div class="redis-console grid h-full min-h-0 gap-3 p-3">
    <section class="relative min-h-0 min-w-0" aria-label="Redis 控制台">
      <div ref="transcript"
        class="redis-console-terminal h-full overflow-auto rounded-md border border-border bg-[var(--app-input-bg)] p-3 pe-12 font-mono"
        @click.self="focusCommand" @scroll.passive="trackScroll">
        <div role="log" aria-label="命令输出">
          <div v-for="entry in state.log" :key="entry.id" class="mb-3">
            <div class="redis-console-line">
              <span class="select-none text-muted-foreground" aria-hidden="true">redis&gt;</span>
              <span>{{ entry.command }}</span>
            </div>
            <pre :class="entry.failed ? 'text-destructive' : entry.pending ? 'text-muted-foreground' : 'text-foreground'">{{ entry.result }}</pre>
          </div>
        </div>
        <div class="redis-console-line">
          <span class="select-none text-muted-foreground" aria-hidden="true" @click="focusCommand">redis&gt;</span>
          <div ref="editor" class="redis-console-command min-w-0"
            contenteditable="plaintext-only" role="textbox" aria-label="Redis 命令" aria-multiline="false"
            spellcheck="false" autocapitalize="off" enterkeyhint="go"
            @input="updateCommand" @keydown="handleCommandKey" @beforeinput="blockLineBreak"
            @paste="pasteCommand" @drop.prevent></div>
        </div>
        <p v-if="notice" class="text-muted-foreground" role="status">{{ notice }}</p>
      </div>
      <div class="absolute end-3 top-2.5">
        <TooltipHint :text="commandHelp">
          <Button type="button" variant="ghost" size="icon-sm" aria-label="控制台帮助"><HelpCircle /></Button>
        </TooltipHint>
      </div>
    </section>
    <aside class="redis-console-history flex min-h-0 min-w-0 flex-col border-l border-border pl-3">
      <div class="mb-2 flex flex-wrap items-center gap-1">
        <h3 class="mr-auto font-semibold">命令历史</h3>
        <RedisIconButton variant="ghost" :label="remember ? '暂停并清除命令历史' : '启用命令历史'" @click="emit('toggle-history')">
          <Pause v-if="remember" /><Play v-else />
        </RedisIconButton>
        <RedisIconButton variant="ghost" label="清空输出和历史" :disabled="state.log.at(-1)?.pending || (!state.log.length && !state.history.length)"
          @click="emit('clear')"><Trash2 /></RedisIconButton>
      </div>
      <div class="redis-console-history-list min-h-0 flex-1 overflow-auto">
        <p v-if="!remember" class="py-2 text-muted-foreground" role="status">已暂停</p>
        <TooltipHint v-for="item in state.history" :key="item" :text="item.length > 360 ? '点击回填完整命令' : ''">
          <Button type="button" variant="ghost" size="sm"
            class="redis-console-history-row !block !h-auto min-h-11 w-full min-w-0 px-2 py-2 text-left !transition-none"
            @click="recallCommand(item)">
            <code class="redis-console-history-item font-normal">{{ item.length > 360 ? item.slice(0, 360) + '…' : item }}</code>
          </Button>
        </TooltipHint>
      </div>
    </aside>
  </div>
</template>

<style scoped>
.redis-console {
  grid-template-columns: minmax(0, 1fr) minmax(160px, 28%);
  font-size: max(14px, var(--app-font-body-size, 14px));
  line-height: 1.5;
}
.redis-console-line { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 0.6em; }
.redis-console-line > :last-child,
.redis-console-terminal pre { white-space: pre-wrap; overflow-wrap: anywhere; }
.redis-console-command { min-height: 1.5em; outline-offset: 2px; }
.redis-console-command:focus { outline: none; }
.redis-console-terminal:focus-within { border-color: var(--app-focus-border); }
.redis-console-terminal, .redis-console-history-list { scrollbar-gutter: stable; }
.redis-console-history-item {
  display: block;
  font-size: max(14px, var(--app-font-body-size, 14px));
  line-height: 1.5;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
@container (max-width: 540px) {
  .redis-console { grid-template-columns: minmax(0, 1fr); grid-template-rows: minmax(0, 1fr) minmax(5rem, 28%); }
  .redis-console-history { border-left: 0; border-top: 1px solid hsl(var(--border)); padding-left: 0; padding-top: 0.75rem; }
}
</style>
