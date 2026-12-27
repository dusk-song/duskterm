// A single writer preserves byte/escape-sequence order. Parsing is independent
// of animation frames; xterm already schedules rendering and yields its parser.
export function createTerminalOutput({ write, onParsed = () => {} }) {
  let chunks = [];
  let head = 0;
  let queued = 0;
  let writing = false;
  let disposed = false;
  let limit = 32 * 1024;
  let idleWaiters = [];
  let scheduled = false;
  const stats = { writes: 0, chars: 0, maxQueuedChars: 0, lastParseMs: 0 };

  function flush() {
    scheduled = false;
    if (disposed || writing || !queued) return;
    const parts = [];
    let size = 0;
    while (head < chunks.length && size < limit) {
      const chunk = chunks[head];
      let take = Math.min(chunk.length, limit - size);
      if (take < chunk.length && /[\uD800-\uDBFF]/.test(chunk[take - 1])) take--;
      if (!take) break;
      parts.push(chunk.slice(0, take));
      size += take;
      queued -= take;
      if (take === chunk.length) chunks[head++] = null;
      else chunks[head] = chunk.slice(take);
    }
    if (head === chunks.length) { chunks = []; head = 0; }
    else if (head > 256) { chunks = chunks.slice(head); head = 0; }
    writing = true;
    const started = performance.now();
    write(parts.join(''), () => {
      writing = false;
      if (disposed) return;
      stats.writes++;
      stats.chars += size;
      stats.lastParseMs = performance.now() - started;
      if (stats.lastParseMs < 6) limit = Math.min(128 * 1024, limit * 2);
      else if (stats.lastParseMs > 12) limit = Math.max(8 * 1024, limit / 2);
      try {
        onParsed();
      } catch (error) {
        // 辅助功能异常不能卡住后端的输出确认。
        console.error('Terminal parse observer failed:', error);
      }
      if (queued) {
        // xterm 自己会在下一轮调度解析，避免再叠加一个零延时定时器。
        scheduled = true;
        queueMicrotask(flush);
      } else {
        const waiters = idleWaiters;
        idleWaiters = [];
        waiters.forEach(resolve => resolve());
      }
    });
  }

  return {
    stats,
    enqueue(text) {
      if (disposed || !text) return;
      chunks.push(text);
      queued += text.length;
      stats.maxQueuedChars = Math.max(stats.maxQueuedChars, queued);
      // A short echo enters xterm immediately, without a frame-sized delay.
      if (!writing && !scheduled) flush();
    },
    idle() {
      if (disposed || (!writing && !queued)) return Promise.resolve();
      return new Promise(resolve => idleWaiters.push(resolve));
    },
    dispose() {
      disposed = true;
      chunks = [];
      queued = 0;
      idleWaiters.forEach(resolve => resolve());
      idleWaiters = [];
    },
  };
}

// Notifications coalesce while data is pending. Do not pull the next binary
// batch until the previous batch has been consumed, providing renderer credit.
export async function attachTerminalOutput({ sessionId, invoke, listen, consume, onError = console.error }) {
  let readId = 0;
  let retryTimer = null;
  let failures = 0;

  // 就绪通知只在空队列首次写入时触发。读取失败时保留序号，独立于后续通知恢复。
  function retry(error) {
    if (disposed || retryTimer !== null) return;
    failures++;
    retryTimer = setTimeout(() => {
      retryTimer = null;
      void drain();
    }, Math.min(2000, 50 * 2 ** Math.min(failures - 1, 6)));
    if (failures === 4) onError(error);
  }
  let disposed = false;
  let reading = null;
  let notified = false;
  function drain() {
    notified = true;
    if (disposed) return Promise.resolve();
    if (reading) return reading;
    reading = (async () => {
      try {
        do {
          notified = false;
          while (!disposed) {
            let result;
            try {
              result = await invoke('read_terminal_output', { sessionId, readId });
            } catch (error) {
              retry(error);
              return;
            }
            failures = 0;
            clearTimeout(retryTimer);
            retryTimer = null;
            if (disposed) break;
            const bytes = result instanceof Uint8Array ? result : new Uint8Array(result);
            if (!bytes.length) break;
            await consume(bytes);
            readId = (readId + 1) >>> 0;
          }
        } while (notified && !disposed);
      } catch (error) {
        // 消费失败可能已经写入部分内容，不能自动整批重放。
        onError(error);
      } finally { reading = null; }
    })();
    return reading;
  }
  const unlisten = await listen(`terminal-output-ready-${sessionId}`, () => {
    void drain();
  });
  try {
    await invoke('attach_terminal_output', { sessionId });
    void drain();
  } catch (error) { unlisten(); throw error; }
  const detach = async () => {
    disposed = true;
    clearTimeout(retryTimer);
    unlisten();
    await invoke('detach_terminal_output', { sessionId });
  };
  detach.flush = drain;
  return detach;
}
