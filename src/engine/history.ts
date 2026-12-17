/**
 * Proxy-safe deep clone for plain JSON DTOs (safe with Svelte 5 `$state` proxies,
 * which throw `DataCloneError` when passed to `structuredClone`).
 */
export function clonePlain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

/**
 * Framework-agnostic Undo/Redo stack for vector annotation scenes.
 */
export class HistoryStack<T> {
  private past: T[] = [];
  private present: T;
  private future: T[] = [];
  private readonly maxDepth: number;

  constructor(initial: T, maxDepth = 100) {
    this.present = clonePlain(initial);
    this.maxDepth = maxDepth;
  }

  get current(): T {
    return this.present;
  }

  get canUndo(): boolean {
    return this.past.length > 0;
  }

  get canRedo(): boolean {
    return this.future.length > 0;
  }

  push(next: T): T {
    this.past.push(this.present);
    if (this.past.length > this.maxDepth) {
      this.past.shift();
    }
    this.present = clonePlain(next);
    this.future = [];
    return this.present;
  }

  undo(): T {
    const previous = this.past.pop();
    if (previous === undefined) {
      return this.present;
    }
    this.future.push(this.present);
    this.present = previous;
    return this.present;
  }

  redo(): T {
    const next = this.future.pop();
    if (next === undefined) {
      return this.present;
    }
    this.past.push(this.present);
    this.present = next;
    return this.present;
  }
}
