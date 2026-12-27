import { stringOffsetToColumn } from './terminalSearch.js';

// Longer structured tokens come first so URLs, paths and timestamps keep a
// single color even when they contain another recognizable value.
const MATCH_PATTERN = new RegExp([
  String.raw`(?<url>\b(?:https?|ftps?|ssh)://[^\s<>"'\x60]+)`,
  String.raw`(?<timestamp>(?<![\w:])\d{4}[-/]\d{2}[-/]\d{2}(?:[T ](?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:[.,]\d{1,6})?(?:Z|[+-]\d{2}:?\d{2})?)?(?![\w:])|(?<![\w:])(?:[01]\d|2[0-3]):[0-5]\d:[0-5]\d(?:[.,]\d{1,6})?(?![\w:]))`,
  String.raw`(?<ip>(?<![\w:.])(?:[0-9A-Fa-f]{0,4}:){2,7}(?:(?:\d{1,3}\.){3}\d{1,3}|[0-9A-Fa-f]{0,4})(?:%[\w.-]+)?(?![\w:.])|(?<![\w.])(?:\d{1,3}\.){3}\d{1,3}(?![\w.]))`,
  String.raw`(?<path>(?<![\w./:\\])(?:[A-Za-z]:[\\/]|\\\\|~?/)[^\s/\\<>"'\x60|,;()[\]{}][^\s<>"'\x60|,;]*)`,
  String.raw`(?<error>\b(?:ERROR|FATAL|CRITICAL|PANIC|FAILED|FAIL|DENIED)\b|\b(?:error|fatal|critical|panic|failed|fail|denied)(?=[:\]]))`,
  String.raw`(?<warning>\b(?:WARN|WARNING)\b|\b(?:warn|warning)(?=[:\]]))`,
  String.raw`(?<success>\b(?:SUCCESS|SUCCEEDED|OK|PASS|PASSED)\b|\b(?:success|succeeded|ok|pass|passed)(?=[:\]]))`,
  String.raw`(?<info>\b(?:INFO|NOTICE)\b|\b(?:info|notice)(?=[:\]]))`,
  String.raw`(?<debug>\b(?:DEBUG|TRACE)\b|\b(?:debug|trace)(?=[:\]]))`,
  String.raw`(?<quantity>(?<![\w.])\d+(?:\.\d+)?[ \t]?(?:[KMGTPE]i?B|kB|B|bytes?|ms|µs|ns|s|min|h|%)(?![\w.]))`,
].join('|'), 'g');
const MAX_DECORATIONS = 160;
// 快速滚屏时合并约两帧内的刷新，停止输出后仍会补齐最后一屏。
const MIN_REFRESH_MS = 32;
const MAX_MATCHES_PER_LINE = 12;
const MAX_CACHED_HISTORY_ROWS = 8192;
const MATCH_PRIORITY = { error: 0, warning: 0, success: 1, info: 1, ip: 2, url: 2, path: 2,
  quantity: 3, debug: 4, timestamp: 4 };

function isIpAddress(value) {
  if (!value.includes(':')) return value.split('.').every(part => Number(part) <= 255);
  try {
    // URL validates compressed and IPv4-mapped IPv6 forms. Zone identifiers
    // belong to the local interface and are not part of the address itself.
    new URL(`http://[${value.split('%')[0]}]`);
    return true;
  } catch {
    return false;
  }
}

function findMatches(line, text) {
  const matches = [];
  const ascii = /^[\x20-\x7e]*$/.test(text);
  for (const match of text.matchAll(MATCH_PATTERN)) {
    let type;
    for (const group in match.groups) {
      if (match.groups[group] !== undefined) {
        type = group;
        break;
      }
    }
    let value = match[0];
    if (type === 'url' || type === 'path') value = value.replace(/[.,;!?]+$/, '');
    if (type === 'ip' && !isIpAddress(value)) continue;
    const start = ascii ? match.index : stringOffsetToColumn(line, match.index);
    const end = ascii ? match.index + value.length : stringOffsetToColumn(line, match.index + value.length);
    matches.push({ start, end, type });
    if (matches.length >= MAX_MATCHES_PER_LINE) break;
  }
  return matches;
}

function hasDefaultColors(line, match, reusableCell) {
  for (let col = match.start; col < match.end; col++) {
    const cell = line.getCell(col, reusableCell);
    if (cell && (!cell.isFgDefault() || !cell.isBgDefault() || cell.isInverse() || cell.isInvisible())) return false;
  }
  return true;
}

