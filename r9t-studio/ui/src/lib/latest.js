// Denetim başına en çok bir çağrı yolda; arada seçilenlerden yalnız sonuncusu
// gönderilir. Kuyruk modülde tutulur: sayfa değişip dönülse de ikinci çağrı açılmaz.
const queues = new Map();

export function latest(key, value, send) {
  const running = queues.get(key);
  if (running) {
    running.next = { value, send };
    return running.done;
  }
  const q = { next: { value, send }, done: null };
  queues.set(key, q);
  q.done = (async () => {
    try {
      while (q.next) {
        const job = q.next;
        q.next = null;
        await job.send(job.value);
      }
    } finally {
      queues.delete(key);
    }
  })();
  return q.done;
}
