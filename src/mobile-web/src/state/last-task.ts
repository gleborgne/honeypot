// The task read last on this phone: the one a new point is most likely about.

let last: string | null = null;

export const lastTask = (): string | null => last;

export function readTask(id: string | null): void {
  last = id;
}
