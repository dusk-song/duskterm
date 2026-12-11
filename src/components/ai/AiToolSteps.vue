<script setup>
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { useSshStore } from '@/stores/ssh';
import { useAiStore, aiInvoke } from '@/stores/ai';
import { useSecurityStore } from '@/stores/security';
import { useCommandKnowledgeStore } from '@/stores/commandKnowledge';
import { findMatchedCommandInPayload } from '@/utils/sensitiveCommand';
import { Button } from '@/components/ui/button';
import { toast } from '@/composables/useToast';
const props = defineProps({ tools: { type: Array, default: () => [] }, requestId: String, messageId: String });
const ssh = useSshStore();
const ai = useAiStore(), security = useSecurityStore(), knowledge = useCommandKnowledgeStore();
const clock = ref(Date.now()), responding = ref(''); let timer;
const stepChoices = ref(new Map());
const approvalSteps = ref(new Set());
const needsApproval = tool => !!props.requestId && tool.status === 'waiting_approval';
const stepOpen = tool => needsApproval(tool) || (stepChoices.value.get(tool.callId)
  ?? (approvalSteps.value.has(tool.callId) || tool.status === 'unknown'));
watch(() => props.tools.find(needsApproval)?.callId, callId => {
  if (callId) approvalSteps.value.add(callId);
}, { immediate: true });
const waiting = computed(() => props.tools.some(tool => tool.status === 'waiting_approval') && !!props.requestId);
watch(() => props.tools.find(tool => tool.status === 'waiting_approval')?.approvalId, () => { responding.value = ''; });
watch(waiting, value => {
  clearInterval(timer); clock.value = Date.now();
  if (value) { timer = setInterval(() => { clock.value = Date.now(); }, 1000); void knowledge.loadEntries().catch(() => {}); }
}, { immediate: true });
onBeforeUnmount(() => clearInterval(timer));
const names = { list_remote_directory: '列出目录', read_remote_text: '读取文本', stat_remote_path: '查看属性',
  find_remote_files: '搜索文件名', search_remote_text: '搜索文本', tail_remote_log: '读取日志尾部',
  preview_remote_edit: '预览文件修改', apply_remote_edit: '写入远程文件',
  execute_ssh_command: '执行 SSH 命令', execute_local_cmd: '执行本地 CMD 命令',
  run_registered_skill: '执行固定脚本', execute_registered_skill: '执行固定脚本', find_registered_skills: '查找固定脚本' };
const states = { running: '查询中…', completed: '已完成', failed: '失败', stopped: '已停止', interrupted: '已中断', waiting_approval: '等待确认', approved: '已批准，正在准备…', denied: '已拒绝，未执行', expired: '确认过期，未执行', unknown: '远端状态未知' };
const skillFor = tool => tool.arguments?.skill;
const isCmd = tool => tool.name === 'execute_local_cmd' || skillFor(tool)?.targetKind === 'cmd';
const directoryActions = { current: '核实任务目录', change: '切换任务目录', list: '列出任务目录' };
const stepName = tool => (tool.name === 'terminal_directory' && directoryActions[tool.arguments?.action]) || names[tool.name] || tool.name;
const isExec = tool => ['execute_ssh_command', 'run_registered_skill', 'execute_registered_skill'].includes(tool.name) || isCmd(tool);
const isEdit = tool => tool.name === 'apply_remote_edit';
const timeoutSecs = tool => skillFor(tool)?.timeoutSecs || 30;
const hasOutput = execution => !!(execution.stdout || execution.stderr);
function stepStatus(tool) {
  if (isEdit(tool) && tool.status === 'running') return '正在写入并校验…';
  if (isEdit(tool) && tool.status === 'unknown') return '文件写入结果未知';
  if (tool.status === 'running' && tool.execution?.outcome === 'exited') return '命令已退出，正在收集输出…';
  if (isExec(tool) && tool.status === 'running') return '执行中…';
  if (tool.execution?.outcome === 'exited' && !tool.execution.outputComplete) {
    return tool.status === 'failed' ? '命令执行失败，输出不完整' : '命令已退出，输出不完整';
  }
  if (tool.execution?.endReason === 'timeout') return hasOutput(tool.execution) ? '超时，保留部分输出' : '超时，未收到输出';
  if (tool.status === 'unknown') return isCmd(tool) ? '本地命令结果未知' : '远端状态未知';
  return states[tool.status] || tool.status;
}
const remaining = tool => Math.max(0, Math.ceil(((tool.approvalExpiresAt || 0) - clock.value) / 1000));
const canDecide = tool => tool.status === 'waiting_approval' && !!tool.approvalId && remaining(tool) > 0 && props.requestId
  && ai.active?.requestId === props.requestId && !ai.active.cancelRequested && !security.isLocked && !responding.value;
