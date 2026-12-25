// What the IDE itself wrote down about Trio.
import fs from 'node:fs';

/** Two lists of [what, how often]: Trio's faults, and those of the IDE that happened under something of Trio's. */
export function faults(file) {
  const log = fs.existsSync(file) ? fs.readFileSync(file, 'utf8').split(/\r?\n/) : [];
  const seen = new Map(),
    aside = new Map();
  for (let i = 0; i < log.length; i++)
    if (/ (SEVERE|ERROR) - /.test(log[i])) {
      let j = i + 1;
      while (j < log.length && !/^\d{4}-\d\d-\d\d /.test(log[j])) j++;
      const all = log.slice(i, j);
      const queue = all.findIndex((l) => /IdeEventQueue|FlushQueue|EventDispatchThread/.test(l));
      const top = queue < 0 ? all : all.slice(0, queue);
      // The IDE blames whoever opened a dialog or a tab under which something else went wrong. Trio's own part is what stands above the event.
      // Shown to happen without anything of Trio in the window: attack.mjs --plain --cards.
      const known = /Balloon is already disposed/.test(log[i]);
      if (known || (all.some((l) => /trio\.(panel|check)/.test(l)) && !top.some((l) => /trio\.panel/.test(l)))) {
        const k =
          (all.find((l) => /^\S*(Exception|Error|Throwable)/.test(l)) ?? all[0]).slice(0, 150) +
          ' at ' +
          (top.find((l) => /^\s+at .*(intellij|java\.awt)/.test(l)) ?? '').trim();
        aside.set(k, (aside.get(k) ?? 0) + 1);
      } else if (top.some((l) => /trio\.panel/.test(l))) {
        const k = [
          log[i].replace(/^.*?(SEVERE|ERROR) - /, '').slice(0, 260),
          ...all
            .filter((l) => /^\S*(Exception|Error|Throwable)|trio\.panel/.test(l))
            .slice(0, 5)
            .map((l) => l.trim().slice(0, 200)),
        ].join('\n      ');
        seen.set(k, (seen.get(k) ?? 0) + 1);
      }
      i = j - 1;
    }
  return { ours: [...seen], theirs: [...aside] };
}
