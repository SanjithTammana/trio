# Security

## Tell us about a hole
Please do not open an issue for it. Use **Security → Report a vulnerability** on this repository: only the maintainer sees it. Say what you did, what happened, and which version (`Settings → Plugins → Trio`). Fixes go into the next release; installed plugins update from it.

Only the latest release is looked after.

## What Trio keeps apart
| Who | Can | Cannot |
|---|---|---|
| You | everything | |
| An agent | ask, and do what its mode allows | say yes to its own question, speak for another agent, act in another chat |
| A tool server | what the agent you gave it to uses it for | reach Trio itself |
| A web page or another user of the computer | | talk to the service: it listens on this computer only and wants a key that only your account can read |
| A stranger on GitHub | write issues and comments, which are shown as quotes | give an agent work |

An agent runs as you. **Trio's modes ask the agent to ask; they are not a wall around it.** For code you do not trust, use a container or another account.

## What can go wrong with agents, and what is tested
After the OWASP Top 10 for Agentic Applications.

| Risk | What Trio does | Test |
|---|---|---|
| Somebody else's text gives the orders | text from GitHub and other agents is quoted and named; comments of strangers give no work | `tricked`, `github` |
| A tool is misused | reading, asking, editing and everything are separate modes; "always" counts for that exact command in that folder | `modes`, `fences` |
| An agent takes more rights | each has its own key, bound to its chat and seat | `fences`, `break-lines` |
| Bad packages and servers | advisories, licences and sources are checked nightly; actions are pinned; releases carry a proof of where they were built | `safe.yml` |
| Code runs that nobody expected | the whole command is shown before you allow it; hidden letters appear as boxes | `steps.rs`, `nonsense.rs` |
| Poisoned memory | chats are files on your computer that you can read and delete | `break-damage` |
| Agents talk each other into something | who said what is kept and shown; limits on turns and dollars | `limits` |
| One fault brings down the rest | crashes, full disks, floods and nonsense are survived | `durable`, `flood`, `trouble`, `nonsense.rs` |
| You trust too quickly | tests are run by Trio, not claimed by the agent; the finish card says what was not checked | `tests`, `finish` |
| An agent does something on the side | every change is recorded and can be taken back | `undo`, `lost-work` |

## Is this file from here?
```
gh attestation verify trio-panel-<version>.zip --repo SanjithTammana/trio
```
Works for releases from the first one that lists `SHA256SUMS`.
