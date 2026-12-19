import { useEffect, useMemo, useState } from 'react';

type FolderNode = {
  kind: 'folder';
  name: string;
  path: string;
  children: TreeNode[];
};

type FileNode = {
  kind: 'file';
  name: string;
  path: string;
};

type TreeNode = FolderNode | FileNode;

function buildTree(paths: string[]): TreeNode[] {
  const root: FolderNode = { kind: 'folder', name: '', path: '', children: [] };
  const folderMap = new Map<string, FolderNode>([['', root]]);

  for (const rel of paths) {
    const parts = rel.split('/').filter(Boolean);
    let parentPath = '';
    for (let i = 0; i < parts.length - 1; i++) {
      const seg = parts[i];
      const curPath = parentPath ? `${parentPath}/${seg}` : seg;
      let folder = folderMap.get(curPath);
      if (!folder) {
        folder = { kind: 'folder', name: seg, path: curPath, children: [] };
        folderMap.set(curPath, folder);
        folderMap.get(parentPath)?.children.push(folder);
      }
      parentPath = curPath;
    }
    const fileName = parts[parts.length - 1];
    if (fileName) {
      folderMap.get(parentPath)?.children.push({ kind: 'file', name: fileName, path: rel });
    }
  }

  const sortNodes = (nodes: TreeNode[]) => {
    nodes.sort((a, b) => {
      if (a.kind !== b.kind) return a.kind === 'folder' ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const n of nodes) {
      if (n.kind === 'folder') sortNodes(n.children);
    }
  };
  sortNodes(root.children);
  return root.children;
}

function fileColor(name: string): string {
  const lower = name.toLowerCase();
  if (lower.endsWith('.rs')) return '#e07a5f';
  if (lower.endsWith('.ts') || lower.endsWith('.tsx')) return '#60a5fa';
  if (lower.endsWith('.js') || lower.endsWith('.jsx') || lower.endsWith('.mjs') || lower.endsWith('.cjs')) return '#facc15';
  if (lower.endsWith('.py')) return '#4ade80';
  if (lower.endsWith('.go')) return '#38bdf8';
  if (lower.endsWith('.css') || lower.endsWith('.html')) return '#a78bfa';
  if (lower.endsWith('.json') || lower.endsWith('.toml') || lower.endsWith('.yml') || lower.endsWith('.yaml')) return '#fbbf24';
  return '#8f989c';
}

function FolderIcon({ open }: { open: boolean }) {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true" style={{ flex: 'none', color: open ? '#d9a441' : '#8f989c' }}>
      <path
        fill="currentColor"
        d={open
          ? 'M1.5 3.5A1 1 0 0 1 2.5 2.5h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1v1H2.5L1.5 12V3.5zm.5 3.5h12.8l-1.2 6H1l1-6z'
          : 'M1.5 3.5A1 1 0 0 1 2.5 2.5h3.2l1.3 1.5h6.5a1 1 0 0 1 1 1v7.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1v-9z'}
      />
    </svg>
  );
}

function FileIcon({ name }: { name: string }) {
  const color = fileColor(name);
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" style={{ flex: 'none', color }}>
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.4"
        d="M3.5 2h6l3 3v9h-9z"
      />
      <path fill="currentColor" d="M9.5 2v3h3z" opacity="0.55" />
    </svg>
  );
}

export function FileTree({
  files,
  activePath,
  dirtySet,
  filterActive,
  onOpenFile,
}: {
  files: string[];
  activePath: string;
  dirtySet: Set<string>;
  filterActive: boolean;
  onOpenFile: (path: string) => void;
}) {
  const tree = useMemo(() => buildTree(files), [files]);
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set(['src', 'web']));

  // Auto-expand top-level folders when files first load.
  useEffect(() => {
    if (files.length === 0) return;
    setExpanded((prev) => {
      if (prev.size > 0) return prev;
      const next = new Set<string>();
      for (const n of tree) {
        if (n.kind === 'folder') next.add(n.path);
      }
      return next;
    });
  }, [files.length, tree]);

  const toggle = (path: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const renderNodes = (nodes: TreeNode[], depth: number): React.ReactNode =>
    nodes.map((node) => {
      if (node.kind === 'folder') {
        const isOpen = filterActive || expanded.has(node.path);
        return (
          <div key={`d:${node.path}`} className="ft-group">
            <button
              type="button"
              className="ft-row ft-folder"
              style={{ paddingLeft: depth * 14 + 6 }}
              onClick={() => toggle(node.path)}
              title={node.path}
            >
              <span className="ft-chev">{isOpen ? '▾' : '▸'}</span>
              <FolderIcon open={isOpen} />
              <span className="ft-label">{node.name}</span>
            </button>
            {isOpen && renderNodes(node.children, depth + 1)}
          </div>
        );
      }
      const dirty = dirtySet.has(node.path);
      const isActive = activePath === node.path;
      return (
        <button
          key={`f:${node.path}`}
          type="button"
          className={`ft-row ft-file ${isActive ? 'on' : ''}`}
          style={{ paddingLeft: depth * 14 + 19 }}
          onClick={() => onOpenFile(node.path)}
          title={node.path}
        >
          <FileIcon name={node.name} />
          <span className="ft-label">{node.name}</span>
          {dirty && <span className="ft-dirty" aria-label="unsaved">●</span>}
        </button>
      );
    });

  return <div className="ft-root">{renderNodes(tree, 0)}</div>;
}
