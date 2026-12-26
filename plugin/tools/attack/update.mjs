// The version before, used as one would, and then this one put over it as the IDE does: is everything still there?
import fs from 'node:fs';
import { unpack } from './box.mjs';

const part = (said, word) => new RegExp(`^${word}[^\\n]* -> ([\\s\\S]*?)(?=^\\w[^\\n]* -> |$(?![\\s\\S]))`, 'm').exec(said)?.[1].trim();

export async function before(drive, check) {
  const said = await drive(
    [
      'size 1400 860',
      'show Trio Chats',
      'wait 9000',
      // The IDE puts its windows back a while after it starts.
      'show Trio Chats',
      'wait 1500',
      'new own:Alpha',
      'wait 2500',
      'mode all auto',
      'say WRITE a.txt one',
      'wait 7000',
      'rename Kept name',
      'sub Builder',
      'wait 1500',
      'say @builder WRITE b.txt two',
      'wait 7000',
      'mode builder read',
      'limit 33',
      'view tree',
      'layout chat',
      'wait 2500',
      'said',
      'states',
    ],
    120000,
  );
  check('the version before works', said && !said.includes('FAILED') && part(said, 'said')?.includes('Wrote b.txt'), said);
  return said;
}

/** Takes the plugin away and puts the new one there. The settings and the chats stay. */
export function put(at, zip) {
  fs.rmSync(at('plugins'), { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  fs.mkdirSync(at('plugins'));
  unpack(zip, at('plugins'));
}

export async function after(drive, check, old) {
  const said = await drive(
    [
      'size 1400 860',
      'show Trio Chats',
      'wait 9000',
      'show Trio Chats',
      'wait 1500',
      'lines',
      'chat Kept name',
      'wait 3000',
      'said',
      'states',
      'saved',
    ],
    60000,
  );
  check('the new version starts and opens the chat', said && !said.includes('FAILED'), said);
  if (!said) return;
  const [was, now] = [old, said].map((s) => part(s, 'said'));
  check('every message is there', now && now === was, [was, now]);
  check('the team is there', /Builder/.test(part(said, 'states')) && /Kept name/.test(part(said, 'lines')), said);
  check(
    'the view you chose is there',
    /tree=true/.test(part(said, 'saved')) && /layout=chat/.test(part(said, 'saved')),
    part(said, 'saved'),
  );
  const more = await drive(['say @lead WRITE c.txt three', 'wait 9000', 'said', 'changes'], 60000);
  check('and it goes on', part(more, 'said').includes('Wrote c.txt'), more);
}
