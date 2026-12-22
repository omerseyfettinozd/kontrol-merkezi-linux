// Bu uygulamanın süreçleri (kendisi ve WebKit yardımcıları): "Kapat" sunulmaz.
import { invoke } from '@tauri-apps/api/core';
import { SvelteSet } from 'svelte/reactivity';

export const ownPids = new SvelteSet();

export async function loadOwnPids() {
  try {
    const list = await invoke('own_pids');
    ownPids.clear();
    for (const pid of list) ownPids.add(pid);
  } catch {
    /* tarayıcıda geliştirme: bilinen liste kalır */
  }
}
