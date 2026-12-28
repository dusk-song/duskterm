// List 详情已完整读取，移动只需交换两个相邻索引，重复值仍保留各自的位置。
export function swapRedisListEntries(detail, row, neighbor) {
  const entries = detail.entries.slice();
  entries[row.index] = { ...neighbor, index: row.index };
  entries[neighbor.index] = { ...row, index: neighbor.index };
  return { ...detail, entries };
}
