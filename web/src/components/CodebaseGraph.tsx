import { useEffect, useMemo, useRef, useState } from 'react';
import { fetchCodeMap, type CodeMapOverview } from '../api';

type SimNode = {
  id: string;
  label: string;
  group: string;
  lang: string;
  degree: number;
  symbols: number;
  x: number;
  y: number;
  vx: number;
  vy: number;
  r: number;
};

type SimEdge = { s: number; t: number };

const GROUP_COLORS: Record<string, string> = {
  src: '#e0646f',
  app: '#6fa8dc',
  web: '#7bc47f',
  scripts: '#e6b85c',
  tests: '#b48ead',
  extensions: '#67c3c6',
  root: '#a8b0b3',
};

const colorOf = (group: string) => {
  if (GROUP_COLORS[group]) return GROUP_COLORS[group];
  let h = 0;
  for (let i = 0; i < group.length; i++) h = (h * 31 + group.charCodeAt(i)) | 0;
  const palette = ['#e0646f', '#6fa8dc', '#7bc47f', '#e6b85c', '#b48ead', '#67c3c6', '#d88c6c'];
  return palette[Math.abs(h) % palette.length];
};

/** Draws Trio's geometric shape motif by language: circle (Rust), diamond (TS/JS), triangle (config), square (other). */
function drawShape(ctx: CanvasRenderingContext2D, lang: string, x: number, y: number, r: number) {
  ctx.beginPath();
  if (lang === 'rust' || lang === 'rs') {
    ctx.arc(x, y, r, 0, Math.PI * 2);
  } else if (['ts', 'tsx', 'js', 'jsx', 'mjs', 'cjs', 'typescript', 'javascript'].includes(lang)) {
    const d = r * 1.18;
    ctx.moveTo(x, y - d);
    ctx.lineTo(x + d, y);
    ctx.lineTo(x, y + d);
    ctx.lineTo(x - d, y);
    ctx.closePath();
  } else if (['toml', 'json', 'yaml', 'yml', 'css'].includes(lang)) {
    const h = r * 1.2;
    ctx.moveTo(x, y - h);
    ctx.lineTo(x + h, y + h * 0.85);
    ctx.lineTo(x - h, y + h * 0.85);
    ctx.closePath();
  } else {
    const s = r * 0.95;
    ctx.rect(x - s, y - s, s * 2, s * 2);
  }
}

