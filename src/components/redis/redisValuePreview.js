import { decodeBytes, decodeText, decompressGzip, formatJson, hex, validateStringInput } from './redisBytes.js';

export const modes = [
  ['auto', '自动'], ['utf8', 'UTF-8'], ['json', 'JSON'], ['hex', '十六进制'],
  ['base64', 'Base64 表示'], ['base64-decode', 'Base64 解码'], ['msgpack', 'MessagePack'], ['gzip', 'Gzip 解压'],
].map(([value, label]) => ({ value, label }));

function binary(bytes, label, warning = false) {
  return { text: hex(bytes), label, hex: true, json: false, warning };
}

function decoded(bytes, label) {
  try {
    const text = decodeText(bytes);
    if (!/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(text)) return { text, label };
  } catch { /* 解码成功但不是 UTF-8 时展示解码后的真实字节。 */ }
  return binary(bytes, label + ' · 十六进制');
}

function decodeBase64(text) {
  const compact = text.replace(/[ \t\r\n]/g, '');
  // 允许省略末尾填充，但不能补救残缺的等号或非零填充位。
  const padded = compact.includes('=') ? compact : compact.padEnd(Math.ceil(compact.length / 4) * 4, '=');
  const result = validateStringInput({ format: 'base64', text: padded });
  if (result.error) throw new Error('无效的 Base64');
  return decodeBytes(result.base64);
}

export async function previewRedisValue(value, mode, unpack) {
  const raw = decodeBytes(value.base64);
  const incomplete = raw.length !== value.length;
  const name = modes.find(item => item.value === mode)?.label ?? mode;
  const suffix = incomplete ? ' · 已截断' : '';
  try {
    if (mode === 'hex') return binary(raw, name + suffix);
    if (mode === 'base64') return { text: value.base64, label: name + suffix };
    if (mode === 'utf8') return { text: decodeText(raw), label: name + suffix };
    // 截断的前缀即使碰巧可解析，也不能视为完整文档。
    if (incomplete) {
      if (mode === 'auto') return decoded(raw, '原始预览 · 已截断');
      return binary(raw, '数据已截断，无法完整解析 ' + name + '，已显示原始字节', true);
    }
    if (mode === 'json') return { text: formatJson(decodeText(raw)), label: name, json: true };
    if (mode === 'base64-decode') return decoded(decodeBase64(decodeText(raw)), name);
    if (mode === 'gzip' || (mode === 'auto' && raw[0] === 0x1f && raw[1] === 0x8b && raw[2] === 8)) {
      return decoded(await decompressGzip(raw), 'Gzip 解压');
    }
    if (mode === 'msgpack') return { text: await unpack(value.base64), label: name, json: true };
    const result = decoded(raw, 'UTF-8');
    if (!result.hex) {
      if (/^\s*[\[{]/.test(result.text)) {
        try { return { text: formatJson(result.text), label: 'JSON', json: true }; }
        catch { /* 普通文本也可能以括号开头。 */ }
      }
      return result;
    }
    // MessagePack 无魔数，自动识别只尝试非文本的容器或带长度的值，单字节标量由用户指定。
    const tag = raw[0];
    if ((tag >= 0x80 && tag <= 0xbf) || (tag >= 0xc4 && tag <= 0xc9) || (tag >= 0xd4 && tag <= 0xdf)) {
      return { text: await unpack(value.base64), label: 'MessagePack', json: true };
    }
    return binary(raw, '二进制 · 十六进制');
  } catch {
    if (mode === 'auto') return binary(raw, '二进制 · 十六进制');
    return binary(raw, name + ' 无法预览，已显示原始字节' + suffix, true);
  }
}
