// Workers draw the frames in no fixed order, so with a clock that runs, a frame would look
// different in every render. It stands still, for all workers at the same time.

/** @internal Called by Rust before any module of the project runs. `now` is in milliseconds. */
export function installClock(now: number): void {
  // What is left is what `Date` itself does, also for classes that extend it.
  const clock = new Proxy(Date, {
    construct: (date, args, newTarget) => Reflect.construct(date, args.length === 0 ? [now] : args, newTarget),
    apply: () => new Date(now).toString(),
  });
  Date.now = () => now;
  Date.prototype.constructor = clock;
  const performance = { now: () => 0, timeOrigin: now };
  for (const [name, value] of Object.entries({ Date: clock, performance })) {
    Object.defineProperty(globalThis, name, { value, writable: true, configurable: true });
  }
}
