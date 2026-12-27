// Who keeps something in memory: the shortest chain from what the program always has to each object of some classes.
// Reads a memory picture of the JVM (.hprof): node tools/attack/holds.mjs <file> <class> [class…]
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';

const SIZE = { 2: 8, 4: 1, 5: 2, 6: 4, 7: 8, 8: 1, 9: 2, 10: 4, 11: 8 };
const OBJECT = 2;
/**
 * Links that do not count: what is only weakly held can go, and Java's menus remember the last menu and where the keyboard was,
 * once for the whole program. Null: all of its links.
 */
const LETS_GO = {
  'java.lang.ref.Reference': ['referent'],
  'javax.swing.plaf.basic.BasicPopupMenuUI$MenuKeyboardHelper': null,
};

/** The file in pieces: it can be larger than one buffer may be. Everything here is asked for by its place in the file. */
function reader(file) {
  const f = fs.openSync(file);
  const PIECE = 1 << 26;
  const OVER = 1 << 16;
  const kept = new Map();
  const at = (p) => {
    const n = Math.floor(p / PIECE);
    let b = kept.get(n);
    if (!b) {
      b = Buffer.alloc(PIECE + OVER);
      b = b.subarray(0, fs.readSync(f, b, 0, b.length, n * PIECE));
      if (kept.size > 40) kept.clear();
      kept.set(n, b);
    }
    return [b, p - n * PIECE];
  };
  return {
    end: fs.fstatSync(f).size,
    u1: (p) => ((b, o) => b[o])(...at(p)),
    u2: (p) => ((b, o) => b.readUInt16BE(o))(...at(p)),
    u4: (p) => ((b, o) => b.readUInt32BE(o))(...at(p)),
    id: (p) => ((b, o) => b.readUInt32BE(o) * 2 ** 32 + b.readUInt32BE(o + 4))(...at(p)),
    text: (p, n) => ((b, o) => b.toString('utf8', o, o + n))(...at(p)),
  };
}

