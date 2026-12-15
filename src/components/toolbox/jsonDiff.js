import { compareLosslessNumber, isLosslessNumber, parse, stringify } from 'lossless-json';

export { parse as parseToolboxJson, stringify as stringifyToolboxJson };

const MISSING = Symbol('missing JSON field');

function jsonContainer(value) {
  if (!value || typeof value !== 'object' || isLosslessNumber(value)) return '';
  return Array.isArray(value) ? 'array' : 'object';
}

function jsonEquals(left, right) {
  if (left === right) return true;
  if (isLosslessNumber(left) && isLosslessNumber(right)) return compareLosslessNumber(left, right) === 0;
  const kind = jsonContainer(left);
  if (!kind || kind !== jsonContainer(right)) return false;
  const keys = Object.keys(left);
  return keys.length === Object.keys(right).length && keys.every((key) => Object.hasOwn(right, key) && jsonEquals(left[key], right[key]));
}

function changeType(baseline, value) {
  if (jsonEquals(baseline, value)) return '';
  if (baseline === MISSING) return 'added';
  if (value === MISSING) return 'removed';
  return 'changed';
}

export function compareJsonDocuments(documents) {
  const rows = [];
  const counts = documents.map(() => ({ added: 0, removed: 0, changed: 0 }));

  function visit(values, path) {
    const kind = jsonContainer(values[0]);
    if (kind && values.every((value) => jsonContainer(value) === kind)) {
      const keys = new Set(values.flatMap((value) => Object.keys(value)));
      for (const key of keys) {
        const escaped = key.replaceAll('~', '~0').replaceAll('/', '~1');
        visit(values.map((value) => Object.hasOwn(value, key) ? value[key] : MISSING), `${path}/${escaped}`);
      }
      return;
    }

    const baseline = values[0];
    const changes = values.map((value) => changeType(baseline, value));
    if (!changes.some(Boolean)) return;
    const cells = values.map((value, index) => {
      const change = changes[index];
      if (change) counts[index][change]++;
      return { change, value: value === MISSING ? null : stringify(value) };
    });
    rows.push({ path, cells });
  }

  if (documents.length > 1) visit(documents, '');
  return { rows, counts };
}
