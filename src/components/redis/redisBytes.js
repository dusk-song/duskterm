const utf8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const utf8Encoder = new TextEncoder();
// 与 Rust 端 MAX_BULK_BYTES 一致，按 Redis 默认单个 bulk string 的字节数校验写入。
export const maxBulkBytes = 512 * 1024 * 1024;
const maxGzipOutputBytes = 16 * 1024 * 1024;

export function decodeBytes(text) {
  if (Uint8Array.fromBase64) return Uint8Array.fromBase64(text);
  const binary = atob(text);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < bytes.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}
export function complete(value) {
  if (!value) return false;
  const padding = value.base64.endsWith('==') ? 2 : value.base64.endsWith('=') ? 1 : 0;
  return value.base64.length / 4 * 3 - padding === value.length;
}
function encodeBytes(bytes) {
  if (bytes.toBase64) return bytes.toBase64();
  // 旧版 WebView 分块转换，避免大值展开参数超过调用栈。
  const chunks = [];
  for (let i = 0; i < bytes.length; i += 16384) {
    chunks.push(String.fromCharCode(...bytes.subarray(i, i + 16384)));
  }
  return btoa(chunks.join(''));
}
export const encodeText = text => encodeBytes(utf8Encoder.encode(text));
export function readText(value) {
  if (!value) return null;
  try {
    const bytes = decodeBytes(value.base64);
    if (bytes.length === value.length) {
      const text = utf8.decode(bytes);
      if (!/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(text)) return text;
    }
  } catch { /* The byte viewer provides the lossless representation. */ }
  return null;
}
export function byteLabel(value, text = readText(value)) {
  if (value && !complete(value)) return '已截断 · ' + value.length + ' B';
  return text != null && !/[\x00-\x1f\x7f]/.test(text) ? text || '（空）' : '二进制 · ' + (value?.length ?? 0) + ' B';
}
export const decodeText = bytes => utf8.decode(bytes);

export function formatStringInput(value, format) {
  if (format === 'base64') return value.base64;
  if (format === 'hex') {
    return Array.from(decodeBytes(value.base64), byte => byte.toString(16).padStart(2, '0')).join(' ');
  }
  const text = readText(value);
  return text === null || text.includes('\r') ? null : text;
}

export function validateStringInput({ format, text }) {
  const tooLarge = { error: 'String 值超过 Redis 默认的 512 MiB 上限。' };
  if (text.length > maxBulkBytes * 4) return tooLarge;
  let bytes;
  if (format === 'utf8') {
    bytes = utf8Encoder.encode(text);
  } else {
    const compact = text.replace(/[ \t\r\n]/g, '');
    if (format === 'hex') {
      if (compact.length > maxBulkBytes * 2) return tooLarge;
      if (compact.length % 2 || /[^0-9a-f]/i.test(compact)) {
        return { error: '请输入完整的十六进制字节对。' };
      }
      bytes = new Uint8Array(compact.length / 2);
      for (let index = 0; index < bytes.length; index += 1) {
        bytes[index] = Number.parseInt(compact.slice(index * 2, index * 2 + 2), 16);
      }
    } else {
      if (compact.length > Math.ceil(maxBulkBytes / 3) * 4) return tooLarge;
      const invalid = { error: '请输入标准 Base64，并保留末尾所需的等号。' };
      if (compact.length % 4 || !/^[A-Za-z0-9+/]*={0,2}$/.test(compact)) return invalid;
      try {
        bytes = decodeBytes(compact);
      } catch {
        return invalid;
      }
      if (encodeBytes(bytes) !== compact) return invalid;
      if (bytes.length > maxBulkBytes) return tooLarge;
      return { base64: compact, length: bytes.length };
    }
  }
  if (bytes.length > maxBulkBytes) return tooLarge;
  return { base64: encodeBytes(bytes), length: bytes.length };
}

export function hex(bytes) {
  const rows = [];
  for (let offset = 0; offset < bytes.length; offset += 16) {
    const row = [...bytes.subarray(offset, offset + 16)];
    rows.push([
      offset.toString(16).padStart(8, '0'),
      row.map(byte => byte.toString(16).padStart(2, '0')).join(' ').padEnd(47),
      row.map(byte => byte >= 32 && byte < 127 ? String.fromCharCode(byte) : '.').join(''),
    ].join('  '));
  }
  return rows.join('\n');
}

export function formatJson(text) {
  // 只在解析视图忽略 UTF-8 BOM。保留原始数字和转义，避免大整数经过 Number 后被舍入。
  text = text.replace(/^\uFEFF/, '');
  JSON.parse(text);
  // 大文档保留完整原文，避免分词、缩进倍增内存。
  if (text.length > 524288) return text;
  const tokens = text.match(/"(?:\\.|[^"\\])*"|[^{}\[\],:\s"]+|[{}\[\],:]/g);
  let depth = 0;
  let size = text.length;
  const indent = () => '\n' + '  '.repeat(depth);
  const out = [];
  for (const [index, token] of tokens.entries()) {
    size += depth * 2 + 2;
    if (depth > 64 || size > 524288) return text;
    if (token === '{' || token === '[') {
      depth += 1;
      out.push(token, ['}', ']'].includes(tokens[index + 1]) ? '' : indent());
    } else if (token === '}' || token === ']') {
      depth -= 1;
      out.push(['{', '['].includes(tokens[index - 1]) ? '' : indent(), token);
    } else if (token === ',') out.push(token, indent());
    else if (token === ':') out.push(': ');
    else out.push(token);
  }
  return out.join('');
}

export async function decompressGzip(bytes) {
  const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip')).getReader();
  const chunks = [];
  let size = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) return new Uint8Array(await new Blob(chunks).arrayBuffer());
      size += value.byteLength;
      if (size > maxGzipOutputBytes) throw new Error('解压结果超过预览上限');
      chunks.push(value);
    }
  } finally {
    await reader.cancel().catch(() => {});
  }
}

export function commandArgs(text) {
  const args = [];
  let quote = '';
  let escape = false;
  let started = false;
  let token = '';
  for (const char of text) {
    if (escape) { token += char; escape = false; started = true; }
    else if (char === '\\') { escape = true; }
    else if (quote) {
      if (char === quote) quote = '';
      else token += char;
    } else if (char === "'" || char === '"') { quote = char; started = true; }
    else if (/\s/.test(char)) {
      if (started) args.push(token);
      started = false;
      token = '';
    } else { token += char; started = true; }
  }
  if (quote || escape) throw new Error('命令包含未闭合的引号或转义');
  if (started) args.push(token);
  return args;
}
