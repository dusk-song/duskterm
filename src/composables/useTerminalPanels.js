import { computed } from 'vue';
import { useRedisStore } from '@/stores/redis';
import { useWorkspaceStore } from '@/stores/workspace';

export const TOOLBOX_PANEL_ID = 'toolbox';

export function useTerminalPanels(sshStore) {
  const workspace = useWorkspaceStore();
  const redisStore = useRedisStore();
  const activeKey = computed({
    get: () => workspace.activeId,
    set: value => { workspace.activeId = value; }
  });

  const visibleSessions = computed(() => {
    const terminals = new Map(sshStore.sessions.map(session => [session.id, session]));
    return workspace.panels.map((panel) => {
      if (panel.kind === 'toolbox') return { ...panel, name: '工具箱', protocol: 'toolbox' };
      if (panel.kind === 'redis') return redisStore.sessions[panel.id];
      return terminals.get(panel.id);
    }).filter(Boolean);
  });

  const openToolbox = () => {
    if (workspace.panels.some(panel => panel.id === TOOLBOX_PANEL_ID)) activeKey.value = TOOLBOX_PANEL_ID;
    else workspace.add(TOOLBOX_PANEL_ID, 'toolbox');
  };

  const closeToolbox = () => workspace.remove(TOOLBOX_PANEL_ID);

  const setActivePanel = (panelId) => {
    if (!panelId) return;
    activeKey.value = panelId;
  };

  const movePanel = (dragId, dropId, placement) => {
    if (!dragId || !dropId || dragId === dropId) return;
    workspace.move(dragId, dropId, placement);
  };

  return {
    activeKey,
    visibleSessions,
    setActivePanel,
    movePanel,
    openToolbox,
    closeToolbox
  };
}
