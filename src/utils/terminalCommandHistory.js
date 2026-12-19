const DEFAULT_HISTORY_LIMIT = 200;
const DEFAULT_HISTORY_MIN_LENGTH = 5;

const normalizeCount = (value) => Math.max(1, Math.floor(Number(value) || 1));

const toCharacters = (value) => Array.from(String(value ?? ''));

export const createTerminalInputState = (text = '') => {
  const characters = toCharacters(text);
  return {
    text: characters.join(''),
    cursor: characters.length,
    reliable: true,
  };
};

export const updateTerminalInputState = (state, data) => {
  const current = state && typeof state === 'object' ? state : createTerminalInputState();
  const characters = toCharacters(current.text);
  let cursor = Math.max(0, Math.min(characters.length, Number(current.cursor) || 0));
  let reliable = current.reliable !== false;
  const raw = String(data ?? '');
  const payload = raw.startsWith('\x1b[200~') && raw.endsWith('\x1b[201~')
    ? raw.slice(6, -6)
    : raw;

  if (payload === '\u007f' || payload === '\b') {
    if (cursor > 0) characters.splice(--cursor, 1);
  } else if (payload === '\x1b[3~') {
    if (cursor < characters.length) characters.splice(cursor, 1);
  } else if (payload === '\x1b[D' || payload === '\x1bOD') {
    cursor = Math.max(0, cursor - 1);
  } else if (payload === '\x1b[C' || payload === '\x1bOC') {
    cursor = Math.min(characters.length, cursor + 1);
  } else if (['\x1b[H', '\x1bOH', '\x1b[1~', '\u0001'].includes(payload)) {
    cursor = 0;
  } else if (['\x1b[F', '\x1bOF', '\x1b[4~', '\u0005'].includes(payload)) {
    cursor = characters.length;
  } else if (payload === '\u0017') {
    while (cursor > 0 && /\s/u.test(characters[cursor - 1])) characters.splice(--cursor, 1);
    while (cursor > 0 && !/\s/u.test(characters[cursor - 1])) characters.splice(--cursor, 1);
  } else if (payload === '\u0015') {
    characters.splice(0, cursor);
    cursor = 0;
  } else if (payload === '\u000b') {
    characters.splice(cursor);
  } else if (payload === '\u0003') {
    return createTerminalInputState();
  } else if (isTerminalHistoryNavigation(payload) || payload === '\t') {
    reliable = false;
  } else if (!payload.startsWith('\x1b') && !/[\u0000-\u001F\u007F]/u.test(payload)) {
    const text = characters.slice(0, cursor).join('') + payload + characters.slice(cursor).join('');
    return { text, cursor: cursor + toCharacters(payload).length, reliable };
  } else {
    reliable = false;
  }

  return { text: characters.join(''), cursor, reliable };
};

export const isTerminalHistoryNavigation = (data) => ['\x1b[A', '\x1b[B', '\x1bOA', '\x1bOB'].includes(data);

export const isTerminalProtocolReport = (data) => (
  /^\x1b\[(?:[?>]?[0-9;]+[Rcn]|[IO]|<[0-9;]+[Mm])$/u.test(data)
  || /^\x1b\](?:4|10|11|12|52);[^\r\n\x07]*(?:\x07|\x1b\\)$/u.test(data)
);

export const replaceTerminalInputState = (text, reliable = true) => ({
  ...createTerminalInputState(text),
  reliable,
});

