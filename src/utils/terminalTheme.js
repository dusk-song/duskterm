import {
  getPreferenceDefaults,
  getPreferenceStorageKey,
  loadPreference,
  savePreference
} from './preferences';
import {
  resolveScrollback,
  resolveTerminalSessionPresentation,
  TERMINAL_SESSION_PRESENTATIONS
} from './terminalPresentation';

const TERMINAL_THEME_KEY = getPreferenceStorageKey('terminalTheme');
const TERMINAL_RIGHT_CLICK_BEHAVIORS = {
  SMART_COPY: 'smart-copy',
  CONTEXT_MENU: 'context-menu'
};

const terminalThemes = {
  duskWarm: {
    name: '暖色（跟随主题）',
    theme: {
      background: '#121213',
      foreground: '#e4e0d8',
      cursor: '#d1b16b',
      cursorAccent: '#121213',
      selectionBackground: 'rgba(192,132,47,0.46)',
      selectionInactiveBackground: 'rgba(192,132,47,0.28)',
      black: '#111113',
      red: '#d17a72',
      green: '#b8a06a',
      yellow: '#d1b16b',
      blue: '#6ca6d9',
      magenta: '#b59a7a',
      cyan: '#a59b8f',
      white: '#e4e0d8',
      brightBlack: '#6f6860',
      brightRed: '#e18b82',
      brightGreen: '#c7ad78',
      brightYellow: '#e0bd78',
      brightBlue: '#8fc7ff',
      brightMagenta: '#c6aa8a',
      brightCyan: '#b8aea3',
      brightWhite: '#f1ece4'
    }
  },
  duskWarmLight: {
    name: '暖色亮色配色',
    theme: {
      background: '#f4f1eb',
      foreground: '#37342f',
      cursor: '#815820',
      cursorAccent: '#f4f1eb',
      selectionBackground: '#d8b86f',
      selectionForeground: '#211c16',
      selectionInactiveBackground: '#ead9b4',
      black: '#37342f',
      red: '#a3483f',
      green: '#43663e',
      yellow: '#8a5a16',
      blue: '#3c5e8f',
      magenta: '#805379',
      cyan: '#306568',
      white: '#f7f3eb',
      brightBlack: '#6f6860',
      brightRed: '#b75a51',
      brightGreen: '#4e7648',
      brightYellow: '#9d6b22',
      brightBlue: '#4c6d9b',
      brightMagenta: '#94628d',
      brightCyan: '#39767a',
      brightWhite: '#fffaf2'
    }
  },
  default: {
    name: '经典 ANSI（跟随主题）',
    theme: {
      background: '#121213',
      foreground: '#e4e0d8',
      cursor: '#d1b16b',
      cursorAccent: '#121213',
      selectionBackground: 'rgba(192,132,47,0.46)',
      selectionInactiveBackground: 'rgba(192,132,47,0.28)',
      black: '#000000',
      red: '#ff5f5f',
      green: '#5fff87',
      yellow: '#ffd75f',
      blue: '#5f87ff',
      magenta: '#af87ff',
      cyan: '#5fffff',
      white: '#ffffff',
      brightBlack: '#5c6370',
      brightRed: '#ff6c6b',
      brightGreen: '#98be65',
      brightYellow: '#ecbe7b',
      brightBlue: '#51afef',
      brightMagenta: '#c678dd',
      brightCyan: '#46d9ff',
      brightWhite: '#d7d7d7'
    }
  },
  classicLight: {
    name: '经典 ANSI 亮色配色',
    theme: {
      background: '#f4f1eb',
      foreground: '#37342f',
      cursor: '#815820',
      cursorAccent: '#f4f1eb',
      selectionBackground: '#d8b86f',
      selectionForeground: '#211c16',
      selectionInactiveBackground: '#ead9b4',
      black: '#222222',
      red: '#a82020',
      green: '#246d35',
      yellow: '#805611',
      blue: '#2457a6',
      magenta: '#842b95',
      cyan: '#146a75',
      white: '#f7f3eb',
      brightBlack: '#686868',
      brightRed: '#b53732',
      brightGreen: '#327b40',
      brightYellow: '#91621b',
      brightBlue: '#3467ba',
      brightMagenta: '#943caa',
      brightCyan: '#217b84',
      brightWhite: '#fffaf2'
    }
  }
};

const defaultTerminalThemeSettings = getPreferenceDefaults('terminalTheme');