export function holds(file, names) {
  const r = reader(file);
  let p = 0;
  while (r.u1(p)) p++;
  if (r.u4(p + 1) !== 8) throw new Error('only of a 64 bit program');
  p += 13;
  const [words, classNames, classes, roots] = [new Map(), new Map(), new Map(), []];
  let [ids, places, n] = [new Float64Array(1 << 22), new Float64Array(1 << 22), 0];
  const found = (id, place) => {
    if (n === ids.length) [ids, places] = [ids, places].map((a) => ((b) => (b.set(a), b))(new Float64Array(n * 2)));
    ids[n] = id;
    places[n++] = place;
  };
  const oneClass = (p) => {
    const c = { up: r.id(p + 12), fields: [], own: [] };
    classes.set(r.id(p), c);
    let q = p + 8 + 4 + 8 * 6 + 4;
    for (let i = r.u2(q), _ = (q += 2); i > 0; i--) q += 3 + SIZE[r.u1(q + 2)];
    for (let i = r.u2(q), _ = (q += 2); i > 0; i--) {
      const t = r.u1(q + 8);
      if (t === OBJECT) c.own.push([r.id(q), r.id(q + 9)]);
      q += 9 + SIZE[t];
    }
    for (let i = r.u2(q), _ = (q += 2); i > 0; i--, q += 9) c.fields.push([r.id(q), r.u1(q + 8)]);
    return q;
  };
  /** What follows the id of each kind of root. */
  const ROOT = { 0xff: 0, 0x01: 8, 0x02: 8, 0x03: 8, 0x04: 4, 0x05: 0, 0x06: 4, 0x07: 0, 0x08: 8 };
  const part = (p, end) => {
    while (p < end) {
      const kind = r.u1(p);
      const id = r.id(p + 1);
      if (kind in ROOT) {
        roots.push(id);
        p += 9 + ROOT[kind];
        continue;
      }
      found(id, p);
      if (kind === 0x20) p = oneClass(p + 1);
      else if (kind === 0x21) p += 25 + r.u4(p + 21);
      else if (kind === 0x22) p += 25 + r.u4(p + 13) * 8;
      else if (kind === 0x23) p += 18 + r.u4(p + 13) * SIZE[r.u1(p + 17)];
      else throw new Error(`unknown part ${kind} at ${p}`);
    }
  };
  while (p < r.end) {
    const [kind, size] = [r.u1(p), r.u4(p + 5)];
    p += 9;
    if (kind === 1) words.set(r.id(p), r.text(p + 8, Math.min(size - 8, 500)));
    else if (kind === 2) classNames.set(r.id(p + 4), r.id(p + 16));
    else if (kind === 0x0c || kind === 0x1c) part(p, p + size);
    p += size;
  }
  const order = Float64Array.from(ids.subarray(0, n)).sort();
  const place = new Float64Array(n);
  const find = (id) => {
    let [a, b] = [0, n - 1];
    while (a <= b) {
      const m = (a + b) >> 1;
      if (order[m] === id) return m;
      if (order[m] < id) a = m + 1;
      else b = m - 1;
    }
    return -1;
  };
  for (let i = 0; i < n; i++) place[find(ids[i])] = places[i];
  const called = (c) => (words.get(classNames.get(c)) ?? '?').replaceAll('/', '.');
  const lets = new Map([...classes.keys()].filter((c) => called(c) in LETS_GO).map((c) => [c, LETS_GO[called(c)]]));

  /** Every object one points to, and through what. */
  const each = (i, f) => {
    const p = place[i];
    const kind = r.u1(p);
    if (kind === 0x22) {
      for (let k = 0, many = r.u4(p + 13); k < many; k++) f(r.id(p + 25 + 8 * k), k);
    } else if (kind === 0x20) {
      const c = classes.get(order[i]);
      for (const [name, v] of c.own) f(v, name);
      if (c.up) f(c.up, 0);
    } else if (kind === 0x21) {
      let q = p + 25;
      f(r.id(p + 13), 0);
      for (let c = r.id(p + 13); c; c = classes.get(c).up)
        for (const [name, t] of classes.get(c).fields) {
          if (t === OBJECT && !(lets.has(c) && (lets.get(c)?.includes(words.get(name)) ?? true))) f(r.id(q), name);
          q += SIZE[t];
        }
    }
  };
  const from = new Int32Array(n).fill(-2);
  const queue = new Int32Array(n);
  let [head, tail] = [0, 0];
  const reach = (id, by) => {
    const i = id ? find(id) : -1;
    if (i < 0 || from[i] !== -2) return;
    from[i] = by;
    queue[tail++] = i;
  };
  for (const id of roots) reach(id, -1);
  while (head < tail) {
    const i = queue[head++];
    each(i, (id) => reach(id, i));
  }

  const kindOf = (i) => {
    const k = r.u1(place[i]);
    if (k === 0x20) return 'class ' + called(order[i]);
    return k === 0x21 ? called(r.id(place[i] + 13)) : k === 0x22 ? called(r.id(place[i] + 17)) : 'numbers';
  };
  const through = (a, b) => {
    let by = '';
    each(a, (id, name) => {
      if (!by && id === order[b]) by = r.u1(place[a]) === 0x22 ? `[${name}]` : '.' + (words.get(name) ?? 'class');
    });
    return by;
  };
  const out = [];
  for (let i = 0; i < n; i++) {
    if (from[i] === -2 || r.u1(place[i]) !== 0x21 || !names.includes(called(r.id(place[i] + 13)))) continue;
    const chain = [kindOf(i)];
    for (let k = i; from[k] >= 0; k = from[k]) chain.unshift(kindOf(from[k]) + through(from[k], k));
    out.push(chain);
  }
  return out;
}

if (import.meta.url === pathToFileURL(process.argv[1]).href)
  for (const c of holds(process.argv[2], process.argv.slice(3))) console.log(c.join('\n  ') + '\n');
