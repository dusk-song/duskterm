import assert from 'node:assert/strict';
import test from 'node:test';
import { convertEncoding } from './encoding.js';
import { compareJsonDocuments, parseToolboxJson, stringifyToolboxJson } from './jsonDiff.js';
import { convertTimestamp } from './timestamp.js';

test('JSON formatting and comparison preserve large numbers and distinguish missing values', () => {
  const raw = '{"precision":9007199254740993,"features":{"enabled":null},"a/b":1e3}';
  assert.match(stringifyToolboxJson(parseToolboxJson(raw), null, 2), /9007199254740993/);
  const { rows, counts } = compareJsonDocuments([
    raw,
    '{"a/b":1000,"features":{},"precision":9007199254740992}',
    '{"a/b":999,"features":{"enabled":null},"precision":9007199254740993}',
  ].map((document) => parseToolboxJson(document)));

  assert.deepEqual(rows.map(({ path }) => path), ['/precision', '/features/enabled', '/a~1b']);
  assert.deepEqual(rows[0].cells.map(({ value }) => value), ['9007199254740993', '9007199254740992', '9007199254740993']);
  assert.deepEqual(rows[1].cells.map(({ value }) => value), ['null', null, 'null']);
  assert.deepEqual(counts, [
    { added: 0, removed: 0, changed: 0 },
    { added: 0, removed: 1, changed: 1 },
    { added: 0, removed: 0, changed: 1 },
  ]);
});

test('JSON comparison ignores object property order and respects array indexes', () => {
  const { rows } = compareJsonDocuments([
    '{"items":["a","b"],"obj":{"a":1,"b":2}}',
    '{"obj":{"b":2,"a":1},"items":["b","a"]}',
  ].map((document) => parseToolboxJson(document)));
  assert.deepEqual(rows.map(({ path }) => path), ['/items/0', '/items/1']);
});

test('timestamp conversion handles equivalent epoch units, offsets and invalid calendar dates', () => {
  assert.equal(convertTimestamp('1797328800', 'auto').date.toISOString(), '2026-12-15T10:00:00.000Z');
  assert.equal(convertTimestamp('1797328800000', 'auto').date.toISOString(), '2026-12-15T10:00:00.000Z');
  assert.equal(convertTimestamp('2026-12-15 18:00:00+0800', 'auto').date.toISOString(), '2026-12-15T10:00:00.000Z');
  assert.equal(convertTimestamp('-1', 'ms').date.getTime(), -1);
  assert.equal(convertTimestamp('', 'auto'), null);
  assert.throws(() => convertTimestamp('2026-02-29', 'date'), /有效/);
});

test('encoding round-trips Unicode and rejects invalid hexadecimal or UTF-8', () => {
  const input = '\uFEFFDuskTerm 工具箱😀';
  for (const mode of ['base64', 'url', 'hex']) {
    assert.equal(convertEncoding(convertEncoding(input, mode, false), mode, true), input);
  }
  assert.throws(() => convertEncoding('f', 'hex', true), /成对/);
  assert.throws(() => convertEncoding('ff', 'hex', true));
});
