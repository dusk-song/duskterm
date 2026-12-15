const MATCH_LIMIT = 500;

export function evaluateRegex({ pattern, flags, text, replacement, mode }) {
  const regex = new RegExp(pattern, flags);
  if (mode === 'replace') return { replacement: text.replace(regex, replacement) };

  const matches = regex.global ? text.matchAll(regex) : [regex.exec(text)].filter(Boolean);
  const rows = [];
  let line = 1;
  let nextBreak = text.indexOf('\n');
  for (const match of matches) {
    if (rows.length === MATCH_LIMIT) return { rows, truncated: true };
    while (nextBreak >= 0 && nextBreak < match.index) {
      line++;
      nextBreak = text.indexOf('\n', nextBreak + 1);
    }
    rows.push({ text: match[0], index: match.index, line, groups: match.slice(1), named: match.groups });
  }
  return { rows, truncated: false };
}

self.onmessage = ({ data }) => {
  try {
    self.postMessage(evaluateRegex(data));
  } catch (error) {
    self.postMessage({ error: error.message });
  }
};
