// Applies what the PC sends instead of a whole answer: the difference with the one the page holds
// (`honeypot-api/src/patch.rs` writes it and says its form). What did not change stays the same
// object, so that React draws only the rest.

type Fields = Record<string, unknown>;

/** The patch was made for something else than what the page holds: it has to be read again whole. */
export class WrongBase extends Error {}

const isFields = (value: unknown): value is Fields => typeof value === 'object' && value !== null && !Array.isArray(value);

function place(value: unknown): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < 0) throw new WrongBase('place');
  return value;
}

export function applyPatch(old: unknown, patch: unknown): unknown {
  if (!isFields(patch)) throw new WrongBase('patch');
  if ('v' in patch) return patch.v;
  if (Array.isArray(patch.s)) return text(old, patch.s);
  if (Array.isArray(patch.a)) return list(old, patch.a);
  if (!isFields(old) || !isFields(patch.o)) throw new WrongBase('object');
  const next: Fields = { ...old };
  for (const key of Array.isArray(patch.x) ? (patch.x as string[]) : []) {
    if (!Object.hasOwn(next, key)) throw new WrongBase(key);
    delete next[key];
  }
  for (const [key, change] of Object.entries(patch.o)) {
    if (!Object.hasOwn(next, key) && !(isFields(change) && 'v' in change)) throw new WrongBase(key);
    next[key] = applyPatch(next[key], change);
  }
  return next;
}

function text(old: unknown, [start, end, middle]: unknown[]): string {
  const [from, kept] = [place(start), place(end)];
  if (typeof old !== 'string' || typeof middle !== 'string' || from + kept > old.length) throw new WrongBase('text');
  return old.slice(0, from) + middle + old.slice(old.length - kept);
}

function list(old: unknown, steps: unknown[]): unknown[] {
  if (!Array.isArray(old)) throw new WrongBase('list');
  const next: unknown[] = [];
  for (const step of steps) {
    if (!Array.isArray(step)) {
      if (!isFields(step) || !('v' in step)) throw new WrongBase('step');
      next.push(step.v);
      continue;
    }
    const from = place(step[0]);
    const until = typeof step[1] === 'number' ? from + place(step[1]) : from + 1;
    if (until > old.length) throw new WrongBase('items');
    if (typeof step[1] === 'number') next.push(...old.slice(from, until));
    else next.push(applyPatch(old[from], step[1]));
  }
  return next;
}
