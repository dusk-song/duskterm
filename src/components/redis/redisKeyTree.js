import { readText } from './redisBytes.js';
import { redisKeyIdentity } from './redisKeyScan.js';

const labels = new Intl.Collator();
const compare = (a, b) => labels.compare(a.label, b.label);

function branch(path, offset, separator) {
  return { path, offset, separator, children: new Map(), leaves: [], pending: [], sorted: null };
}

// 折叠目录只保留原始行引用。展开时按下一处分隔符拆分，重复展开复用子树。
function append(node, row) {
  const { path, offset, separator } = node;
  const text = row.text === undefined ? readText(row.key) : row.text;
  const end = separator && text != null && path.length < 31 ? text.indexOf(separator, offset) : -1;
  if (end < 0) {
    node.leaves.push({ ...row, id: redisKeyIdentity(row),
      label: (text == null ? row.label : text.slice(offset)) || '（空）', fullLabel: row.label });
    node.sorted = null;
    return;
  }
  const part = text.slice(offset, end);
  let child = node.children.get(part);
  if (!child) {
    const next = [...path, part];
    child = branch(next, end + separator.length, separator);
    child.id = 'group:' + JSON.stringify(next);
    child.label = part || '（空）';
    node.children.set(part, child);
    node.sorted = null;
  }
  child.pending.push(row);
}

export function buildRedisKeyTree(keys, separator = ':') {
  const root = branch([], 0, separator);
  for (const row of keys) append(root, row);
  return root;
}

// 扫描追加的页复用已有分组。删除、改名、类型变化与切库使原索引失效。
export function redisKeyIndex() {
  let previous = [];
  let tree;
  return (keys, separator) => {
    if (!tree || tree.separator !== separator || keys.length < previous.length ||
        !previous.every((row, i) => keys[i] === row)) {
      tree = buildRedisKeyTree(keys, separator);
    } else {
      for (let i = previous.length; i < keys.length; i++) append(tree, keys[i]);
    }
    previous = keys;
    return tree;
  };
}

export function flattenRedisKeyTree(root, expandedGroups = new Set()) {
  const rows = [];
  function visit(node, depth) {
    for (const row of node.pending) append(node, row);
    node.pending.length = 0;
    if (!node.sorted) {
      node.sorted = [...node.children.values()].sort(compare);
      node.leaves.sort(compare);
    }
    for (const group of node.sorted) {
      const expanded = expandedGroups.has(group.id);
      rows.push({ id: group.id, label: group.label, group: true, expanded, depth });
      if (expanded) visit(group, depth + 1);
    }
    for (const row of node.leaves) rows.push({ ...row, depth });
  }
  visit(root, 0);
  return rows;
}