export function resolveTerminalFontChoice(fontFamily) {
  const value = String(fontFamily ?? '').trim();
  // Older versions saved Maple Mono as the default for every new session.
  return !value || value === 'default' || /^(['"]?)Maple Mono\1$/i.test(value) ? 'default' : value;
}

export function getSystemMonoFontFamily() {
  return getComputedStyle(document.documentElement).getPropertyValue('--font-mono-system').trim() || 'monospace';
}

export function buildTerminalFontFamily(configuredFontFamily) {
  const systemFontFamily = getSystemMonoFontFamily();
  const value = resolveTerminalFontChoice(configuredFontFamily);
  if (value === 'default') return systemFontFamily;
  const isFormatted = value.includes(',') || value.startsWith('"') || value.startsWith("'");
  const primary = !isFormatted && /\s/.test(value) ? `"${value.replace(/"/g, '\\"')}"` : value;
  return `${primary}, ${systemFontFamily}`;
}

function resolveTerminalThemeKey(themeKey) {
  const fallback = defaultTerminalThemeSettings.theme || 'duskWarm';
  const raw = String(themeKey || '').trim();
  if (!raw) return fallback;
  const lower = raw.toLowerCase();
  // Existing fixed-light selections are migrated to their adaptive palette.
  if (lower === 'duskwarmlight' || lower === 'duskwarm') return 'duskWarm';
  if (lower === 'default' || lower === 'classiclight') return 'default';
  return fallback;
}

function resolveTerminalRightClickBehavior(behavior) {
  return behavior === TERMINAL_RIGHT_CLICK_BEHAVIORS.CONTEXT_MENU
    ? TERMINAL_RIGHT_CLICK_BEHAVIORS.CONTEXT_MENU
    : TERMINAL_RIGHT_CLICK_BEHAVIORS.SMART_COPY;
}

function loadTerminalThemeSettings() {
  const settings = loadPreference('terminalTheme');
  return {
    ...settings,
    scrollback: resolveScrollback(settings?.scrollback),
    theme: resolveTerminalThemeKey(settings.theme),
    rightClickBehavior: resolveTerminalRightClickBehavior(settings.rightClickBehavior),
    sessionPresentation: resolveTerminalSessionPresentation(settings.sessionPresentation)
  };
}

function saveTerminalThemeSettings(settings) {
  return savePreference('terminalTheme', {
    ...settings,
    scrollback: resolveScrollback(settings?.scrollback),
    theme: resolveTerminalThemeKey(settings?.theme),
    rightClickBehavior: resolveTerminalRightClickBehavior(settings?.rightClickBehavior),
    sessionPresentation: resolveTerminalSessionPresentation(settings?.sessionPresentation)
  });
}

function normalizeXtermTheme(theme = {}) {
  const selectionBackground = theme.selectionBackground || theme.selection || 'rgba(255,255,255,0.42)';
  const selectionInactiveBackground = theme.selectionInactiveBackground || selectionBackground;
  const cursor = theme.cursor || theme.foreground || '#d4d4d4';
  const cursorAccent = theme.cursorAccent || theme.background || '#1e1e1e';
  const { selection, ...rest } = theme;

  return {
    ...rest,
    cursor,
    cursorAccent,
    selectionBackground,
    selectionInactiveBackground
  };
}

function getTerminalTheme(themeKey, isDark = true) {
  const resolvedKey = resolveTerminalThemeKey(themeKey);
  const effectiveKey = isDark
    ? resolvedKey
    : resolvedKey === 'default' ? 'classicLight' : 'duskWarmLight';
  return normalizeXtermTheme(terminalThemes[effectiveKey]?.theme || terminalThemes.duskWarm.theme);
}

export function getTerminalSemanticColors(themeKey, isDark = true) {
  const theme = getTerminalTheme(themeKey, isDark);
  const warm = resolveTerminalThemeKey(themeKey) === 'duskWarm';
  const muted = isDark ? (warm ? '#a69e92' : '#a3abb8') : (warm ? '#6d655b' : '#626b77');
  return {
    error: theme.red,
    warning: theme.yellow,
    success: isDark && warm ? '#89bd89' : theme.green,
    info: isDark && warm ? '#7cbbbf' : theme.cyan,
    debug: muted,
    ip: theme.blue,
    url: theme.blue,
    path: isDark && warm ? '#c5a3d7' : theme.magenta,
    timestamp: muted,
    quantity: isDark ? (warm ? '#dfa872' : '#ffae66') : '#8c511d',
  };
}

function getTerminalThemeOptions() {
  return ['duskWarm', 'default'].map(key => ({
    key,
    name: terminalThemes[key].name
  }));
}

export {
  TERMINAL_THEME_KEY,
  TERMINAL_RIGHT_CLICK_BEHAVIORS,
  TERMINAL_SESSION_PRESENTATIONS,
  terminalThemes,
  defaultTerminalThemeSettings,
  loadTerminalThemeSettings,
  saveTerminalThemeSettings,
  getTerminalTheme,
  getTerminalThemeOptions,
  resolveTerminalRightClickBehavior,
  resolveTerminalSessionPresentation
};