const sensitive = tool => findMatchedCommandInPayload(tool.arguments?.command, knowledge.sensitiveRules)?.content;
async function decide(tool, approved, includeReadDirectory = false) {
  if (!canDecide(tool)) return;
  responding.value = tool.approvalId;
  try { await aiInvoke('ai_respond_tool_approval', { requestId: props.requestId, messageId: props.messageId,
    callId: tool.callId, approvalId: tool.approvalId, approved, includeReadDirectory }); }
  catch (e) { responding.value = ''; toast.error(String(e)); }
}
function resultText(text) {
  try { const result = JSON.parse(text); return typeof result.data?.text === 'string'
    ? `${result.data.path} · 字节 ${result.data.offset}–${result.data.endOffset ?? result.data.nextOffset}${result.data.truncated ? '（部分内容）' : ''}\n${result.data.text}`
    : JSON.stringify(result, null, 2); } catch { return text; }
}
</script>

<template>
  <div v-if="tools.length" class="tool-steps" aria-label="工具调用记录">
    <details v-for="(tool, index) in tools" :key="tool.callId" class="tool-step" :open="stepOpen(tool)">
      <summary @click.prevent="!needsApproval(tool) && stepChoices.set(tool.callId, !stepOpen(tool))"><span :class="{ running: tool.status === 'running' }">{{ index + 1 }} · {{ stepName(tool) }}</span><span>{{ tool.approvalMode === 'automatic' ? '自动执行 · ' : '' }}{{ stepStatus(tool) }}</span></summary>
      <div v-if="stepOpen(tool)" class="tool-details">
        <p :title="tool.target">目标：{{ isCmd(tool) ? '本机 Windows CMD' : ssh.getSession(tool.target)?.name || tool.target }}</p>
        <template v-if="isExec(tool)">
          <p>{{ isCmd(tool) ? '执行目录' : '请求目录' }}：{{ tool.root }} · {{ skillFor(tool)?.interpreter || (isCmd(tool) ? 'cmd.exe' : '/bin/sh') }} · 非交互 · 最长 {{ timeoutSecs(tool) }} 秒</p>
          <template v-if="skillFor(tool)">
            <p :title="skillFor(tool).revision">Skill @{{ skillFor(tool).id }} · {{ skillFor(tool).version }} · {{ skillFor(tool).revision.slice(0, 12) }}</p>
            <p>固定入口：{{ skillFor(tool).script }}</p>
            <pre v-if="Object.keys(tool.arguments.parameters || {}).length" aria-label="脚本参数">{{ JSON.stringify(tool.arguments.parameters, null, 2) }}</pre>
          </template>
          <p>用途：{{ tool.arguments?.purpose }}</p>
          <p v-if="tool.approvalMode === 'manual'">已手动批准</p>
          <pre class="command" :aria-label="skillFor(tool) ? '固定脚本与位置参数' : '待执行的完整命令'">{{ tool.arguments?.command }}</pre>
          <p v-if="sensitive(tool)" class="warning">命中敏感命令规则：{{ sensitive(tool) }}</p>
          <p v-if="tool.status === 'waiting_approval'" class="warning">命令可改变{{ isCmd(tool) ? '本机' : '服务器' }}，请审阅完整内容。{{ remaining(tool) }} 秒后确认失效。</p>
          <div v-if="tool.status === 'waiting_approval'" class="approval-actions">
            <Button variant="outline" size="sm" :disabled="!canDecide(tool)" @click="decide(tool, false)">拒绝</Button>
            <Button size="sm" :disabled="!canDecide(tool)" @click="decide(tool, true)">确认执行</Button>
          </div>
          <template v-if="tool.execution">
            <p v-if="tool.execution.elapsedMs">执行耗时：{{ (tool.execution.elapsedMs / 1000).toFixed(1) }} 秒</p>
            <p v-if="tool.execution.exitCode !== null && tool.execution.exitCode !== undefined">退出码：{{ tool.execution.exitCode }}</p>
            <p v-if="tool.execution.signal">退出信号：{{ tool.execution.signal }}</p>
            <p v-if="tool.execution.truncated">输出已截断；最多保留 stdout/stderr 合计 256 KiB，模型收到有界预览。</p>
            <p v-if="tool.execution.encodingReplaced">部分输出无法按 UTF-8 解码，已替换显示。</p>
            <p v-if="tool.execution.endReason === 'timeout' && tool.execution.outcome !== 'exited'">执行超过 {{ timeoutSecs(tool) }} 秒，已请求终止，请核实{{ isCmd(tool) ? '本机' : '远端' }}状态。</p>
            <p v-if="tool.execution.outcome === 'exited' && !tool.execution.outputComplete">{{ tool.status === 'running' ? '已收到退出状态，正在等待剩余输出。' : '已保留退出状态和收到的输出。' }}</p>
            <p v-if="tool.execution.stdout">stdout</p><pre v-if="tool.execution.stdout">{{ tool.execution.stdout }}</pre>
            <p v-if="tool.execution.stderr">stderr</p><pre v-if="tool.execution.stderr">{{ tool.execution.stderr }}</pre>
          </template>
        </template>
        <template v-else-if="tool.name === 'terminal_directory'">
          <p>任务目录：{{ tool.root }}</p>
          <p v-if="tool.arguments?.path">切换目标：{{ tool.arguments.path }}</p>
        </template>
        <template v-else-if="isEdit(tool)">
          <p>文件 {{ tool.root }}</p>
          <template v-if="tool.arguments?.line">
            <p>第 {{ tool.arguments.line }} 行起</p>
            <p>原内容</p><pre class="command">{{ tool.arguments.oldText }}</pre>
            <p>替换为</p><pre class="command">{{ tool.arguments.newText || '（删除此片段）' }}</pre>
          </template>
        </template>
        <template v-else>
          <p>授权范围：{{ tool.root }}</p>
          <p>路径：{{ tool.arguments?.path || '未提供' }}<template v-if="tool.arguments?.offset"> · 偏移 {{ tool.arguments.offset }}</template><template v-if="tool.arguments?.limit"> · 限额 {{ tool.arguments.limit }}</template></p>
        </template>
        <template v-if="!isExec(tool) && tool.status === 'waiting_approval'">
          <p v-if="tool.arguments?.recipient" class="approval-recipient">查询结果将发送到 {{ tool.arguments.recipient }}</p>
          <p v-if="tool.arguments?.approvalDirectory">也可在本轮允许读取目录 {{ tool.arguments.approvalDirectory }} 及其子路径。</p>
          <div class="approval-actions">
            <Button variant="outline" size="sm" :disabled="!canDecide(tool)" @click="decide(tool, false)">拒绝</Button>
            <Button v-if="tool.arguments?.approvalDirectory" variant="outline" size="sm" :disabled="!canDecide(tool)" @click="decide(tool, true, true)">允许读取目录</Button>
            <Button size="sm" :disabled="!canDecide(tool)" @click="decide(tool, true)">{{ isEdit(tool) ? '确认写入' : tool.arguments?.approvalDirectory ? '仅允许此文件' : '确认查询' }}</Button>
          </div>
        </template>
        <p>{{ new Date(tool.startedAt).toLocaleString() }} · {{ (tool.elapsedMs / 1000).toFixed(1) }} 秒</p>
        <pre v-if="tool.result">{{ resultText(tool.result) }}</pre>
      </div>
    </details>
  </div>
</template>

<style scoped>
.approval-actions{display:flex;flex-wrap:wrap;gap:8px;justify-content:flex-end;margin:8px 0}
.approval-recipient{margin-top:8px}
.warning{color:var(--app-text);margin:6px 0}.command{border:1px solid var(--app-border-light);border-radius:6px;padding:8px;max-height:320px}
.tool-steps{display:flex;flex-direction:column;gap:6px;margin-bottom:10px;min-width:0}.tool-step{border:1px solid var(--app-border-light);border-radius:8px;font-size:11px;color:var(--app-text-muted)}summary{cursor:pointer;padding:7px 9px;overflow-wrap:anywhere}summary>span+span{float:right;margin-left:8px}.running{color:var(--color-primary)}.tool-details{padding:0 9px 9px;line-height:1.7;overflow-wrap:anywhere}pre{white-space:pre-wrap;max-height:240px;overflow:auto;margin-top:6px;font:inherit;color:var(--app-text)}
</style>
