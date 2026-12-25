import { execFileSync } from 'node:child_process';

/** Git in a folder, as nobody in particular. */
export const git = (cwd, ...a) =>
  execFileSync('git', ['-c', 'user.name=T', '-c', 'user.email=t@example.com', ...a], { cwd, encoding: 'utf8', stdio: 'pipe' }).trim();
