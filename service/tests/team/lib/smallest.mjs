// A failure after thirty random steps says little; the two of them that matter say it all.

/** The fewest of `steps` with which `fails` still gives something, found by leaving out halves, quarters and so on. Until `end`. */
export async function smallest(steps, fails, end) {
  let why = null;
  for (let n = 2; steps.length > 1 && Date.now() < end;) {
    const size = Math.ceil(steps.length / n);
    let less = null;
    for (let at = 0; at < steps.length && !less && Date.now() < end; at += size) {
      const rest = [...steps.slice(0, at), ...steps.slice(at + size)];
      const w = rest.length ? await fails(rest) : null;
      if (w) [less, why] = [rest, w];
    }
    if (less) [steps, n] = [less, Math.max(2, n - 1)];
    else if (size === 1) break;
    else n = Math.min(steps.length, n * 2);
  }
  return { steps, why };
}
