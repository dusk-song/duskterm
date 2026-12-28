<script setup>
import { computed, onMounted, reactive, ref, watch } from 'vue';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Switch } from '@/components/ui/switch';
import { Textarea } from '@/components/ui/textarea';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import SessionConfigSidebar from '@/components/session/SessionConfigSidebar.vue';
import TunnelSessionTreeSelect from '@/components/tunnel/TunnelSessionTreeSelect.vue';
import { toast } from '@/composables/useToast';
import { redisModeLabels } from '@/stores/redis';
import { invokeCommand } from '@/utils/ipc';
import { redisErrorMessage } from './redisRecovery';
import { redisCapabilityRows } from './redisCapabilities';
import { useSshStore } from '@/stores/ssh';

const props = defineProps({
  profile: { type: Object, default: null },
  embedded: Boolean,
});
const emit = defineEmits(['cancel', 'saved']);
const formRef = ref(null);
const activeSection = ref('basic');
const sections = [
  { key: 'basic', label: '基础连接' },
  { key: 'connection', label: '连接优化' },
  { key: 'advanced', label: '高级功能' },
];
const initial = props.profile;
const savedSshSessionId = initial?.redis?.sshSessionId?.trim() ? initial.redis.sshSessionId : null;
const initialMode = initial?.redis?.mode ?? 'standalone';
const modes = Object.entries(redisModeLabels).map(([value, label]) => ({ value, label }));
const endpointLabel = ({ host, port }) => (host.includes(':') && !host.startsWith('[') ? '[' + host + ']' : host) + ':' + port;
const defaultPort = mode => mode === 'sentinel' ? 26379 : 6379;
const form = reactive({
  id: initial?.id || crypto.randomUUID(),
  name: initial?.name || '',
  group: initial?.group || '',
  host: initial?.host || '',
  port: initial?.port ?? 6379,
  mode: initialMode,
  mappings: (initial?.redis?.nodeMappings ?? []).map(({ source, target }) => endpointLabel(source) + ' = ' + endpointLabel(target)).join('\n'),
  seeds: (initial?.redis?.seeds ?? []).map(endpointLabel).join('\n'),
  username: initial?.username || '',
  db: initial?.redis?.db ?? 0,
  keySeparator: initial?.redis?.keySeparator ?? ':',
  readOnly: initial?.redis?.readOnly ?? false,
  production: initial?.redis?.production ?? false,
  sshForwarding: Boolean(savedSshSessionId),
  sshSessionId: savedSshSessionId ?? '',
  tls: initial?.redis?.tls ?? false,
  sentinelService: initial?.redis?.sentinelService ?? '',
  sentinelUsername: initial?.redis?.sentinelUsername ?? '',
  sentinelTls: initial?.redis?.sentinelTls ?? false,
  connectTimeout: initial?.connect_timeout ?? 5,
  password: '',
  forgetPassword: false,
  sentinelPassword: '',
  forgetSentinelPassword: false,
});
const pending = ref('');
const diagnostics = ref(null);
const sshStore = useSshStore();
const sshSessions = computed(() => sshStore.savedSessions.filter(session =>
  (session.protocol || 'ssh').trim().toLowerCase() === 'ssh'));
const sshSessionAvailable = computed(() => !!form.sshSessionId.trim()
  && sshSessions.value.some(session => session.id === form.sshSessionId));
onMounted(() => void sshStore.loadSavedSessions({ ifNeeded: true }));
watch(() => form.production, value => { if (value) form.readOnly = true; });
watch(form, () => { diagnostics.value = null; });

function setSshForwarding(enabled) {
  if (enabled === form.sshForwarding) return;
  form.sshSessionId = '';
  form.sshForwarding = enabled;
}