// xterm's cursor is measured in cells, while JavaScript strings use UTF-16.
// Use xterm's column-aware translation both for the prompt and the cursor.
export function readTerminalLogicalLine(buffer, cols, row = buffer?.baseY + buffer?.cursorY) {
  if (!buffer || buffer.type !== 'normal' || !Number.isInteger(row) || row < 0 || row >= buffer.length) return null;

  const cursorRow = buffer.baseY + buffer.cursorY;
  let startRow = row;
  let endRow = row;
  while (startRow > 0 && buffer.getLine(startRow)?.isWrapped) startRow--;
  while (endRow + 1 < buffer.length && buffer.getLine(endRow + 1)?.isWrapped) endRow++;

  let text = '';
  let beforeCursor = null;
  for (let index = startRow; index <= endRow; index++) {
    const line = buffer.getLine(index);
    if (!line) return null;
    let endColumn = Math.min(cols, line.length);
    // A wide character can wrap with an unused cell at the end of the
    // preceding row. That cell is padding, not a space in the command.
    if (index < endRow && buffer.getLine(index + 1)?.getCell(0)?.getWidth() === 2
      && line.getCell(endColumn - 1)?.getChars() === '') {
      endColumn--;
    }
    if (index === cursorRow) {
      beforeCursor = text + line.translateToString(false, 0, Math.min(buffer.cursorX, endColumn));
    }
    text += line.translateToString(index === endRow, 0, endColumn);
  }
  if (beforeCursor !== null && beforeCursor.length > text.length) text = beforeCursor;
  return { text, beforeCursor, startRow, endRow };
}

export function readAnchoredTerminalInput(buffer, cols, anchor, { atCursor = true } = {}) {
  if (!anchor?.marker || anchor.marker.isDisposed) return null;
  const line = readTerminalLogicalLine(buffer, cols, anchor.marker.line);
  if (!line || (atCursor && line.beforeCursor === null)) return null;
  const extracted = extractAnchoredTerminalInput(line.text, anchor.prefix);
  if (!extracted.reliable) return null;
  const beforeCursor = line.beforeCursor === null
    ? { text: '', reliable: true }
    : extractAnchoredTerminalInput(line.beforeCursor, anchor.prefix);
  if (atCursor && !beforeCursor.reliable) return null;
  return {
    text: extracted.text,
    cursor: toCharacters(beforeCursor.text).length,
    reliable: true,
    endRow: line.endRow,
  };
}

export const extractAnchoredTerminalInput = (line, prefix) => {
  const text = String(line ?? '').replace(/\u00a0/g, ' ');
  const anchor = String(prefix ?? '').replace(/\u00a0/g, ' ');
  if (!text.startsWith(anchor)) return { text: '', reliable: false };
  return { text: text.slice(anchor.length), reliable: true };
};

const SENSITIVE_HISTORY_PATTERNS = [
  /(?:^|\s)--?(?:password|passwd|passphrase|token|api[-_]?key|secret|authorization)(?:\s|=|:|$)/iu,
  /(?:^|\s)[A-Z0-9_]*(?:PASSWORD|PASSWD|PASSPHRASE|TOKEN|API_KEY|SECRET|AUTHORIZATION)[A-Z0-9_]*\s*=/iu,
  /\b(?:authorization|proxy-authorization|x-api-key)\s*:/iu,
  /\b(?:mysql|mariadb)(?:\.exe)?\b[^\r\n]*\s-p\S+/iu,
  /\bcurl(?:\.exe)?\b[^\r\n]*(?:-u\s*|--user(?:\s+|=))[^\s:]+:[^\s]+/iu,
  /\b(?:docker|podman)(?:\.exe)?\s+login\b[^\r\n]*\s-p(?:\s|=|\S)/iu,
  /\bredis-cli(?:\.exe)?\b[^\r\n]*\s(?:-a(?:\s|=|\S)|--pass(?:\s|=|$))/iu,
  /\bsshpass(?:\.exe)?\b[^\r\n]*\s-p(?:\s|=|\S)/iu,
  /\b[a-z][a-z0-9+.-]*:\/\/[^\s/@:]*:[^\s/@]+@/iu,
];

export const isRecordableCommandHistory = (command, maxChars = 4096) => {
  const text = String(command ?? '').trim();
  if (!text || /[\u0000-\u0008\u000a-\u001f\u007f-\u009f]/u.test(text) || Array.from(text).length > maxChars) return false;
  return !SENSITIVE_HISTORY_PATTERNS.some((pattern) => pattern.test(text));
};

