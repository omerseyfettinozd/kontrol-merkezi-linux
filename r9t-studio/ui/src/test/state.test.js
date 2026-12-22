import { beforeEach, expect, test, vi } from 'vitest';

const handlers = {};
const invoke = vi.fn(async (cmd, args) => (args?.method === 'policy' ? { last: null } : {}));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: async (name, fn) => (handlers[name] = fn) }));

const { app, start } = await import('../lib/state.svelte.js');

const policyReads = () => invoke.mock.calls.filter(([, a]) => a?.method === 'policy').length;
const snap = (active_profile, t) => ({ payload: { taken_at_ms: t, authority: { active_profile }, cpu: {}, gpu: {}, fans: {}, power: { battery: {} } } });

beforeEach(() => invoke.mockClear());

test('tepsi sonucu ve mod değişimi politikayı yeniler', async () => {
  await start();
  await new Promise((r) => setTimeout(r));
  invoke.mockClear();
  handlers.snapshot(snap('turbo', 1));
  handlers.snapshot(snap('turbo', 2));
  expect(policyReads()).toBe(0);
  handlers.snapshot(snap('quiet', 3));
  expect(policyReads()).toBe(1);
  handlers['tray-result']({ payload: { name: 'Dengeli modu', ok: true } });
  expect(policyReads()).toBe(2);
  expect(app.toasts.at(-1).text).toBe('Tepsi: Dengeli modu uygulandı.');
});
