export const redisTypes = [
  { value: 'string', label: 'String', glyph: 'S' },
  { value: 'hash', label: 'Hash', glyph: 'H' },
  { value: 'list', label: 'List', glyph: 'L' },
  { value: 'set', label: 'Set', glyph: 'Se' },
  { value: 'zset', label: 'ZSet', glyph: 'Z' },
];

export const redisKeyTypes = [...redisTypes,
  { value: 'stream', label: 'Stream', glyph: 'St' },
  { value: 'json', label: 'Redis JSON', glyph: 'J' },
  { value: 'bitmap', label: 'Bitmap', glyph: 'B' },
  { value: 'timeseries', label: 'Time Series', glyph: 'T' },
  { value: 'vectorset', label: 'Vector Set', glyph: 'V' },
];

const redisViewTypes = [
  { value: 'geo', label: 'Geo', glyph: 'G' },
  { value: 'hyperloglog', label: 'HyperLogLog', glyph: 'HL' },
];

export const redisTypeByName = new Map([...redisKeyTypes, ...redisViewTypes].map(type => [type.value, type]));
export const editableRedisType = new Set(redisTypes.map(type => type.value));
