<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue';
import { useTheme } from '@/composables/useTheme';
import { normalizeBackgroundSettings, resolveBackgroundUrl } from '@/utils/background';
import { invokeCommand } from '@/utils/ipc';
import { isReducedPerformance } from '@/utils/performance';

const props = defineProps({ settings: { type: Object, default: () => ({}) } });
const emit = defineEmits(['availability-change', 'resources-in-use-change']);
const { isDark } = useTheme();
const config = computed(() => normalizeBackgroundSettings(props.settings));
const currentLayer = shallowRef(null);
const incomingLayer = shallowRef(null);
const layers = computed(() => [currentLayer.value, incomingLayer.value].filter(Boolean));
const revealing = ref(false);
const layoutSuspended = ref(false);
const videoElements = new Map();
const FADE_DURATION_MS = 200;
// 素材一直没有可显示的首帧时，恢复当前背景。
const LOAD_TIMEOUT_MS = 12_000;
let resolveToken = 0;
let lastDisplayTarget = '';
let resizeTimer = null;
let available = false;
let imageProbe = null;
let loadTimer = null;
let revealFrame = null;
let revealTimer = null;
let incomingReady = false;
// 淡入期间只保留最后一次选择，过渡完成后再占用第二个图层。
let refreshQueued = false;

const displayTarget = () => {
  const scale = window.devicePixelRatio || 1;
  return {
    targetWidth: Math.round(window.screen.width * scale),
    targetHeight: Math.round(window.screen.height * scale),
  };
};

const setAvailability = (next) => {
  if (available === next) return;
  available = next;
  emit('availability-change', next);
};

const setVideoElement = (layer, video) => {
  if (video) videoElements.set(layer.key, video);
  else videoElements.delete(layer.key);
};

const releaseVideo = (layer) => {
  const video = videoElements.get(layer?.key);
  if (!video) return;
  videoElements.delete(layer.key);
  video.pause();
  video.removeAttribute('src');
  video.load();
};

const clearIncomingWork = () => {
  clearTimeout(loadTimer);
  clearTimeout(revealTimer);
  if (revealFrame !== null) cancelAnimationFrame(revealFrame);
  if (imageProbe) imageProbe.removeAttribute('src');
  imageProbe = null;
  loadTimer = null;
  revealTimer = null;
  revealFrame = null;
  incomingReady = false;
  revealing.value = false;
};

const discardIncoming = () => {
  releaseVideo(incomingLayer.value);
  incomingLayer.value = null;
  clearIncomingWork();
};

const clearBackground = () => {
  refreshQueued = false;
  discardIncoming();
  releaseVideo(currentLayer.value);
  currentLayer.value = null;
  setAvailability(false);
};

const versionedAssetUrl = (path, asset, targetSignature) => {
  const url = resolveBackgroundUrl(path);
  if (!url) return '';
  const version = encodeURIComponent(`${asset.resource_id}-${asset.width}x${asset.height}-${targetSignature}`);
  return `${url}${url.includes('?') ? '&' : '?'}background=${version}`;
};

const shouldSkipFade = () => document.hidden || isReducedPerformance() || config.value.opacity <= 0;

const syncVideoPlayback = () => {
  // 加载新素材时暂停旧视频，保留其当前帧。只允许一个视频继续播放。
  const playableLayer = incomingLayer.value ?? (loadTimer === null ? currentLayer.value : null);
  const canPlay = config.value.enabled && !layoutSuspended.value && !shouldSkipFade();
  for (const [key, video] of videoElements) {
    if (canPlay && key === playableLayer?.key) {
      if (video.paused) void video.play().catch(() => {});
    } else if (!video.paused) {
      video.pause();
    }
  }
};

function resumeOrRefresh() {
  if (refreshQueued) {
    refreshQueued = false;
    void resolveBackground();
  } else {
    syncVideoPlayback();
  }
}

const finishSwitch = (layer) => {
  if (layer !== incomingLayer.value) return;
  releaseVideo(currentLayer.value);
  currentLayer.value = layer;
  incomingLayer.value = null;
  clearIncomingWork();
  setAvailability(true);
  resumeOrRefresh();
};

const failSwitch = () => {
  resolveToken += 1;
  discardIncoming();
  resumeOrRefresh();
};

