export function swapRedisListEntries(detail, row, neighbor) {
  const { index: source } = row;
  const { index: destination } = neighbor;
  let hasDestination = false;
  const entries = detail.entries.map(entry => {
    if (entry.index === source) return { ...neighbor, index: source };
    if (entry.index === destination) {
      hasDestination = true;
      return { ...row, index: destination };
    }
    return entry;
  });
  let { nextCursor } = detail;
  if (!hasDestination) {
    entries.push({ ...row, index: destination });
    entries.sort((left, right) => left.index - right.index);
    if (nextCursor !== '0' && Number(nextCursor) === destination) {
      nextCursor = destination + 1 < detail.size ? String(destination + 1) : '0';
    }
  }
  return { ...detail, entries, nextCursor };
}
