// A value that React components can watch.

import { useSyncExternalStore } from "react";

export class Signal<T> {
  private listeners = new Set<() => void>();
  private current: T;

  constructor(first: T) {
    this.current = first;
  }

  get value(): T {
    return this.current;
  }

  set value(next: T) {
    if (Object.is(next, this.current)) return;
    this.current = next;
    for (const listener of [...this.listeners]) listener();
  }

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  /** Reads the value in a component, and draws the component again when it changes. */
  use(): T {
    return useSyncExternalStore(this.subscribe, () => this.current);
  }
}