function limitMatches(matches, limit) {
  if (matches.length <= limit) return matches;
  if (!limit) return [];
  return [...matches].sort((a, b) => MATCH_PRIORITY[a.type] - MATCH_PRIORITY[b.type])
    .slice(0, limit).sort((a, b) => a.start - b.start);
}

function disposeRowDecorations(entry, retiredMarkers) {
  // Dispose decorations before their marker: disposing the marker first changes
  // its line to -1 while xterm's decoration service still indexes it by line.
  for (const decoration of entry.decorations) decoration.dispose();
  entry.decorations = [];
  if (entry.marker) retiredMarkers.push(entry.marker);
  entry.marker = null;
  entry.signature = '';
}

export class SemanticHighlightAddon {
  constructor({ active = true, colors } = {}) {
    this.active = active;
    this.colors = colors;
    this.rows = new Map();
    this.retiredMarkers = [];
    this.history = new Map();
    this.historyOrigin = 0;
    this.historyAnchor = null;
    this.historyAnchorLine = 0;
    this.lastViewport = null;
    this.disposables = [];
    this.pending = false;
    this.refreshTimer = null;
    this.lastRefresh = -Infinity;
  }

  activate(term) {
    this.term = term;
    this.disposables.push(
      term.onWriteParsed(() => this.schedule()),
      term.onScroll(() => this.schedule()),
      term.onResize(() => this.invalidate(true)),
      term.buffer.onBufferChange(() => this.invalidate(true)),
      term.onRender(() => {
        // xterm defers deletion from its sorted decoration index until it is
        // read or updated. Keep retired marker coordinates valid through that render.
        this.flushRetiredMarkers();
        // Scrollbar movement can also change the rendered viewport while the
        // normal write/scroll notifications are being coalesced.
        const buffer = term.buffer.active;
        if (this.lastViewport?.first !== buffer.viewportY) this.schedule();
      }),
    );
    this.schedule();
  }

  setActive(active) {
    if (this.active === active) return;
    this.active = active;
    this.invalidate();
  }

  setColors(colors) {
    if (Object.keys(colors).every(type => colors[type] === this.colors?.[type])) return;
    this.colors = colors;
    this.invalidate();
  }

  invalidate(resetHistory = false) {
    this.cancelRefresh();
    this.clear();
    if (resetHistory) this.clearHistory();
    this.schedule();
  }

  cancelRefresh() {
    clearTimeout(this.refreshTimer);
    this.refreshTimer = null;
    this.pending = false;
    this.lastRefresh = -Infinity;
  }

  schedule() {
    if (this.pending || !this.active || !this.term || this.term.buffer.active.type !== 'normal') return;
    this.pending = true;
    const refresh = () => {
      if (!this.pending) return;
      this.pending = false;
      this.refreshTimer = null;
      this.lastRefresh = performance.now();
      this.refresh();
    };
    const delay = this.lastRefresh + MIN_REFRESH_MS - performance.now();
    if (delay > 0) this.refreshTimer = setTimeout(refresh, delay);
    else queueMicrotask(refresh);
  }

  trackHistory(buffer) {
    if (buffer.baseY === 0) {
      if (this.historyAnchor || this.history.size) this.clearHistory();
      return;
    }
    if (this.historyAnchor?.isDisposed) this.clearHistory();
    if (this.historyAnchor) {
      const trimmed = this.historyAnchorLine - this.historyAnchor.line;
      if (trimmed < 0) this.clearHistory();
      else {
        this.historyOrigin += trimmed;
        this.historyAnchorLine = this.historyAnchor.line;
      }
    }
    // A marker in scrollback follows trimming without the need to move every
    // cached row index. Refresh it occasionally so it stays away from the oldest line.
    const latest = buffer.baseY - 1;
    if (latest >= 0 && (!this.historyAnchor || latest - this.historyAnchor.line > 1024)) {
      this.historyAnchor?.dispose();
      this.historyAnchor = this.term.registerMarker(latest - buffer.baseY - buffer.cursorY);
      this.historyAnchorLine = this.historyAnchor?.line ?? 0;
    }
  }

  historyMatches(buffer, row, reusableCell) {
    const key = this.historyOrigin + row;
    const cached = this.history.get(key);
    if (cached) {
      this.history.delete(key);
      this.history.set(key, cached);
      return cached;
    }
    const line = buffer.getLine(row);
    const matches = line ? findMatches(line, line.translateToString(true))
      .filter(match => hasDefaultColors(line, match, reusableCell)) : [];
    this.history.set(key, matches);
    if (this.history.size > MAX_CACHED_HISTORY_ROWS) this.history.delete(this.history.keys().next().value);
    return matches;
  }