const revealLayer = async (layer) => {
  if (layer !== incomingLayer.value || incomingReady) return;
  incomingReady = true;
  clearTimeout(loadTimer);
  loadTimer = null;
  if (!currentLayer.value || shouldSkipFade()) {
    finishSwitch(layer);
    return;
  }

  // 让新层先以透明状态提交一帧，随后浏览器才能插值 opacity。
  await nextTick();
  if (layer !== incomingLayer.value) return;
  revealFrame = requestAnimationFrame(() => {
    revealFrame = requestAnimationFrame(() => {
      revealFrame = null;
      if (layer !== incomingLayer.value) return;
      revealing.value = true;
      // 窗口隐藏或动画被取消时，transitionend 可能不会触发。
      revealTimer = setTimeout(() => finishSwitch(layer), FADE_DURATION_MS + 50);
    });
  });
};

const handlePlaybackPolicyChange = () => {
  if (incomingReady && shouldSkipFade()) finishSwitch(incomingLayer.value);
  else syncVideoPlayback();
};

async function resolveBackground() {
  const { enabled, resourceId, mediaType: requestedType } = config.value;
  if (!enabled || !resourceId) {
    resolveToken += 1;
    clearBackground();
    return;
  }
  if (revealing.value) {
    refreshQueued = true;
    return;
  }

  const token = ++resolveToken;
  discardIncoming();
  const target = displayTarget();
  const targetSignature = `${target.targetWidth}x${target.targetHeight}`;
  lastDisplayTarget = targetSignature;
  const current = currentLayer.value;
  // 快速点回仍在屏幕上的素材时，直接恢复其播放位置。
  if (current?.resourceId === resourceId && current.mediaType === requestedType
      && (requestedType === 'video' || current.targetSignature === targetSignature)) {
    current.fit.value = config.value.fit;
    syncVideoPlayback();
    return;
  }

  loadTimer = setTimeout(failSwitch, LOAD_TIMEOUT_MS);
  syncVideoPlayback();
  try {
    const asset = await invokeCommand('ensure_background_image', { resourceId, ...target });
    if (token !== resolveToken) return;
    const mediaType = asset.media_type === 'video' ? 'video' : 'image';
    const url = versionedAssetUrl(asset.optimized_path, asset, targetSignature);
    if (!url) {
      failSwitch();
      return;
    }
    if (mediaType === 'image') {
      const probe = new Image();
      imageProbe = probe;
      probe.src = url;
      await probe.decode();
      if (token !== resolveToken) return;
      imageProbe = null;
    }

    const layer = { key: token, resourceId, mediaType, targetSignature, url, fit: ref(config.value.fit) };
    incomingLayer.value = layer;
    if (mediaType === 'image') {
      void revealLayer(layer);
    } else {
      await nextTick();
      if (token === resolveToken) syncVideoPlayback();
    }
  } catch {
    if (token === resolveToken) failSwitch();
  }
}

const handleVideoError = (layer) => {
  if (layer === incomingLayer.value) {
    failSwitch();
  } else if (layer === currentLayer.value) {
    releaseVideo(layer);
    currentLayer.value = null;
    if (incomingReady) finishSwitch(incomingLayer.value);
    else setAvailability(false);
  }
};

const scheduleDisplayRefresh = () => {
  if (!config.value.enabled || config.value.mediaType === 'video') return;
  if (resizeTimer) clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => {
    resizeTimer = null;
    const target = displayTarget();
    const targetSignature = `${target.targetWidth}x${target.targetHeight}`;
    if (targetSignature !== lastDisplayTarget) void resolveBackground();
  }, 250);
};