export const buildTerminalLineReplacementPayload = (command, currentInput = '', {
  applicationCursor = false,
  bracketedPaste = false,
  execute = false,
} = {}) => {
  const text = String(command || '').trim().replace(/\r\n|\r/g, '\n');
  if (!text || /[\u0000-\u0008\u000b-\u001f\u007f-\u009f]/u.test(text)) return null;
  const multiline = text.includes('\n');
  if (multiline && !bracketedPaste && !execute) return null;
  if (text.includes('\t') && !bracketedPaste) return null;
  const endKey = applicationCursor ? '\x1bOF' : '\x1b[F';
  const erase = currentInput ? endKey + '\u007f'.repeat(toCharacters(currentInput).length) : '';
  const content = /[\n\t]/.test(text) && bracketedPaste
    ? `\x1b[200~${text}\x1b[201~`
    : text.replace(/\n/g, '\r');
  return `${erase}${content}${execute ? '\r' : ''}`;
};

export const normalizeCommandHistory = (entries = []) => {
  const normalized = [];
  const indexes = new Map();

  for (const entry of Array.isArray(entries) ? entries : []) {
    const cmd = String(entry?.cmd || '').trim();
    if (!cmd) continue;
    const normalizedEntry = {
      id: Number(entry?.id || 0),
      cmd,
      count: normalizeCount(entry?.count),
      lastUsedAt: Math.max(0, Number(entry?.lastUsedAt || 0)),
    };
    const existingIndex = indexes.get(cmd);
    if (existingIndex !== undefined) {
      normalized[existingIndex].count += normalizedEntry.count;
      if (normalizedEntry.lastUsedAt >= normalized[existingIndex].lastUsedAt) {
        normalized[existingIndex].id = normalizedEntry.id || normalized[existingIndex].id;
        normalized[existingIndex].lastUsedAt = normalizedEntry.lastUsedAt;
      }
      continue;
    }
    indexes.set(cmd, normalized.length);
    normalized.push(normalizedEntry);
  }

  return normalized;
};

export const buildCommandHistoryIndex = (history) => normalizeCommandHistory(history)
  .map((entry, index) => ({ entry, index, folded: entry.cmd.toLowerCase() }))
  .sort((left, right) => (
    right.entry.count - left.entry.count
    || right.entry.lastUsedAt - left.entry.lastUsedAt
    || right.index - left.index
  ));

export const matchCommandHistoryIndex = (
  index,
  rawQuery,
  { excludedCommands = [], limit = 10 } = {},
) => {
  const query = String(rawQuery || '').trim().toLowerCase();
  const max = Math.max(0, Math.floor(Number(limit) || 0));
  if (!query || !max) return [];
  const excluded = new Set(Array.from(excludedCommands || [], (command) => String(command || '')));
  const matches = [];
  for (const { entry, folded } of index) {
    if (!folded.startsWith(query) || excluded.has(entry.cmd)) continue;
    matches.push(entry);
    if (matches.length >= max) break;
  }
  return matches;
};

export const recordCommandHistoryEntry = (
  history,
  command,
  { max = DEFAULT_HISTORY_LIMIT, minLength = DEFAULT_HISTORY_MIN_LENGTH } = {},
) => {
  const text = String(command || '').trim();
  const entries = normalizeCommandHistory(history);
  if (text.length < minLength) return entries;

  const existingIndex = entries.findIndex((entry) => entry.cmd === text);
  const count = existingIndex >= 0 ? entries[existingIndex].count + 1 : 1;
  const existingId = existingIndex >= 0 ? entries[existingIndex].id || 0 : 0;
  if (existingIndex >= 0) entries.splice(existingIndex, 1);
  entries.push({
    id: existingId,
    cmd: text,
    count,
    lastUsedAt: Date.now(),
  });

  const cappedMax = Math.max(1, Number(max) || DEFAULT_HISTORY_LIMIT);
  return entries.slice(-cappedMax);
};
