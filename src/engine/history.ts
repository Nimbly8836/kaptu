/**
 * Framework-agnostic Undo/Redo stack for vector annotation scenes.
 */
export class HistoryStack<T> {
  private past: T[] = [];
  private present: T;
  private future: T[] = [];
  private readonly maxDepth: number;

  constructor(initial: T, maxDepth = 100) {
    this.present = structuredClone(initial);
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
    this.present = structuredClone(next);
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
