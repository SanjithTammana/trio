import { useEffect, useMemo, useRef, useState } from 'react';

export function QuickOpenModal({
  open,
  files,
  onSelect,
  onClose,
}: {
  open: boolean;
  files: string[];
  onSelect: (path: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState('');
  const [idx, setIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery('');
      setIdx(0);
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  const matches = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return files.slice(0, 40);
    return files
      .filter((f) => f.toLowerCase().includes(q))
      .slice(0, 40);
  }, [files, query]);

  if (!open) return null;

  return (
    <div className="qo-backdrop" onClick={onClose} role="dialog" aria-modal="true" aria-label="Quick open file">
      <div className="qo-modal" onClick={(e) => e.stopPropagation()}>
        <input
          ref={inputRef}
          type="text"
          className="qo-input"
          value={query}
          onChange={(e) => { setQuery(e.target.value); setIdx(0); }}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault();
              onClose();
            } else if (e.key === 'ArrowDown') {
              e.preventDefault();
              setIdx((i) => Math.min(i + 1, Math.max(0, matches.length - 1)));
            } else if (e.key === 'ArrowUp') {
              e.preventDefault();
              setIdx((i) => Math.max(0, i - 1));
            } else if (e.key === 'Enter' && matches[idx]) {
              e.preventDefault();
              onSelect(matches[idx]);
              onClose();
            }
          }}
          placeholder="Search files… (Ctrl+P or Shift+Shift)"
          aria-label="Quick open search"
        />
        <ul className="qo-list">
          {matches.length === 0 ? (
            <li className="harness-muted" style={{ padding: '8px 10px' }}>No matching files.</li>
          ) : (
            matches.map((f, i) => (
              <li key={f}>
                <button
                  type="button"
                  className={i === idx ? 'on' : ''}
                  onClick={() => { onSelect(f); onClose(); }}
                >
                  {f}
                </button>
              </li>
            ))
          )}
        </ul>
      </div>
    </div>
  );
}
