import { defineStore } from 'pinia';
import { Channel } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { invokeCommand, isTauriRuntime } from '@/utils/ipc';
import { loadPreference, savePreference } from '@/utils/preferences';

export const useAppUpdateStore = defineStore('appUpdate', {
  state: () => ({
    currentVersion: '',
    autoCheck: loadPreference('appUpdate').autoCheck !== false,
    status: 'idle',
    info: null,
    downloaded: 0,
    total: null,
    error: '',
    failedAction: 'check',
  }),
  getters: {
    busy: (state) => ['checking', 'downloading', 'installing'].includes(state.status),
    percent: (state) => state.total > 0 ? Math.min(100, Math.floor(state.downloaded / state.total * 100)) : null,
  },
  actions: {
    async loadVersion() {
      if (this.currentVersion || !isTauriRuntime()) return;
      try { this.currentVersion = await getVersion(); } catch { /* Checking remains available. */ }
    },
    setAutoCheck(value) {
      this.autoCheck = Boolean(value);
      savePreference('appUpdate', { autoCheck: this.autoCheck });
    },
    async check() {
      if (this.busy || this.status === 'ready') return this.info;
      this.status = 'checking';
      this.info = null;
      this.error = '';
      try {
        this.info = await invokeCommand('check_app_update');
        this.status = this.info ? 'available' : 'current';
        return this.info;
      } catch (error) {
        this.status = 'error';
        this.failedAction = 'check';
        this.error = String(error);
        return null;
      }
    },
    async download() {
      if (this.busy || !this.info || this.status === 'ready') return;
      this.status = 'downloading';
      this.downloaded = 0;
      this.total = null;
      this.error = '';
      const onProgress = new Channel();
      onProgress.onmessage = ({ downloaded, total }) => {
        this.downloaded = downloaded;
        this.total = total;
      };
      try {
        await invokeCommand('download_app_update', { onProgress });
        this.status = 'ready';
      } catch (error) {
        this.status = 'error';
        this.failedAction = 'download';
        this.error = String(error);
      }
    },
    async install() {
      const retrying = this.status === 'error' && this.failedAction === 'install';
      if (this.busy || (this.status !== 'ready' && !retrying)) return;
      this.status = 'installing';
      this.error = '';
      try {
        await invokeCommand('install_app_update');
      } catch (error) {
        this.status = 'error';
        this.failedAction = 'install';
        this.error = String(error);
      }
    }
  },
});
