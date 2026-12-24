// What the page remembers of a request between its screens: the code that was shown first, and
// whether an answer left without any news of it.

/** By request: the revision of the code the person was shown, which an approval is about. */
const shown = new Map<string, string>();
/** Requests whose changes were on screen without a revision: nothing tells which code that was. */
const blind = new Set<string>();
/** Requests an answer was sent to, with no news of what became of it. */
const lost = new Set<string>();

/** Remembers `seen` if nothing was shown yet; says whether the code changed since what was. */
export function codeChanged(request: string, seen: string | null): boolean {
  if (seen === null) return false;
  if (blind.has(request)) return true;
  const first = shown.get(request);
  if (first === undefined) shown.set(request, seen);
  return first !== undefined && first !== seen;
}

/** The person opened the changes: this is now what they were shown. */
export function showCode(request: string, seen: string | null): void {
  if (seen === null) {
    blind.add(request);
    return;
  }
  blind.delete(request);
  shown.set(request, seen);
}

export function answerLost(request: string): void {
  lost.add(request);
}

export function mayHaveAnswered(request: string): boolean {
  return lost.has(request);
}

export function forgetRequests(): void {
  shown.clear();
  blind.clear();
  lost.clear();
}