export function CodebaseGraph({ room, onOpenFile }: { room: string; onOpenFile?: (path: string) => void }) {
  const [data, setData] = useState<CodeMapOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<SimNode | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);

  // Camera + interaction refs (mutated inside rAF without triggering React re-renders)
  const simRef = useRef<{
    nodes: SimNode[];
    edges: SimEdge[];
    adj: Set<number>[];
    camX: number;
    camY: number;
    zoom: number;
    hover: number;
    dragNode: number;
    panning: boolean;
    lastX: number;
    lastY: number;
    alpha: number;
  }>({
    nodes: [],
    edges: [],
    adj: [],
    camX: 0,
    camY: 0,
    zoom: 1,
    hover: -1,
    dragNode: -1,
    panning: false,
    lastX: 0,
    lastY: 0,
    alpha: 1,
  });

  useEffect(() => {
    const ac = new AbortController();
    setError(null);
    fetchCodeMap(ac.signal)
      .then((res) => { if (!ac.signal.aborted) setData(res); })
      .catch((e) => { if (!ac.signal.aborted) setError(e instanceof Error ? e.message : String(e)); });
    return () => ac.abort();
  }, [room]);

  const groups = useMemo(() => {
    const counts = new Map<string, number>();
    for (const n of data?.nodes ?? []) counts.set(n.group, (counts.get(n.group) ?? 0) + 1);
    return [...counts.entries()].sort((a, b) => b[1] - a[1]);
  }, [data]);

  // Seed simulation whenever data arrives
  useEffect(() => {
    const rawNodes = data?.nodes ?? [];
    const rawEdges = data?.edges ?? [];
    const idToIdx = new Map<string, number>();
    const groupIdx = new Map<string, number>();
    let gCounter = 0;

    const nodes: SimNode[] = rawNodes.map((n, i) => {
      idToIdx.set(n.id, i);
      if (!groupIdx.has(n.group)) groupIdx.set(n.group, gCounter++);
      const gi = groupIdx.get(n.group) ?? 0;
      const gAngle = (gi / Math.max(1, groups.length)) * Math.PI * 2;
      const jitter = 40 + ((i * 53) % 140);
      const a = gAngle + ((i * 2.39996) % 1.4) - 0.7;
      return {
        ...n,
        x: Math.cos(a) * (120 + jitter * 0.6),
        y: Math.sin(a) * (100 + jitter * 0.55),
        vx: 0,
        vy: 0,
        r: Math.min(14, 4.2 + Math.sqrt(n.degree + 0.5) * 1.35),
      };
    });

    const adj: Set<number>[] = nodes.map(() => new Set<number>());
    const edges: SimEdge[] = [];
    for (const e of rawEdges) {
      const s = idToIdx.get(e.source);
      const t = idToIdx.get(e.target);
      if (s !== undefined && t !== undefined && s !== t) {
        edges.push({ s, t });
        adj[s].add(t);
        adj[t].add(s);
      }
    }

    const st = simRef.current;
    st.nodes = nodes;
    st.edges = edges;
    st.adj = adj;
    st.camX = 0;
    st.camY = 0;
    st.zoom = nodes.length > 60 ? 0.78 : 1.05;
    st.hover = -1;
    st.dragNode = -1;
    st.alpha = 1;
    // Warm up 60 ticks synchronously so the very first rendered frame already looks settled!
    for (let k = 0; k < 60; k++) stepPhysics(st);
  }, [data, groups.length]);

  const queryRef = useRef('');
  useEffect(() => { queryRef.current = query.trim().toLowerCase(); }, [query]);

  // Animation & draw loop
  useEffect(() => {
    const canvas = canvasRef.current;
    const wrap = wrapRef.current;
    if (!canvas || !wrap) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;

    let raf = 0;
    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      const w = wrap.clientWidth || 800;
      const h = wrap.clientHeight || 520;
      canvas.width = Math.max(1, Math.floor(w * dpr));
      canvas.height = Math.max(1, Math.floor(h * dpr));
      canvas.style.width = `${w}px`;
      canvas.style.height = `${h}px`;
    };
    resize();
    const ro = new ResizeObserver(resize);
    ro.observe(wrap);

    const draw = () => {
      const st = simRef.current;
      if (st.alpha > 0.015) stepPhysics(st);

      const dpr = window.devicePixelRatio || 1;
      const w = canvas.width / dpr;
      const h = canvas.height / dpr;
      const dark = matchMedia('(prefers-color-scheme: dark)').matches;
      const q = queryRef.current;

      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, w, h);
      ctx.translate(w / 2 + st.camX, h / 2 + st.camY);
      ctx.scale(st.zoom, st.zoom);

      const focus = st.hover >= 0 ? st.hover : -1;
      const neighbors = focus >= 0 ? st.adj[focus] : null;
      const matches = (n: SimNode) => !q || n.id.toLowerCase().includes(q) || n.group.toLowerCase().includes(q);

      // Edges
      for (const e of st.edges) {
        const a = st.nodes[e.s];
        const b = st.nodes[e.t];
        const hot = focus >= 0 && (e.s === focus || e.t === focus);
        const qHit = q ? (matches(a) || matches(b)) : true;
        ctx.beginPath();
        ctx.moveTo(a.x, a.y);
        ctx.lineTo(b.x, b.y);
        if (hot) {
          ctx.strokeStyle = dark ? 'rgba(236, 238, 238, 0.55)' : 'rgba(17, 19, 20, 0.5)';
          ctx.lineWidth = 1.4 / st.zoom;
        } else if (focus >= 0 || !qHit) {
          ctx.strokeStyle = dark ? 'rgba(236, 238, 238, 0.045)' : 'rgba(17, 19, 20, 0.05)';
          ctx.lineWidth = 0.7 / st.zoom;
        } else {
          ctx.strokeStyle = dark ? 'rgba(200, 208, 212, 0.16)' : 'rgba(40, 48, 52, 0.16)';
          ctx.lineWidth = 0.9 / st.zoom;
        }
        ctx.stroke();
      }

      // Nodes (drawn with Trio's geometric shapes by language)
      const labelSize = Math.max(9.5, Math.min(12.5, 11 / Math.sqrt(Math.max(0.45, st.zoom))));
      ctx.font = `500 ${labelSize}px ui-monospace, "Cascadia Mono", Consolas, monospace`;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'top';

      for (let i = 0; i < st.nodes.length; i++) {
        const n = st.nodes[i];
        const isLit = focus < 0
          ? matches(n)
          : (i === focus || Boolean(neighbors?.has(i)));
        const col = colorOf(n.group);

        ctx.save();
        ctx.globalAlpha = isLit ? 1 : 0.14;
        if (i === focus) {
          ctx.shadowColor = col;
          ctx.shadowBlur = 16;
        }
        ctx.fillStyle = col;
        drawShape(ctx, n.lang, n.x, n.y, n.r);
        ctx.fill();
        ctx.restore();

        const showLabel = i === focus || (neighbors?.has(i)) || (q && matches(n)) || (st.zoom >= 0.72 && n.degree >= 3) || st.zoom >= 1.25;
        if (showLabel) {
          ctx.save();
          ctx.globalAlpha = isLit ? 0.92 : 0.1;
          ctx.fillStyle = dark ? '#eceeee' : '#111314';
          ctx.fillText(n.label, n.x, n.y + n.r + 3.5);
          ctx.restore();
        }
      }

      ctx.restore();
      raf = requestAnimationFrame(draw);
    };
    raf = requestAnimationFrame(draw);

    const screenToWorld = (clientX: number, clientY: number) => {
      const rect = canvas.getBoundingClientRect();
      const sx = clientX - rect.left;
      const sy = clientY - rect.top;
      const st = simRef.current;
      return {
        x: (sx - rect.width / 2 - st.camX) / st.zoom,
        y: (sy - rect.height / 2 - st.camY) / st.zoom,
      };
    };

    const hitTest = (wx: number, wy: number) => {
      const st = simRef.current;
      for (let i = st.nodes.length - 1; i >= 0; i--) {
        const n = st.nodes[i];
        const dx = wx - n.x;
        const dy = wy - n.y;
        const hitR = n.r + 5 / st.zoom;
        if (dx * dx + dy * dy <= hitR * hitR) return i;
      }
      return -1;
    };

    const onDown = (e: PointerEvent) => {
      const { x, y } = screenToWorld(e.clientX, e.clientY);
      const hit = hitTest(x, y);
      const st = simRef.current;
      st.lastX = e.clientX;
      st.lastY = e.clientY;
      if (hit >= 0) {
        st.dragNode = hit;
        setSelected(st.nodes[hit]);
      } else {
        st.panning = true;
      }
      canvas.setPointerCapture(e.pointerId);
    };
    const onMove = (e: PointerEvent) => {
      const st = simRef.current;
      const dx = e.clientX - st.lastX;
      const dy = e.clientY - st.lastY;
      st.lastX = e.clientX;
      st.lastY = e.clientY;
      if (st.dragNode >= 0) {
        const n = st.nodes[st.dragNode];
        n.x += dx / st.zoom;
        n.y += dy / st.zoom;
        n.vx = 0;
        n.vy = 0;
        st.alpha = Math.max(st.alpha, 0.25);
      } else if (st.panning) {
        st.camX += dx;
        st.camY += dy;
      } else {
        const { x, y } = screenToWorld(e.clientX, e.clientY);
        st.hover = hitTest(x, y);
        canvas.style.cursor = st.hover >= 0 ? 'pointer' : 'grab';
      }
    };
    const onUp = () => {
      simRef.current.dragNode = -1;
      simRef.current.panning = false;
    };
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const st = simRef.current;
      const factor = e.deltaY < 0 ? 1.12 : 0.89;
      st.zoom = Math.max(0.25, Math.min(3.2, st.zoom * factor));
    };

    canvas.addEventListener('pointerdown', onDown);
    canvas.addEventListener('pointermove', onMove);
    canvas.addEventListener('pointerup', onUp);
    canvas.addEventListener('pointercancel', onUp);
    canvas.addEventListener('wheel', onWheel, { passive: false });

    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
      canvas.removeEventListener('pointerdown', onDown);
      canvas.removeEventListener('pointermove', onMove);
      canvas.removeEventListener('pointerup', onUp);
      canvas.removeEventListener('pointercancel', onUp);
      canvas.removeEventListener('wheel', onWheel);
    };
  }, []);

  const zoomBy = (f: number) => {
    simRef.current.zoom = Math.max(0.25, Math.min(3.2, simRef.current.zoom * f));
  };
  const resetView = () => {
    simRef.current.camX = 0;
    simRef.current.camY = 0;
    simRef.current.zoom = simRef.current.nodes.length > 60 ? 0.78 : 1.05;
  };

  return (
    <div className="cb-graph-wrap">
      <div className="cb-graph-bar">
        <div className="cb-graph-hud-top">
          <input
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Filter files or folders…"
            aria-label="Filter graph"
          />
          <span className="harness-badge">
            {data ? `${data.total_files} files · ${data.edges?.length ?? 0} edges · ${data.total_symbols} symbols` : 'Indexing…'}
          </span>
          <div className="cb-graph-zoom">
            <button type="button" onClick={() => zoomBy(1.2)} aria-label="Zoom in">+</button>
            <button type="button" onClick={() => zoomBy(0.82)} aria-label="Zoom out">−</button>
            <button type="button" onClick={resetView}>Reset</button>
          </div>
        </div>
        {groups.length > 0 && (
          <div className="cb-graph-legend">
            {groups.slice(0, 7).map(([g, count]) => (
              <button key={g} type="button" onClick={() => setQuery(query === g ? '' : g)}>
                <i style={{ background: colorOf(g) }} aria-hidden />
                <span>{g} ({count})</span>
              </button>
            ))}
          </div>
        )}
      </div>

      <div className="cb-graph-stage" ref={wrapRef}>
        <canvas ref={canvasRef} className="cb-graph-canvas" aria-label="Interactive codebase graph" />

        {selected && (
          <div className="cb-graph-inspector">
            <div className="harness-row">
              <strong>{selected.label}</strong>
              <button type="button" className="harness-badge harness-toggle" onClick={() => setSelected(null)}>×</button>
            </div>
            <code className="harness-muted">{selected.id}</code>
            <div className="harness-muted">{selected.lang} · {selected.symbols} symbols · {selected.degree} links</div>
            {onOpenFile && (
              <button type="button" className="harness-btn" onClick={() => onOpenFile(selected.id)}>
                Open in IDE →
              </button>
            )}
          </div>
        )}

        {error && <div className="cb-graph-empty harness-err">{error}</div>}
        {data && (data.nodes?.length ?? 0) === 0 && (
          <div className="cb-graph-empty harness-muted">No source files indexed in this folder yet.</div>
        )}
      </div>
    </div>
  );
}

