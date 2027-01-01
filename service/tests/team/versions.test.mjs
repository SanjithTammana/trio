// Two IDEs can have two versions of Trio. The newer service stays for both, nobody works on in an old one, and they never take turns.
import { spawnSync } from 'node:child_process';
import { connect } from './lib/connection.mjs';
import { EXE, FAKE, check, fails, folder, sleep, stop, test, wait } from './lib/world.mjs';

/** What an IDE with this version does first. */
const ensure = (as) => JSON.parse(spawnSync(EXE, ['team', 'ensure'], { encoding: 'utf8', env: { ...process.env, TRIO_AS: as } }).stdout);
/** An IDE: it connects, and again whenever it loses the service. */
class Ide {
  constructor(as) {
    Object.assign(this, { as, times: 0, open: true });
    this.follow();
  }
  async follow() {
    while (this.open) {
      this.at = ensure(this.as);
      this.times++;
      this.line = connect(this.at);
      while (this.open && !(await fails(this.line.op('list')))) await sleep(150);
      await sleep(100);
    }
  }
  on = (version) => wait(async () => this.at?.version === version && !(await fails(this.line.op('list'))), 20_000);
  close() {
    this.open = false;
    this.line.end();
  }
}

await test(async () => {
  await stop();
  const old = new Ide('0.5.3');
  check('the first one starts its own', await old.on('0.5.3'));
  const chat = await old.line.op('new', { cwd: folder('p'), agent: FAKE, mode: 'auto' });
  await old.line.op('say', { chat, text: 'SLOW' });
  await wait(async () => (await old.line.op('get', { chat })).working.length);

  const now = new Ide('0.5.12');
  check('a newer one does not cut off who works', await now.on('0.5.3'), now.at);
  await old.line.op('stop', { chat });
  check('then it takes over by itself', await now.on('0.5.12'), now.at);
  check('for the older one too', await old.on('0.5.12'), old.at);
  check('the chat came along', (await old.line.op('get', { chat })).chat.says[0].text === 'SLOW');

  const same = new Ide('0.5.12');
  await same.on('0.5.12');
  const before = [old.times, now.times, same.times];
  await sleep(3000);
  check('and there it stays', `${[old.times, now.times, same.times]}` === `${before}` && before.every((n) => n <= 4), before);

  // Trio 0.5.3 and before ask without saying who they are.
  check('one that does not say its version ends nobody else', (await fails(old.line.op('quit')))?.includes('Another window'));
  now.close();
  same.close();
  check('the last window may have its own again', await wait(async () => !(await fails(old.line.op('quit')))));
  old.close();
  await sleep(300);
  connect(ensure('0.5.12')).op('quit', { for: '999.0.0' });
});
