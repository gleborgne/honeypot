// What the page remembers of a request between its screens: the code that was shown first, and
// whether an answer left without any news of it.

/** By request: the revision of the code the person was shown, which an approval is about. */
const shown = new Map<string, string>();
/** Requests an answer was sent to, with no answer back from the PC. */
const lost = new Set<string>();

/** Remembers `seen` if nothing was shown yet; says whether the code changed since what was. */
export function codeChanged(request: string, seen: string | null): boolean {
  if (seen === null) return false;
  const first = shown.get(request);
  if (first === undefined) shown.set(request, seen);
  return first !== undefined && first !== seen;
}

/** The person opened the changes: this is now what they were shown. */
export function showCode(request: string, seen: string | null): void {
  if (seen !== null) shown.set(request, seen);
}

export function answerLost(request: string): void {
  lost.add(request);
}

export function mayHaveAnswered(request: string): boolean {
  return lost.has(request);
}

export function forgetRequests(): void {
  shown.clear();
  lost.clear();
}
