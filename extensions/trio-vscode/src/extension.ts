import * as vscode from 'vscode';
import { discoverServer, TrioClient, type PrStatus, type RoomState, type SpendSummary } from './client';

class TrioItem extends vscode.TreeItem {
  constructor(label: string, description?: string, icon?: string) {
    super(label, vscode.TreeItemCollapsibleState.None);
    this.description = description;
    if (icon) {
      this.iconPath = new vscode.ThemeIcon(icon);
    }
  }
}

class TrioTreeProvider implements vscode.TreeDataProvider<TrioItem> {
  private readonly _onDidChange = new vscode.EventEmitter<TrioItem | undefined>();
  readonly onDidChangeTreeData = this._onDidChange.event;

  private items: TrioItem[] = [new TrioItem('Click refresh to connect', undefined, 'plug')];

  setItems(next: TrioItem[]) {
    this.items = next;
    this._onDidChange.fire(undefined);
  }

  getTreeItem(element: TrioItem): vscode.TreeItem {
    return element;
  }

  getChildren(): TrioItem[] {
    return this.items;
  }
}

function activeWorkspaceRoot(): string | undefined {
  return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
}

function getClient(): TrioClient | null {
  const root = activeWorkspaceRoot();
  if (!root) {
    return null;
  }
  const info = discoverServer(root);
  return info ? new TrioClient(info) : null;
}

export function activate(context: vscode.ExtensionContext) {
  const tree = new TrioTreeProvider();
  vscode.window.registerTreeDataProvider('trioRoomView', tree);

  const statusBar = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 50);
  statusBar.command = 'trio.openHarness';
  statusBar.text = '$(comment-discussion) Trio';
  statusBar.tooltip = 'Open Trio Harness analytics';
  statusBar.show();
  context.subscriptions.push(statusBar);

  let lastState: RoomState | null = null;

  const refresh = async () => {
    const client = getClient();
    if (!client) {
      lastState = null;
      statusBar.text = '$(plug) Trio: offline';
      tree.setItems([
        new TrioItem('No running Trio server found', 'run `trio open <room>`', 'warning'),
      ]);
      return;
    }
    try {
      const state = await client.getState();
      lastState = state;
      const spend = await client.getSpend().catch((): SpendSummary | null => null);
      const pr = await client.getPr().catch((): PrStatus | null => null);

      const items: TrioItem[] = [
        new TrioItem(
          state.room,
          state.paused ? 'paused' : `hop ${state.hop}/${state.budget}`,
          state.paused ? 'debug-pause' : 'pulse',
        ),
      ];

      for (const [name, a] of Object.entries(state.agents)) {
        const desc = a.running ? 'running' : a.enabled ? (a.model ?? 'idle') : 'disabled';
        items.push(new TrioItem(`Agent: ${name}`, desc, a.running ? 'sync~spin' : 'hubot'));
      }

      if (spend) {
        const hit = (spend.cache_hit_ratio * 100).toFixed(1);
        statusBar.text = `$(comment-discussion) Trio: $${spend.total_cost_usd.toFixed(2)} · ${hit}% hit`;
        items.push(new TrioItem('Spend', `$${spend.total_cost_usd.toFixed(4)} (${spend.total_runs} runs, ${hit}% cache)`, 'credit-card'));
      } else {
        statusBar.text = `$(comment-discussion) Trio: ${state.room}`;
      }

      if (pr?.open) {
        items.push(
          new TrioItem(
            `PR #${pr.number ?? ''}`,
            `CI ${pr.ci.passed}✓ ${pr.ci.failed}✕ ${pr.ci.pending}…`,
            pr.ci.failed > 0 ? 'error' : 'git-pull-request',
          ),
        );
      }

      for (const hold of state.holds) {
        items.push(new TrioItem(`Hold: ${hold}`, undefined, 'lock'));
      }
      for (const c of state.constraints) {
        items.push(new TrioItem(`Constraint: ${c.item}`, `${c.notes.length} note(s)`, 'shield'));
      }
      tree.setItems(items);
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      statusBar.text = '$(error) Trio: error';
      tree.setItems([new TrioItem('Connection failed', msg, 'error')]);
    }
  };

  context.subscriptions.push(
    vscode.commands.registerCommand('trio.refresh', refresh),
    vscode.commands.registerCommand('trio.openWeb', async () => {
      const client = getClient();
      if (!client) {
        void vscode.window.showWarningMessage('No running Trio server found. Run `trio open <room>`.');
        return;
      }
      await vscode.env.openExternal(vscode.Uri.parse(client.baseUrl));
    }),
    vscode.commands.registerCommand('trio.openHarness', async () => {
      const client = getClient();
      if (!client) {
        void vscode.window.showWarningMessage('No running Trio server found. Run `trio open <room>`.');
        return;
      }
      await vscode.env.openExternal(vscode.Uri.parse(`${client.baseUrl}/#harness`));
    }),
    vscode.commands.registerCommand('trio.say', async () => {
      const client = getClient();
      if (!client) {
        void vscode.window.showWarningMessage('No running Trio server found.');
        return;
      }
      const summary = await vscode.window.showInputBox({
        prompt: 'Message summary to post to Trio room',
        placeHolder: 'e.g. Check auth tests on XF12',
      });
      if (!summary?.trim()) {
        return;
      }
      const state = lastState ?? (await client.getState());
      await client.say(state.token, summary.trim());
      void vscode.window.showInformationMessage('Posted to Trio room.');
      await refresh();
    }),
    vscode.commands.registerCommand('trio.interrupt', async () => {
      const client = getClient();
      if (!client) {
        void vscode.window.showWarningMessage('No running Trio server found.');
        return;
      }
      const state = await client.getState();
      const running = Object.entries(state.agents)
        .filter(([, a]) => a.running)
        .map(([n]) => n);
      if (running.length === 0) {
        void vscode.window.showInformationMessage('No Trio agents are currently running.');
        return;
      }
      const agent = await vscode.window.showQuickPick(running, { placeHolder: 'Select running agent to interrupt' });
      if (!agent) {
        return;
      }
      const steer = await vscode.window.showInputBox({
        prompt: `Optional steering note for ${agent}`,
      });
      await client.interrupt(state.token, agent, steer?.trim() || undefined);
      void vscode.window.showInformationMessage(`Interrupted ${agent}.`);
      await refresh();
    }),
    vscode.commands.registerCommand('trio.resolveContext', async () => {
      const client = getClient();
      if (!client) {
        void vscode.window.showWarningMessage('No running Trio server found.');
        return;
      }
      const query = await vscode.window.showInputBox({
        prompt: 'Query for just-in-time trait context routing',
        placeHolder: 'e.g. security audit gitleaks',
      });
      if (!query?.trim()) {
        return;
      }
      const slice = await client.resolveContext(query.trim(), 4000);
      const summary = slice.included
        .map((i) => (i.block ? `${i.skill}::${i.block}` : `${i.skill} (core)`))
        .join(', ');
      void vscode.window.showInformationMessage(
        `Context: ${slice.est_tokens}/${slice.budget_tokens} tok (saved ${slice.tokens_saved}) — ${summary || 'no matches'}`,
      );
    }),
  );

  void refresh();
}

export function deactivate() {
  // No background timers to clear.
}