function stepPhysics(st: {
  nodes: SimNode[];
  edges: SimEdge[];
  dragNode: number;
  alpha: number;
}) {
  const { nodes, edges, alpha } = st;
  const n = nodes.length;
  if (n === 0) return;

  // Pairwise repulsion (gentle, tuned for Obsidian-like spacing)
  const rep = n > 80 ? 900 : 1400;
  for (let i = 0; i < n; i++) {
    const a = nodes[i];
    for (let j = i + 1; j < n; j++) {
      const b = nodes[j];
      let dx = a.x - b.x;
      let dy = a.y - b.y;
      const d2 = dx * dx + dy * dy + 1;
      if (d2 > 220000) continue;
      const f = (rep / d2) * alpha;
      dx *= f;
      dy *= f;
      a.vx += dx;
      a.vy += dy;
      b.vx -= dx;
      b.vy -= dy;
    }
  }

  // Spring attraction along resolved import edges
  const rest = 68;
  for (const e of edges) {
    const a = nodes[e.s];
    const b = nodes[e.t];
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const d = Math.sqrt(dx * dx + dy * dy) || 1;
    const pull = ((d - rest) * 0.045) * alpha;
    const fx = (dx / d) * pull;
    const fy = (dy / d) * pull;
    a.vx += fx;
    a.vy += fy;
    b.vx -= fx;
    b.vy -= fy;
  }

  // Centering + damping
  for (let i = 0; i < n; i++) {
    if (i === st.dragNode) continue;
    const node = nodes[i];
    node.vx += -node.x * 0.012 * alpha;
    node.vy += -node.y * 0.012 * alpha;
    node.vx *= 0.68;
    node.vy *= 0.68;
    node.x += node.vx;
    node.y += node.vy;
  }

  st.alpha *= 0.965;
}