const sentinel = computed(() => form.mode === 'sentinel');
const cluster = computed(() => form.mode === 'cluster');
const endpointMatches = computed(() => {
  if (savedSshSessionId !== (form.sshForwarding ? form.sshSessionId : null)) return false;
  if (!initial || initialMode !== form.mode || initial.host !== form.host.trim() || initial.port !== Number(form.port)
    || initial.username !== form.username.trim() || Boolean(initial.redis?.tls) !== form.tls) return false;
  if (!sentinel.value && !cluster.value) return true;
  if (sentinel.value && (initial.redis.sentinelService !== form.sentinelService.trim()
    || initial.redis.sentinelUsername !== form.sentinelUsername.trim() || !!initial.redis.sentinelTls !== form.sentinelTls)) return false;
  try {
    return JSON.stringify(parseMappings()) === JSON.stringify(initial.redis.nodeMappings ?? [])
      && JSON.stringify(parseSeeds()) === JSON.stringify(initial.redis.seeds ?? []);
  } catch {
    return false;
  }
});
const retainedPassword = computed(() => endpointMatches.value && initial.redis?.passwordSaved && !form.forgetPassword);
const retainedSentinelPassword = computed(() => endpointMatches.value && initial.redis?.sentinelPasswordSaved && !form.forgetSentinelPassword);

watch(() => form.mode, (mode, previous) => {
  if (Number(form.port) === defaultPort(previous)) form.port = defaultPort(mode);
  form.password = '';
  form.sentinelPassword = '';
  form.forgetPassword = false;
  form.forgetSentinelPassword = false;
});

// 映射使用服务端公布地址。TLS 将校验映射后的目标主机名。
function parseMappings() {
  const entries = form.mappings.split(/\n/).map(line => line.trim()).filter(Boolean);
  if (entries.length > 128) throw new Error('最多支持 128 条节点映射');
  return entries.map(line => {
    const parts = line.split('=');
    if (parts.length !== 2) throw new Error('节点映射请填写 来源地址:端口 = 目标地址:端口');
    const [source, target] = parts.map(part => {
      const node = parseAddress(part.trim());
      return { ...node, host: node.host.replace(/^\[|\]$/g, '') };
    });
    return { source, target };
  });
}

function parseSeeds() {
  const addresses = form.seeds.split(/[\n,]/).map(address => address.trim()).filter(Boolean);
  if (addresses.length > 15) throw new Error('最多填写 15 个备用节点。');
  return addresses.map(parseAddress);
}

function parseAddress(address) {
  const parsed = address.match(/^(\[[^\]\s]+\]|[^:\s]+):(\d+)$/);
  const port = Number(parsed?.[2]);
  if (!parsed || port < 1 || port > 65535) throw new Error('节点地址请使用 host:port 或 [IPv6]:port。');
  return { host: parsed[1], port };
}

function readInteger(value, label, min, max) {
  const text = String(value ?? '').trim();
  const number = Number(text);
  if (!/^\d+$/.test(text) || !Number.isSafeInteger(number) || number < min || number > max) {
    throw new Error(`${label}须为 ${min}–${max} 的整数。`);
  }
  return number;
}

function connectionConfig() {
  activeSection.value = 'basic';
  if (!form.name.trim() || !form.host.trim()) throw new Error('请填写会话名称和主机地址。');
  const port = readInteger(form.port, '端口', 1, 65535);
  const db = cluster.value ? 0 : readInteger(form.db, '默认 DB', 0, 4294967295);
  if (sentinel.value && !form.sentinelService.trim()) throw new Error('请填写哨兵主节点服务名。');
  const seeds = sentinel.value || cluster.value ? parseSeeds() : [];
  activeSection.value = 'connection';
  const timeout = readInteger(form.connectTimeout, '连接超时', 1, 30);
  activeSection.value = 'advanced';
  if (form.sshForwarding && !sshSessionAvailable.value) {
    throw new Error(form.sshSessionId ? '原 SSH 会话已不可用，请重新选择' : '开启 SSH 转发后请选择 SSH 会话');
  }
  if (new TextEncoder().encode(form.keySeparator).length > 32 || /[\x00-\x1f\x7f]/.test(form.keySeparator)) {
    throw new Error('键分隔符不能包含控制字符或超过 32 字节。');
  }
  const redis = {
    mode: form.mode, db, tls: form.tls, keySeparator: form.keySeparator,
    production: form.production, readOnly: form.readOnly, sshSessionId: form.sshForwarding ? form.sshSessionId : null,
  };
  if (sentinel.value || cluster.value) {
    redis.seeds = seeds;
    redis.nodeMappings = parseMappings();
  }
  if (sentinel.value) Object.assign(redis, {
    sentinelService: form.sentinelService.trim(),
    sentinelUsername: form.sentinelUsername.trim(),
    sentinelTls: form.sentinelTls,
  });
  return {
    id: form.id,
    name: form.name.trim(),
    group: form.group.trim(),
    host: form.host.trim(),
    port,
    username: form.username.trim(),
    auth_type: 'password',
    protocol: 'redis',
    remarks: initial?.remarks,
    last_connected: initial?.last_connected,
    connect_timeout: timeout,
    redis,
  };
}

