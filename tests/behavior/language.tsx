// @test expect:PASS
// The JavaScript semantics apps rely on. Failures show up as text on screen.
import React, { useState } from 'react';
import { ScrollView, Text } from 'react-native';
import { clampTo, label, Shape } from './lib/helpers';

type Item = { id: number; name: string; tags: string[]; note?: string };
interface Point { x: number; y: number }

const results: string[] = [];
function eq(name: string, actual: string, expected: string) {
  if (actual !== expected) results.push(`${name}: got ${actual}, want ${expected}`);
}
const num = (name: string, actual: number, expected: number) => eq(name, String(actual), String(expected));
const yes = (name: string, actual: boolean) => eq(name, String(actual), 'true');

function area(s: Shape): number {
  switch (s.kind) {
    case 'circle':
      return Math.round(Math.PI * s.r * s.r);
    case 'rect':
      return s.w * s.h;
  }
}

function fib(n: number): number {
  return n < 2 ? n : fib(n - 1) + fib(n - 2);
}

function run() {
  // Numbers print as in JavaScript.
  eq('int', `${3}`, '3');
  eq('float', `${0.1 + 0.2}`, '0.30000000000000004');
  eq('big', `${1e21}`, '1e+21');
  eq('small', `${0.0000001}`, '1e-7');
  eq('negzero', `${-0}`, '0');
  eq('nan', `${0 / 0}`, 'NaN');
  eq('inf', `${-1 / 0}`, '-Infinity');
  eq('fixed', (2.5).toFixed(0) + ' ' + (1.005).toFixed(2) + ' ' + (3).toFixed(2), '3 1.00 3.00');
  eq('fixed ties', `${(-2.5).toFixed(0)} ${(0.125).toFixed(2)} ${(1.45).toFixed(1)} ${(8.5).toFixed(0)}`, '-3 0.13 1.4 9');
  num('mod', -7 % 3, -1);
  num('pow', 2 ** 10, 1024);
  num('bits', (5 & 3) | 8, 9);
  num('shift', -1 >>> 28, 15);
  num('wrap', (4294967296 + 5) | 0, 5);
  num('round', Math.round(-2.5), -2);
  num('minmax', Math.max(1, 5, 3) - Math.min(4, 2), 3);
  num('parse', parseInt('42px', 10) + parseFloat('1.5e1x'), 57);

  // Strings index by UTF-16 unit.
  const s = 'héllo wörld';
  num('length', s.length, 11);
  num('emoji', '😀'.length, 2);
  eq('slice', s.slice(-5), 'wörld');
  num('index', s.indexOf('w'), 6);
  eq('char', s[1], 'é');
  eq('split', 'a,b,c'.split(',').join('-'), 'a-b-c');
  eq('replace', 'aXbX'.replace('X', '.') + 'aXbX'.replaceAll('X', '.'), 'a.bXa.b.');
  eq('pad', '7'.padStart(3, '0'), '007');
  eq('trim', '  x '.trim() + 'ab'.toUpperCase(), 'xAB');
  yes('compare', 'a' < 'b');

  // Arrays are references; methods copy where JavaScript copies.
  const a = [3, 1, 2];
  const b = a;
  b.push(4);
  num('alias', a.length, 4);
  eq('sort', [...a].sort((x, y) => x - y).join(), '1,2,3,4');
  eq('unsorted', a.join(), '3,1,2,4');
  num('chain', a.filter(x => x > 1).map(x => x * 2).reduce((x, y) => x + y, 0), 18);
  num('find', a.find(x => x > 3) ?? -1, 4);
  num('missing', a.find(x => x > 9) ?? -1, -1);
  yes('some', a.some(x => x === 2) && !a.every(x => x === 2));
  num('spread', [0, ...a, 9].length, 6);
  num('at', a.at(-1) ?? 0, 4);
  yes('identity', a === b);

  // Objects.
  const item: Item = { id: 1, name: 'one', tags: ['x'] };
  const copy = { ...item, name: 'two' };
  copy.tags.push('y');
  eq('spread object', `${item.name} ${copy.name} ${item.tags.length}`, 'one two 2');
  eq('optional', item.note ?? 'none', 'none');
  num('chain optional', item.note?.length ?? -1, -1);
  const { id, name: renamed } = copy;
  eq('destructure', `${id}${renamed}`, '1two');
  const p: Point = { x: 1, y: 2 };
  p.x += 5;
  p.y++;
  num('mutate', p.x * p.y, 18);

  // Closures capture variables, not values.
  let count = 0;
  const bump = () => {
    count += 1;
    return count;
  };
  bump();
  bump();
  num('closure', count, 2);
  const fns = [1, 2, 3].map(n => () => n * 10);
  eq('per-iteration', fns.map(f => f()).join(), '10,20,30');

  // Operands and arguments are evaluated left to right.
  let order = '';
  const mark = (c: string) => {
    order += c;
    return c;
  };
  const both = (x: string, y: string) => x + y;
  eq('order', both(mark('a'), mark('b')) + mark('c') + `${mark('d')}${mark('e')}` + order, 'abcdeabcde');
  const point: Point = { y: bump(), x: bump() };
  num('field order', point.y * 10 + point.x, 34);

  // Control flow.
  let total = 0;
  for (let i = 0; i < 10; i++) {
    if (i === 3) continue;
    if (i === 6) break;
    total += i;
  }
  for (const t of ['a', 'bb']) total += t.length;
  while (total > 14) total--;
  num('loops', total, 14);
  num('recursion', fib(15), 610);
  eq('truthy', s.slice(0, 0) || 'fallback', 'fallback');
  num('nullish', (a.find(x => x > 9) ?? 0), 0);
  num('logical', 0 || 5, 5);

  // Discriminated unions and imports.
  num('union', area({ kind: 'circle', r: 2 }) + area({ kind: 'rect', w: 2, h: 3 }), 19);
  eq('import', label(clampTo(12, 0, 10)), '#10');
}

export default function App() {
  useState(() => {
    run();
    return 0;
  });
  return (
    <ScrollView>
      <Text>{results.length === 0 ? 'PASS' : results.join('\n')}</Text>
    </ScrollView>
  );
}
