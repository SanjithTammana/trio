// Agents that are silent, crash, flood or answer nonsense.
import { settled } from './lib/chat.mjs';
import { BAD, check, folder, get, op, sleep, test } from './lib/world.mjs';

await test(async () => {
  await Promise.all(
    ['silent', 'exits', 'garbage', 'flood', 'halfway', 'twice', 'wrongshape', 'nooptions', 'nosession', 'stderr', 'huge'].map(
      async (how) => {
        const chat = await op('new', { cwd: folder('m/' + how), agent: `${BAD} ${how}`, mode: 'auto' });
        await op('say', { chat, text: 'go' });
        if (how === 'silent' || how === 'nooptions') {
          await sleep(1500);
          await op('stop', { chat });
        }
        const g = await settled(chat, 90000);
        check(
          `an agent that is ${how}`,
          g && JSON.stringify(g).length < 4e6,
          g ? JSON.stringify(g).length : (await get(chat)).lines.slice(-3),
        );
      },
    ),
  );
});
