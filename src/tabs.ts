export function stepIndex(len: number, current: number, dir: number): number {
  if (len === 0) return -1;
  return (((current + dir) % len) + len) % len;
}

export function activeAfterClose(
  ids: number[],
  closedId: number,
  activeId: number,
): number {
  if (closedId !== activeId) return activeId;
  const idx = ids.indexOf(closedId);
  const remaining = ids.filter((id) => id !== closedId);
  if (remaining.length === 0) return -1;
  return remaining[Math.min(idx, remaining.length - 1)];
}
