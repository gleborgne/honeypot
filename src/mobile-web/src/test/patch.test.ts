import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, it } from 'vitest';
import { applyPatch, WrongBase } from '../api/patch';

interface Case { what: string; old: unknown; new: unknown; patch: unknown }
// Written by the tests of the PC: both sides agree on the same cases.
const cases = JSON.parse(readFileSync(resolve(process.cwd(), '../crates/honeypot-api/patch-cases.json'), 'utf8')) as Case[];

it.each(cases.filter((one) => one.patch !== null))('$what', ({ old, new: next, patch }) => {
  const before = structuredClone(old);
  expect(applyPatch(old, patch)).toEqual(next);
  expect(old).toEqual(before);
});

it('keeps what did not change as the same object', () => {
  const old = { blocks: [{ id: '1' }, { id: '2' }], head: { title: 'a' } };
  const next = applyPatch(old, { o: { blocks: { a: [[0, 2], { v: { id: '3' } }] } } }) as typeof old;
  expect(next.blocks).toHaveLength(3);
  expect(next.blocks[0]).toBe(old.blocks[0]);
  expect(next.head).toBe(old.head);
});

it('refuses a patch made for something else', () => {
  for (const [old, patch] of [
    ['ab', { s: [3, 0, 'x'] }],
    ['ab', { s: [1, 2, 'x'] }],
    [[1], { a: [[0, 2]] }],
    [[1], { a: [[4, { v: 1 }]] }],
    [{}, { o: { a: { s: [0, 0, ''] } } }],
    [{}, { o: {}, x: ['a'] }],
    [1, { s: [0, 0, ''] }],
    [1, null],
  ]) expect(() => applyPatch(old, patch)).toThrow(WrongBase);
});