  refresh() {
    const term = this.term;
    if (!term || !this.active || term.buffer.active.type !== 'normal') return;
    const buffer = term.buffer.active;
    const reusableCell = buffer.getNullCell();
    const first = buffer.viewportY;
    const last = first + term.rows;
    this.trackHistory(buffer);
    const historical = last <= buffer.baseY;
    if (historical && this.lastViewport?.historical && this.lastViewport.first === first
      && this.lastViewport.last === last && this.lastViewport.origin === this.historyOrigin) {
      // An unchanged scrollback viewport does not need to be processed when
      // additional output arrives below it.
      return;
    }
    this.lastViewport = { first, last, historical, origin: this.historyOrigin };
    // Markers track trimming of the scrollback buffer. Keep a single marker per highlighted row.
    const previous = new Map();
    for (const [row, entry] of this.rows) {
      const currentRow = entry.marker ? entry.marker.line : row;
      if (currentRow < first || currentRow >= last || entry.marker?.isDisposed) {
        disposeRowDecorations(entry, this.retiredMarkers);
        continue;
      }
      const existing = previous.get(currentRow);
      if (existing?.marker && !entry.marker) continue;
      if (existing) disposeRowDecorations(existing, this.retiredMarkers);
      previous.set(currentRow, entry);
    }

    const prepared = [];
    let remainingMatches = 0;
    for (let row = first; row < last; row++) {
      const entry = previous.get(row) || { text: null, matches: [], marker: null, signature: '', decorations: [] };
      let candidates;
      if (row < buffer.baseY) {
        candidates = this.historyMatches(buffer, row, reusableCell);
        entry.text = null;
        entry.matches = [];
      } else {
        const line = buffer.getLine(row);
        if (!line) continue;
        const text = line.translateToString(true);
        if (entry.text !== text) {
          entry.text = text;
          entry.matches = findMatches(line, text);
        }
        candidates = entry.matches.filter(match => hasDefaultColors(line, match, reusableCell));
      }
      prepared.push({ row, entry, candidates });
      remainingMatches += candidates.length;
    }

    const rows = new Map();
    let count = 0;
    for (const { row, entry, candidates } of prepared) {
      // Distribute the decoration budget across the viewport. As dense output
      // reaches the cap, prioritize log levels and addresses over muted metadata.
      const remainingBudget = MAX_DECORATIONS - count;
      const limit = remainingMatches > remainingBudget
        ? Math.min(remainingBudget, Math.max(1, Math.ceil(remainingBudget * candidates.length / remainingMatches)))
        : candidates.length;
      remainingMatches -= candidates.length;
      const eligible = limitMatches(candidates, limit);
      const signature = eligible.map(match => `${match.start}:${match.end}:${match.type}`).join(',');
      if (signature !== entry.signature) {
        disposeRowDecorations(entry, this.retiredMarkers);
        if (eligible.length) {
          const marker = term.registerMarker(row - buffer.baseY - buffer.cursorY);
          if (marker) {
            entry.marker = marker;
            for (const match of eligible) {
              const decoration = term.registerDecoration({ marker, x: match.start, width: match.end - match.start,
                foregroundColor: this.colors[match.type], layer: 'bottom' });
              if (decoration) {
                // Inserting a decoration also flushes xterm's pending deletions.
                // Retire those markers even when a render is temporarily paused.
                if (this.retiredMarkers.length) this.flushRetiredMarkers();
                entry.decorations.push(decoration);
              }
            }
            if (entry.decorations.length === eligible.length) entry.signature = signature;
            else disposeRowDecorations(entry, this.retiredMarkers);
          }
        }
      }
      count += entry.decorations.length;
      rows.set(row, entry);
    }
    for (const [row, entry] of previous) {
      if (!rows.has(row)) disposeRowDecorations(entry, this.retiredMarkers);
    }
    this.rows = rows;
  }

  clear() {
    for (const entry of this.rows.values()) disposeRowDecorations(entry, this.retiredMarkers);
    this.rows.clear();
    this.lastViewport = null;
  }

  flushRetiredMarkers() {
    for (const marker of this.retiredMarkers) marker.dispose();
    this.retiredMarkers.length = 0;
  }

  clearHistory() {
    this.historyAnchor?.dispose();
    this.historyAnchor = null;
    this.historyAnchorLine = 0;
    this.historyOrigin = 0;
    this.history.clear();
    this.lastViewport = null;
  }

  dispose() {
    this.cancelRefresh();
    this.clear();
    this.flushRetiredMarkers();
    this.clearHistory();
    for (const disposable of this.disposables) disposable.dispose();
    this.disposables = [];
    this.term = null;
  }
}
