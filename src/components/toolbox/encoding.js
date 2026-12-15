export function convertEncoding(text, encoding, decode) {
  if (encoding === 'url') return decode ? decodeURIComponent(text) : encodeURIComponent(text);

  if (decode) {
    const compact = text.replace(/\s/g, '');
    if (encoding === 'hex' && !/^(?:[\da-f]{2})*$/i.test(compact)) {
      throw new Error('Hex 需要成对的十六进制字符');
    }
    const bytes = encoding === 'hex'
      ? Uint8Array.from(compact.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16))
      : Uint8Array.from(atob(compact), (character) => character.charCodeAt(0));
    return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(bytes);
  }

  const bytes = new TextEncoder().encode(text);
  if (encoding === 'hex') return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join(' ');
  const chunks = [];
  for (let index = 0; index < bytes.length; index += 16384) {
    chunks.push(String.fromCharCode(...bytes.subarray(index, index + 16384)));
  }
  return btoa(chunks.join(''));
}
