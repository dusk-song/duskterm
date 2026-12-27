import { defaultDesktopPetSettings } from './desktopPet';
import { defaultBackgroundSettings } from './background';
import { normalizeBindingCombo } from './keybindings';

const PREFERENCE_DEFINITIONS = {
  appTheme: {
    storageKey: 'duskterm-theme',
    defaults: {
      mode: 'system',  // 'light' | 'dark' | 'system'
    }
  },
  keybindings: {
    storageKey: 'keybindings-v1',
    defaults: {
      splitHorizontal: 'Ctrl+Shift+U',
      splitVertical: 'Ctrl+Alt+I',
      closeSession: 'Ctrl+Shift+W',
      closeSplitTerminal: 'Ctrl+Alt+W',
      nextSession: 'Ctrl+Tab',
      prevSession: 'Ctrl+Shift+Tab',
      sessionList: 'Alt+1',
      sftpPanel: 'Alt+2',
      commandKnowledge: 'Alt+3',
      transferList: 'Alt+4',
      aiPanel: 'Alt+5',
      hideOtherPanels: 'Alt+6',
      sftpParentDirectory: 'Mouse4',
      overview: 'Ctrl+`',
      copySession: 'Ctrl+P',
      toggleFind: 'Ctrl+Shift+F',
      selectTerminalSuggestion: 'Alt+ArrowDown'
    }
  },
  terminalTheme: {
    storageKey: 'terminal-theme-v1',
    defaults: {
      theme: 'duskWarm',
      scrollback: 50000, // 新终端保留的历史行数
      rightClickBehavior: 'smart-copy',
      sessionPresentation: 'current'
    }
  },
  commandHistory: {
    storageKey: 'command-history-settings-v1',
    defaults: {
      enabled: true
    }
  },
  appUpdate: {
    storageKey: 'app-update-settings-v1',
    defaults: {
      autoCheck: true
    }
  },
  sessionList: {
    storageKey: 'session-list-settings-v1',
    defaults: {
      expandedGroupKeys: []
    }
  },
  mainUi: {
    storageKey: 'main-ui-settings-v1',
    defaults: {
      showWelcome: true,
      background: defaultBackgroundSettings,
      desktopPet: defaultDesktopPetSettings,
      recentSessions: {
        enabled: true,
        limit: 6
      }
    }
  }
};

const getPreferenceMeta = (name) => PREFERENCE_DEFINITIONS[name] || null;

function getPreferenceStorageKey(name) {
  return getPreferenceMeta(name)?.storageKey || '';
}

function getPreferenceDefaults(name) {
  const defaults = getPreferenceMeta(name)?.defaults || {};
  return { ...defaults };
}

function loadPreference(name) {
  const meta = getPreferenceMeta(name);
  if (!meta) return {};
  try {
    const raw = localStorage.getItem(meta.storageKey);
    if (!raw) return { ...meta.defaults };
    const parsed = JSON.parse(raw);
    if (name === 'keybindings' && parsed) {
      delete parsed.toggleLineNumbers;
      if (parsed.commandKnowledge === 'Ctrl+Shift+3') {
        parsed.commandKnowledge = meta.defaults.commandKnowledge;
      }
      // 升级前已绑定 Alt+6 的用户保留原快捷键，新动作留空待手动配置。
      const defaultHideOtherPanelsCombo = normalizeBindingCombo(meta.defaults.hideOtherPanels);
      if (!Object.hasOwn(parsed, 'hideOtherPanels') && Object.entries(parsed).some(([action, combo]) =>
        Object.hasOwn(meta.defaults, action) && normalizeBindingCombo(combo) === defaultHideOtherPanelsCombo
      )) {
        parsed.hideOtherPanels = '';
      }
    }
    if (name === 'terminalTheme' && parsed) delete parsed.showLineNumbers;
    return { ...meta.defaults, ...(parsed || {}) };
  } catch (e) {
    return { ...meta.defaults };
  }
}

function savePreference(name, value) {
  const meta = getPreferenceMeta(name);
  if (!meta) return { ...(value || {}) };
  const next = { ...meta.defaults, ...(value || {}) };
  localStorage.setItem(meta.storageKey, JSON.stringify(next));
  return next;
}

export {
  getPreferenceDefaults, getPreferenceStorageKey, loadPreference, PREFERENCE_DEFINITIONS, savePreference
};

