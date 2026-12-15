const ISO_DATE_TIME = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2})(?:\.(\d{1,3}))?)?(Z|[+-]\d{2}:?\d{2})?)?$/i;
const TIMESTAMP = /^[+-]?\d+(?:\.\d+)?$/;

function parseDateTime(text) {
  const match = ISO_DATE_TIME.exec(text);
  if (!match) throw new Error('日期格式示例 2026-12-15 18:00:00 或 2026-12-15T10:00:00Z');

  const [, year, month, day, hour = '00', minute = '00', second = '00', fraction = '0', zone] = match;
  const validated = new Date(`${year}-${month}-${day}T${hour}:${minute}:${second}.${fraction.padEnd(3, '0')}Z`);
  if (!Number.isFinite(validated.getTime()) || validated.toISOString().slice(0, 19) !== `${year}-${month}-${day}T${hour}:${minute}:${second}`) {
    throw new Error('请输入有效的日期时间');
  }
  const iso = `${year}-${month}-${day}T${hour}:${minute}:${second}.${fraction.padEnd(3, '0')}${zone || ''}`;
  const date = new Date(iso);
  if (!zone && Number.isFinite(date.getTime()) && (date.getHours() !== Number(hour) || date.getMinutes() !== Number(minute))) {
    throw new Error('本地时区中不存在这个时间，请提供 UTC 偏移');
  }
  return { date, detected: zone ? '日期时间' : '日期时间 · 本地时区' };
}

export function convertTimestamp(input, unit) {
  const text = input.trim();
  if (!text) return null;

  const numeric = TIMESTAMP.test(text);
  const type = unit === 'auto' ? (numeric ? (Math.abs(Number(text)) >= 1e11 ? 'ms' : 's') : 'date') : unit;
  let date;
  let detected;
  if (type === 'date') {
    ({ date, detected } = parseDateTime(text));
  } else {
    if (!numeric) throw new Error('请输入数字时间戳');
    date = new Date(Number(text) * (type === 'ms' ? 1 : 1000));
    detected = type === 'ms' ? '毫秒时间戳' : '秒时间戳';
  }
  if (!Number.isFinite(date.getTime())) throw new Error('时间超出可转换范围');
  return { date, detected };
}