async function submit(action) {
  if (pending.value) return;
  pending.value = action;
  const key = `redis-profile:${form.id}`;
  const testing = action === 'test';
  try {
    if (form.sshForwarding && form.sshSessionId) await sshStore.loadSavedSessions({ ifNeeded: true });
    const section = activeSection.value;
    const config = connectionConfig();
    activeSection.value = section;
    toast.loading({ content: testing ? '正在测试 Redis 连接…' : '正在保存 Redis 会话…', key, duration: 0 });
    const result = await invokeCommand(testing ? 'redis_test_profile' : 'redis_save_profile', {
      config, password: form.password || null, forgetPassword: form.forgetPassword,
      sentinelPassword: sentinel.value ? form.sentinelPassword || null : null,
      forgetSentinelPassword: sentinel.value && form.forgetSentinelPassword,
    });
    if (testing) {
      toast.success({ content: 'Redis 连接测试成功', key });
      activeSection.value = 'connection';
      diagnostics.value = result?.capabilities ?? null;
      return;
    }
    const routeChanged = initial && savedSshSessionId !== config.redis.sshSessionId;
    toast.success({ content: routeChanged
      ? 'Redis 会话已保存，重新打开后使用新的连接方式'
      : 'Redis 会话已保存', key });
    form.password = '';
    form.sentinelPassword = '';
    emit('saved', initial ? null : config);
  } catch (cause) {
    toast.error({ content: redisErrorMessage(cause), key, duration: 4000 });
  } finally {
    pending.value = '';
  }
}

defineExpose({
  pending,
  testConnection: () => submit('test'),
  save: () => formRef.value?.requestSubmit(),
});
</script>

