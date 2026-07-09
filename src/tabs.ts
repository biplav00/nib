//! Pure tab-navigation logic (unit-tested). No DOM, no Solid — just the index math so
//! the component stays thin.

/** Wrap-around index step. Returns -1 for an empty list. */
export function stepIndex(len: number, current: number, dir: number): number {
  if (len === 0) return -1;
  return (((current + dir) % len) + len) % len;
}

/**
 * Which tab id should be active after `closedId` is removed. If the closed tab wasn't
 * active, the active id is unchanged. Otherwise pick the right-hand neighbour, falling
 * back to the left. Returns -1 when nothing remains.
 */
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
