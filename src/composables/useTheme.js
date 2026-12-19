import { useColorMode } from '@vueuse/core';
import { computed, watch } from 'vue';

// One persisted mode controls the application, including teleported UI and xterm.
const colorMode = useColorMode({
  selector: 'html',
  attribute: 'class',
  initialValue: 'auto',
  emitAuto: true,
  modes: { dark: 'dark', light: '' },
  storageKey: 'duskterm-theme',
});

const theme = computed(() => colorMode.state.value === 'dark' ? 'dark' : 'light');
const isDark = computed(() => theme.value === 'dark');
const isFollowingSystem = computed(() => colorMode.store.value === 'auto');

watch(colorMode.store, (mode) => {
  if (!['auto', 'light', 'dark'].includes(mode)) colorMode.value = 'auto';
}, { immediate: true });

watch(isDark, (dark) => {
  if (dark) document.documentElement.setAttribute('data-theme', 'dark');
  else document.documentElement.removeAttribute('data-theme');
}, { immediate: true });

function setTheme(mode) {
  if (mode === 'system') colorMode.value = 'auto';
  else if (mode === 'light' || mode === 'dark') colorMode.value = mode;
}

const toggleTheme = () => setTheme(isDark.value ? 'light' : 'dark');
const followSystem = () => setTheme('system');

export function useTheme() {
  return { isDark, theme, toggleTheme, setTheme, followSystem, isFollowingSystem };
}
