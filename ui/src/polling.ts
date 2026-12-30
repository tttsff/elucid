/** How often a running session, its actions and the index are looked at. */
const BUSY_MS = 500
/** The same while nobody can see the result. */
const UNSEEN_MS = 3_000

/** The time to the next look. */
export function pollDelay(isOutOfSight: boolean): number {
  return isOutOfSight || document.hidden ? UNSEEN_MS : BUSY_MS
}

/**
 * A state update that keeps the old value when the new one says the same. What
 * is polled arrives as a new object every time; without this the whole workspace
 * is drawn again twice a second while nothing happens.
 */
export function unlessSame<T>(next: T): (current: T) => T {
  return (current) =>
    current === next || JSON.stringify(current) === JSON.stringify(next) ? current : next
}
