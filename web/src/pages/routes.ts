export type NavView = 'chat' | 'map' | 'files' | 'tools' | 'metrics' | 'hygiene' | 'settings';
export type AppView = NavView | 'setup' | 'home';

export interface PageRoute {
  id: NavView;
  hash: string;
  label: string;
  shortcut: string;
  /** Trio's geometric shape motif reused cleanly as sidebar nav markers. */
  glyph: string;
}

export const PAGE_ROUTES: readonly PageRoute[] = [
  { id: 'chat', hash: '#chat', label: 'Chat', shortcut: 'c', glyph: '■' },
  { id: 'map', hash: '#map', label: 'Map', shortcut: 'g', glyph: '◆' },
  { id: 'files', hash: '#files', label: 'Files & IDE', shortcut: 'f', glyph: '▤' },
  { id: 'tools', hash: '#tools', label: 'Tools & MCP', shortcut: 't', glyph: '▲' },
  { id: 'metrics', hash: '#metrics', label: 'Metrics & OTLP', shortcut: 'm', glyph: '●' },
  { id: 'hygiene', hash: '#hygiene', label: 'Hygiene & Map', shortcut: 'h', glyph: '◈' },
  { id: 'settings', hash: '#settings', label: 'Settings', shortcut: 's', glyph: '○' },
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
