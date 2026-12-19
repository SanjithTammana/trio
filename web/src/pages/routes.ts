export type NavView = 'chat' | 'map' | 'files' | 'tools' | 'metrics' | 'hygiene' | 'settings';
export type AppView = NavView | 'setup' | 'home';

export interface PageRoute {
  id: NavView;
  hash: string;
  label: string;
  shortcut: string;
}

export const PAGE_ROUTES: readonly PageRoute[] = [
  { id: 'chat', hash: '#chat', label: 'Chat', shortcut: 'c' },
  { id: 'map', hash: '#map', label: 'Map', shortcut: 'g' },
  { id: 'files', hash: '#files', label: 'Files & IDE', shortcut: 'f' },
  { id: 'tools', hash: '#tools', label: 'Tools & MCP', shortcut: 't' },
  { id: 'metrics', hash: '#metrics', label: 'Metrics & OTLP', shortcut: 'm' },
  { id: 'hygiene', hash: '#hygiene', label: 'Hygiene & Map', shortcut: 'h' },
  { id: 'settings', hash: '#settings', label: 'Settings', shortcut: 's' },
];

export const parseHash = (hash = typeof location !== 'undefined' ? location.hash : ''): AppView => {
  switch (hash) {
    case '#map': return 'map';
    case '#files': return 'files';
    case '#tools': return 'tools';
    case '#metrics': return 'metrics';
    case '#hygiene':
    case '#harness': return 'hygiene';
    case '#settings': return 'settings';
    case '#setup': return 'setup';
    case '#home': return 'home';
    default: return 'chat';
  }
};

export const viewLabel = (id: NavView): string =>
  PAGE_ROUTES.find((r) => r.id === id)?.label ?? id;
