// A task made to be started at once: its page opens on who can do it, one time.

let task: string | null = null;

export function startNext(id: string | null): void {
  task = id;
}

export function isToStart(id: string): boolean {
  return task === id;
}
