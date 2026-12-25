// Writes updatePlugins.xml, the list a JetBrains IDE reads to find a newer Trio.
//   node tools/update-list.mjs <version> <address of the zip> <output file>
import fs from 'node:fs';

const [version, zip, out] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? '') || !/^https?:\/\/\S+\.zip$/.test(zip ?? '') || !out) {
  console.error('usage: node tools/update-list.mjs <version> <address of the zip> <output file>');
  process.exit(2);
}
const read = (f) => fs.readFileSync(new URL(`../plugin/${f}`, import.meta.url), 'utf8');
const xml = read('src/main/resources/META-INF/plugin.xml');
const part = (tag) =>
  xml.match(new RegExp(`<${tag}>[\\s\\S]*?</${tag}>`))?.[0] ??
  (() => {
    throw new Error(`plugin.xml has no ${tag}`);
  })();
const since = read('build.gradle.kts').match(/sinceBuild\s*=\s*"([\d.]+)"/)?.[1];
if (!since) throw new Error('build.gradle.kts has no sinceBuild');
const id = part('id').replace(/<\/?id>/g, '');
fs.writeFileSync(
  out,
  `<?xml version="1.0" encoding="UTF-8"?>
<plugins>
  <plugin id="${id}" url="${zip}" version="${version}">
    <idea-version since-build="${since}"/>
    ${['name', 'vendor', 'description', 'change-notes'].map(part).join('\n    ')}
  </plugin>
</plugins>
`,
);