watch(
  [() => config.value.enabled, () => config.value.resourceId, () => config.value.mediaType],
  () => { void resolveBackground(); },
  { immediate: true }
);
watch(layers, (nextLayers) => {
  // 等媒体节点更新完成后再允许设置页删除已释放的文件。
  emit('resources-in-use-change', [...new Set(nextLayers.map((layer) => layer.resourceId))]);
}, { flush: 'post' });
watch(() => config.value.opacity > 0, handlePlaybackPolicyChange);
watch(isReducedPerformance, handlePlaybackPolicyChange);
watch(layoutSuspended, syncVideoPlayback);
watch(() => config.value.fit, (fit) => {
  const current = currentLayer.value;
  const incoming = incomingLayer.value;
  // 从平铺图片切到视频会自动改为填充，旧图层继续使用自己的铺放方式。
  if (current && (current.resourceId === config.value.resourceId || (!incoming && loadTimer === null))) {
    current.fit.value = fit;
  }
  if (incoming?.resourceId === config.value.resourceId) incoming.fit.value = fit;
});
const handleLayoutInteraction = () => {
  layoutSuspended.value = document.documentElement.hasAttribute('data-layout-interacting');
};

const imageLayerStyle = (layer) => {
  const fit = layer.fit.value;
  const backgroundImage = `url("${layer.url.replace(/"/g, '%22')}")`;
  return {
    backgroundImage,
    backgroundSize: { tile: 'auto', center: 'auto', stretch: '100% 100%' }[fit] ?? fit,
    backgroundRepeat: fit === 'tile' ? 'repeat' : 'no-repeat',
    backgroundPosition: 'center',
  };
};

const mediaLayerStyle = computed(() => ({
  inset: config.value.blur > 0 ? `${-config.value.blur * 2}px` : '0',
  filter: config.value.blur > 0 ? `blur(${config.value.blur}px)` : 'none',
  opacity: config.value.opacity,
}));

const videoStyle = (layer) => ({
  objectFit: { stretch: 'fill', contain: 'contain', center: 'none' }[layer.fit.value] ?? 'cover',
  objectPosition: 'center',
});

const overlayStyle = computed(() => ({
  background: isDark.value ? '#000' : '#f1ece3',
  opacity: isDark.value ? config.value.darkOverlay : config.value.lightOverlay,
}));

onMounted(() => {
  handleLayoutInteraction();
  window.addEventListener('terminal-layout-dragging', handleLayoutInteraction);
  document.addEventListener('visibilitychange', handlePlaybackPolicyChange);
  window.addEventListener('resize', scheduleDisplayRefresh);
});

onBeforeUnmount(() => {
  window.removeEventListener('terminal-layout-dragging', handleLayoutInteraction);
  resolveToken += 1;
  if (resizeTimer) clearTimeout(resizeTimer);
  document.removeEventListener('visibilitychange', handlePlaybackPolicyChange);
  window.removeEventListener('resize', scheduleDisplayRefresh);
  clearBackground();
});
</script>

<template>
  <div v-if="layers.length" class="global-background" aria-hidden="true"
    :style="{ '--background-fade-duration': `${FADE_DURATION_MS}ms` }">
    <div class="global-background__media" :style="mediaLayerStyle">
      <div v-for="layer in layers" :key="layer.key" class="global-background__layer"
        :class="{ 'is-incoming': layer === incomingLayer, 'is-revealing': layer === incomingLayer && revealing }"
        @transitionend.self="finishSwitch(layer)">
        <div v-if="layer.mediaType === 'image'" class="global-background__image" :style="imageLayerStyle(layer)" />
        <video v-else :ref="(video) => setVideoElement(layer, video)" class="global-background__video"
          :style="videoStyle(layer)" :src="layer.url" loop muted playsinline preload="auto" disablepictureinpicture
          @loadeddata="revealLayer(layer)" @canplay="revealLayer(layer)" @error="handleVideoError(layer)" />
      </div>
    </div>
    <div v-if="currentLayer" class="global-background__overlay" :style="overlayStyle" />
  </div>
</template>

<style scoped>
.global-background { position: fixed; inset: 0; overflow: hidden; pointer-events: none; z-index: 0; background: var(--app-workspace-bg); }
.global-background__media, .global-background__layer, .global-background__image, .global-background__overlay { position: absolute; inset: 0; }
.global-background__layer { background: var(--app-workspace-bg); }
.global-background__layer.is-incoming { opacity: 0; }
/* Smoothstep: x(t) = t, y(t) = 3t² − 2t³. */
.global-background__layer.is-revealing {
  opacity: 1;
  transition: opacity var(--background-fade-duration) cubic-bezier(0.333333, 0, 0.666667, 1);
}
.global-background__video { display: block; width: 100%; height: 100%; }
</style>
