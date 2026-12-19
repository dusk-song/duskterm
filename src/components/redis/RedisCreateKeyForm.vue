<script setup>
import { computed, ref } from 'vue';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { Label } from '@/components/ui/label';
import SettingsSelect from '@/components/settings/SettingsSelect.vue';
import RedisStringEditor from './RedisStringEditor.vue';
import RedisTypeBadge from './RedisTypeBadge.vue';
import { redisTypes } from './redisTypes';
import { redisTtlUnits, validateRedisCreateKey } from './redisCreateKey';

const form = defineModel({ type: Object, required: true });
const props = defineProps({ id: { type: String, required: true }, busy: Boolean, writable: Boolean, stale: Boolean });
const emit = defineEmits(['submit', 'cancel']);
const keyTouched = ref(false);
const result = computed(() => validateRedisCreateKey(form.value));
const keyError = computed(() => keyTouched.value || form.value.key ? result.value.errors.key : '');
const memberLabel = computed(() => ({ hash: '值', list: '元素', set: '成员', zset: '成员' })[form.value.kind]);
const canSubmit = computed(() => !!result.value.change && props.writable && !props.busy && !props.stale);

function update(field, value) {
  form.value = { ...form.value, [field]: value };
}

function submit() {
  if (canSubmit.value) emit('submit', result.value.change);
}
</script>

<template>
  <form class="flex min-h-0 flex-1 flex-col" autocomplete="off" novalidate @submit.prevent="submit"
    @keydown.ctrl.enter.prevent="submit" @keydown.meta.enter.prevent="submit">
    <div class="min-h-0 flex-1 overflow-auto p-3">
      <div class="grid max-w-2xl gap-4">
        <div class="grid gap-1.5">
          <Label :for="id + '-key'">键名</Label>
          <Input :id="id + '-key'" :model-value="form.key" placeholder="例如 user:123" data-initial-focus
            :disabled="busy" :aria-invalid="!!keyError" @blur="keyTouched = true" @update:model-value="update('key', $event)" />
          <p v-if="keyError" class="text-xs text-destructive" role="alert">{{ keyError }}</p>
        </div>

        <div class="grid gap-1.5">
          <Label>数据类型</Label>
          <div class="flex flex-wrap gap-1.5" role="group" aria-label="数据类型">
            <Button v-for="kind in redisTypes" :key="kind.value" type="button" size="sm" variant="outline"
              class="!px-0"
              :class="form.kind === kind.value ? 'border-primary/60 bg-primary/10' : ''"
              :aria-pressed="form.kind === kind.value" :disabled="busy" @click="update('kind', kind.value)">
              <RedisTypeBadge :kind="kind.value" />
            </Button>
          </div>
        </div>

        <div class="grid gap-1.5">
          <Label>过期时间</Label>
          <div class="flex flex-wrap gap-1.5" role="group" aria-label="过期时间">
            <Button type="button" size="sm" variant="outline"
              :class="form.ttlMode === 'permanent' ? 'border-primary/70 bg-primary/10 text-[var(--app-risk-warning)] hover:bg-primary/20 hover:text-[var(--app-risk-warning)]' : ''"
              :aria-pressed="form.ttlMode === 'permanent'" :disabled="busy" @click="update('ttlMode', 'permanent')">永久</Button>
            <Button type="button" size="sm" variant="outline"
              :class="form.ttlMode === 'custom' ? 'border-primary/70 bg-primary/10 text-[var(--app-risk-warning)] hover:bg-primary/20 hover:text-[var(--app-risk-warning)]' : ''"
              :aria-pressed="form.ttlMode === 'custom'" :disabled="busy" @click="update('ttlMode', 'custom')">自定义</Button>
          </div>
          <div v-if="form.ttlMode === 'custom'" class="flex min-w-0 items-center gap-2">
            <Input :model-value="form.ttlAmount" aria-label="过期时间数值" type="text" inputmode="numeric"
              placeholder="输入正整数" :disabled="busy" :aria-invalid="!!result.errors.ttl" @update:model-value="update('ttlAmount', $event)" />
            <SettingsSelect :model-value="form.ttlUnit" :options="redisTtlUnits" aria-label="过期时间单位"
              class="!w-24 shrink-0" :disabled="busy" @update:model-value="update('ttlUnit', $event)" />
          </div>
          <p v-if="result.errors.ttl" class="text-xs text-destructive" role="alert">{{ result.errors.ttl }}</p>
        </div>

        <div class="grid gap-3 border-t border-border pt-4">
          <RedisStringEditor v-if="form.kind === 'string'" :model-value="form.stringInput" :result="result.stringResult"
            label="值" :disabled="busy" @update:model-value="update('stringInput', $event)" />
          <template v-else>
            <div v-if="form.kind === 'hash'" class="grid gap-1.5">
              <Label :for="id + '-field'">字段名</Label>
              <Input :id="id + '-field'" :model-value="form.field" :disabled="busy" :aria-invalid="!!result.errors.field"
                @update:model-value="update('field', $event)" />
              <p v-if="result.errors.field" class="text-xs text-destructive" role="alert">{{ result.errors.field }}</p>
            </div>
            <div class="grid gap-1.5">
              <Label :for="id + '-value'">{{ memberLabel }}</Label>
              <Textarea :id="id + '-value'" :model-value="form.value" rows="5" class="font-mono" :disabled="busy"
                :aria-invalid="!!result.errors.value" @update:model-value="update('value', $event)" />
              <p v-if="result.errors.value" class="text-xs text-destructive" role="alert">{{ result.errors.value }}</p>
              <p v-else class="text-right text-xs text-muted-foreground">{{ result.valueBytes }} B / 64 KiB</p>
            </div>
            <div v-if="form.kind === 'zset'" class="grid gap-1.5">
              <Label :for="id + '-score'">分数</Label>
              <Input :id="id + '-score'" :model-value="form.score" inputmode="decimal" :disabled="busy"
                :aria-invalid="!!result.errors.score" @update:model-value="update('score', $event)" />
              <p v-if="result.errors.score" class="text-xs text-destructive" role="alert">{{ result.errors.score }}</p>
            </div>
          </template>
        </div>
      </div>
    </div>

    <footer class="flex shrink-0 flex-wrap items-center justify-end gap-2 border-t border-border px-3 py-2.5">
      <p v-if="stale" class="mr-auto text-xs text-destructive" role="status">连接或数据库已变化，请重新打开新建键。</p>
      <Button type="button" variant="outline" size="sm" :disabled="busy" @click="emit('cancel')">取消</Button>
      <Button type="submit" size="sm" :disabled="!canSubmit">{{ busy ? '创建中…' : '创建键' }}</Button>
    </footer>
  </form>
</template>