<template>
  <section aria-label="Redis 会话配置" class="text-foreground" :class="{ 'h-full min-h-0 overflow-auto': !embedded }">
    <header v-if="!embedded" class="border-b border-border px-4 py-3">
      <h2 class="text-base font-semibold">{{ initial ? '编辑 Redis 会话' : '新建 Redis 会话' }}</h2>
    </header>
    <form ref="formRef" class="redis-profile-form max-w-xl" :class="{ 'px-4 py-3': !embedded }"
      autocomplete="off" novalidate @submit.prevent="submit('save')">
      <div class="flex min-h-0 max-[700px]:flex-col">
        <SessionConfigSidebar v-model="activeSection" :sections="sections" :disabled="!!pending" />
        <div class="min-w-0 flex-1">
          <div v-show="activeSection === 'basic'">
            <div class="form-item">
              <Label for="redis-profile-name">会话名称</Label>
              <Input id="redis-profile-name" v-model="form.name" class="redis-field-control" size="sm" required />
            </div>
            <div class="form-item">
              <Label for="redis-profile-group">分组</Label>
              <Input id="redis-profile-group" v-model="form.group" class="redis-field-control" size="sm" />
            </div>
            <div class="form-item">
              <Label for="redis-profile-mode">连接模式</Label>
              <div class="redis-field-control">
                <SettingsSelect item-class="text-xs" id="redis-profile-mode" v-model="form.mode" class="min-h-8 text-xs"
                  :options="modes" :disabled="!!pending" />
              </div>
            </div>
            <div class="form-item">
              <Label for="redis-profile-host">{{ sentinel ? '哨兵地址' : cluster ? '集群入口地址' : '主机地址' }}</Label>
              <Input id="redis-profile-host" v-model="form.host" class="redis-field-control" size="sm" placeholder="127.0.0.1" required />
            </div>
            <div class="form-item">
              <Label for="redis-profile-port">端口</Label>
              <Input id="redis-profile-port" v-model="form.port" class="redis-field-control" type="text" inputmode="numeric"
                size="sm" :placeholder="String(defaultPort(form.mode))" required />
            </div>
            <div v-if="sentinel || cluster" class="form-item">
              <Label for="redis-profile-seeds">备用节点</Label>
              <Textarea id="redis-profile-seeds" v-model="form.seeds" class="redis-field-control text-xs" rows="2"
                :placeholder="sentinel ? 'redis-sentinel-2:26379\nredis-sentinel-3:26379' : 'redis-node-2:6379\nredis-node-3:6379'" />
            </div>
            <section v-if="sentinel" aria-label="哨兵认证" class="my-3 border-y py-3">
              <div class="form-item">
                <Label for="redis-profile-sentinel-service">主节点服务名</Label>
                <Input id="redis-profile-sentinel-service" v-model="form.sentinelService" class="redis-field-control"
                  size="sm" placeholder="mymaster" required />
              </div>
              <div class="form-item">
                <Label for="redis-profile-sentinel-user">哨兵用户</Label>
                <Input id="redis-profile-sentinel-user" v-model="form.sentinelUsername" class="redis-field-control" size="sm" />
              </div>
              <div class="form-item">
                <Label for="redis-profile-sentinel-password">哨兵密码</Label>
                <div class="redis-field-control grid justify-items-start gap-1">
                  <Input id="redis-profile-sentinel-password" v-model="form.sentinelPassword" type="password" autocomplete="new-password"
                    class="min-h-8" size="sm" :placeholder="retainedSentinelPassword ? '留空保留已存密码' : '可选'" />
                  <Button v-if="retainedSentinelPassword" size="xs" variant="ghost" type="button" @click="form.forgetSentinelPassword = true">移除已保存密码</Button>
                  <Button v-else-if="form.forgetSentinelPassword" size="xs" variant="ghost" type="button" @click="form.forgetSentinelPassword = false">撤销移除密码</Button>
                </div>
              </div>
              <div class="form-item">
                <Label for="redis-profile-sentinel-tls">哨兵 TLS</Label>
                <div class="redis-field-control flex min-h-8 items-center">
                  <Switch id="redis-profile-sentinel-tls" v-model="form.sentinelTls" size="sm" />
                </div>
              </div>
            </section>
            <div class="form-item">
              <Label for="redis-profile-user">{{ sentinel ? '数据节点用户' : '用户名' }}</Label>
              <Input id="redis-profile-user" v-model="form.username" class="redis-field-control" size="sm" placeholder="default" />
            </div>
            <div class="form-item">
              <Label for="redis-profile-password">{{ sentinel ? '数据节点密码' : '密码' }}</Label>
              <div class="redis-field-control grid justify-items-start gap-1">
                <Input id="redis-profile-password" v-model="form.password" type="password" autocomplete="new-password"
                  class="min-h-8" size="sm" :placeholder="retainedPassword ? '留空保留已存密码' : '可选'" />
                <Button v-if="retainedPassword" size="xs" variant="ghost" type="button" @click="form.forgetPassword = true">移除已保存密码</Button>
                <Button v-else-if="form.forgetPassword" size="xs" variant="ghost" type="button" @click="form.forgetPassword = false">撤销移除密码</Button>
              </div>
            </div>
            <div class="form-item">
              <Label for="redis-profile-db">默认 DB</Label>
              <Input id="redis-profile-db" :model-value="cluster ? 0 : form.db" class="redis-field-control" type="text" inputmode="numeric"
                size="sm" :disabled="cluster" required @update:model-value="form.db = $event" />
            </div>
            <div class="form-item">
              <Label for="redis-profile-tls">{{ sentinel ? '数据节点 TLS' : 'TLS' }}</Label>
              <div class="redis-field-control flex min-h-8 items-center">
                <Switch id="redis-profile-tls" v-model="form.tls" size="sm" />
              </div>
            </div>
          </div>
          <div v-show="activeSection === 'connection'">
            <div class="form-item">
              <Label for="redis-profile-timeout">超时（秒）</Label>
              <Input id="redis-profile-timeout" v-model="form.connectTimeout" class="redis-field-control" type="text" inputmode="numeric"
                size="sm" placeholder="5" required />
            </div>
            <dl v-if="diagnostics" class="mt-4 grid gap-2 border-t pt-4" aria-label="连接诊断">
              <div v-for="item in redisCapabilityRows(diagnostics)" :key="item.label" class="form-item">
                <dt class="w-24 shrink-0 pr-2 text-right text-muted-foreground max-[520px]:w-[76px]">{{ item.label }}</dt>
                <dd :class="{ 'text-destructive': item.error }">{{ item.value }}</dd>
              </div>
            </dl>
          </div>
          <div v-show="activeSection === 'advanced'">
            <div class="form-item">
              <Label for="redis-profile-ssh-forwarding">SSH 转发</Label>
              <div class="redis-field-control flex min-h-8 items-center gap-2">
                <Switch id="redis-profile-ssh-forwarding" :model-value="form.sshForwarding" size="sm"
                  :disabled="!!pending" @update:model-value="setSshForwarding" />
              </div>
            </div>
            <div v-if="form.sshForwarding" class="form-item">
              <Label for="redis-profile-ssh-session">SSH 会话</Label>
              <TunnelSessionTreeSelect id="redis-profile-ssh-session" v-model="form.sshSessionId" class="redis-field-control"
                :sessions="sshSessions" :group-order="sshStore.groupOrder" compact :disabled="!!pending" />
            </div>
            <div v-if="sentinel || cluster" class="form-item">
              <Label for="redis-profile-mapping">节点映射</Label>
              <div class="redis-field-control">
                <Textarea id="redis-profile-mapping" v-model="form.mappings" rows="2" class="font-mono text-xs" placeholder="10.0.0.5:6379 = redis.example.com:6379"
                  :title="form.sshForwarding ? '公布地址 = SSH 服务器可达地址，每行一组' : '公布地址 = 实际地址，每行一组'" />
              </div>
            </div>
            <p v-if="initial && !endpointMatches && (initial.redis?.passwordSaved || initial.redis?.sentinelPasswordSaved)" class="text-xs text-destructive">
              目标已变更，请重新填写密码。
            </p>
            <div class="form-item mt-3 border-t pt-3">
              <Label for="redis-profile-production">生产环境</Label>
              <div class="redis-field-control flex items-center gap-2">
                <Switch id="redis-profile-production" v-model="form.production" size="sm" :disabled="!!pending" />
              </div>
            </div>
            <div class="form-item">
              <Label for="redis-profile-read-only">只读</Label>
              <div class="redis-field-control flex min-h-8 items-center">
                <Switch id="redis-profile-read-only" v-model="form.readOnly" size="sm" :disabled="!!pending" />
              </div>
            </div>
            <div class="form-item">
              <Label for="redis-profile-separator">键分隔符</Label>
              <Input id="redis-profile-separator" v-model="form.keySeparator" class="redis-field-control" size="sm"
                autocomplete="off" placeholder="不分组" />
            </div>
          </div>
        </div>
      </div>
      <div v-if="!embedded" class="mt-3 flex flex-wrap gap-2 border-t border-border pt-3">
        <Button variant="outline" size="sm" type="button" :disabled="!!pending" @click="emit('cancel')">返回</Button>
        <Button variant="outline" size="sm" type="button" :disabled="!!pending" @click="submit('test')">{{ pending === 'test' ? '测试中…' : '测试连接' }}</Button>
        <Button size="sm" type="submit" :disabled="!!pending">{{ pending === 'save' ? '保存中…' : initial ? '保存修改' : '保存并连接' }}</Button>
      </div>
    </form>
  </section>
</template>

<style scoped src="../session/sessionFormRows.css"></style>

<style scoped>
.redis-profile-form .form-item > label {
  @apply block leading-5;
}

.redis-field-control {
  @apply w-full min-w-0 max-w-[280px];
}

</style>
