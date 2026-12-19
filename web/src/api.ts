// Types and data access for the Trio server. One SSE stream says "revision changed";
// the client refetches the snapshot, debounced, so a burst of events costs one fetch.
import { useEffect, useRef, useState } from 'react';

export type Who = 'claude' | 'codex' | 'trio' | string;

export interface Message {
  id: string;
  at: string;
  from: Who;
  kind: 'message' | 'run_started' | 'run_finished' | 'status' | 'rewound';
  summary: string;
  has_detail: boolean;
  items?: string[];
  mentions?: string[];
}

export interface Step { at: string; who: Who; what: string; event: string }

export interface GraphNode {
  id: string;
  kind: 'item' | 'branch';
  lane: Who;
  state: 'open' | 'claimed' | 'review' | 'changes' | 'pass' | 'blocked' | 'branch';
  first: string;
  last: string;
  summary: string;
  touches: number;
  steps: Step[];
  /** Work lens reading, on items only: stage, who it waits on, and a story from the ledger. */
  work?: Work;
}

export type WorkLane = 'asked' | 'progress' | 'review' | 'changes' | 'done';
/** `last`: when the item or a branch implementing it last moved (absent on older servers). */
export interface Work { lane: WorkLane; waiting_on?: string; story: string; last?: string }

/** The Work lens columns, in board order, with what each one means. */
export const WORK_LANES: { lane: WorkLane; title: string; explain: string }[] = [
  { lane: 'asked', title: 'Asked', explain: 'Named in chat, nobody has picked it up yet.' },
  { lane: 'progress', title: 'In progress', explain: 'Someone claimed it, or a branch implements it.' },
  { lane: 'review', title: 'In review', explain: 'A review was asked for and no verdict has come back since.' },
  { lane: 'changes', title: 'Changes', explain: 'The last verdict asked for changes: the work is back with its author.' },
  { lane: 'done', title: 'Done', explain: 'Passed review, or every branch that implements it is merged.' },
];

export interface Edge { from: string; to: string; kind: string }

/** One component a branch changes since its merge-base: a path prefix and lines added + deleted. */
export interface Touch { part: string; lines: number; files: number }

/** One agent of the room: `glyph` is the shape it is drawn with, `order` its place in room.toml. */
export interface AgentState {
  enabled: boolean; running: boolean; hue: string; attached?: string | null;
  glyph?: string; harness?: string; harness_id?: string; model?: string | null; effort?: string | null; mode?: 'read' | 'supervised' | 'worktree'; roles?: string[]; order?: number; live?: Live | null; switchable?: boolean;
}

/** One harness's models, as `trio models` cached them. */
export interface ModelInfo { id: string; label: string; efforts?: string[]; default_effort?: string; resolves_to?: string; effort_in_id?: boolean }
/** The entry `name` names, matched as the server's Catalog::find does: an exact id (any case),
 *  an alias for the full name (never the moving `default`), then an id with an effort suffix. */
export function findModel(models: ModelInfo[], name: string): ModelInfo | undefined {
  const n = name.trim().toLowerCase();
  return models.find((m) => m.id.toLowerCase() === n)
    ?? models.find((m) => m.id !== 'default' && m.resolves_to?.toLowerCase() === n)
    ?? models.find((m) => {
      if (!m.effort_in_id || !n.startsWith(m.id.toLowerCase() + '-')) return false;
      return (m.efforts ?? []).includes(n.slice(m.id.length + 1));
    });
}

export type Catalogs = Record<string, { harness: string; fetched_at: string; models: ModelInfo[] }>;

/** The cached model lists (never refreshed by the page: `trio models --refresh` does that). */
export async function fetchModels(): Promise<Catalogs> {
  const r = await fetch('/api/models');
  if (!r.ok) throw new Error(`models: ${r.status}`);
  return r.json();
}

/** Change an agent's model or effort from its next wake. Resolves to an error message, or ''. */
/** POST a change with this page's token. Resolves to the server's error message, or ''. */
async function post(path: string, body: object): Promise<string> {
  const r = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  return r.ok ? '' : (await r.text()) || `failed (${r.status})`;
}

export const setAgentModel = (token: string, handle: string, model?: string, effort?: string) => post('/api/agent', { token, handle, model, effort });

/** A supervised agent's changes, waiting for you. */
export interface Gate { name: string; agent: string; item: string; branch: string; id: string; files: number; summary: string }

/** Approve (Trio commits on the agent's branch) or reject the change this page shows. */
/** A run in progress, counted from its own event stream. */
export interface Live { tools: number; edits: number; commands: number; tests: number; failed: number; cycles: number; last?: string }
export interface Constraint { item: string; notes: string[] }
/** Steer an item: hold, resume, constrain (with text) or clear its notes. */
export const steer = (token: string, verb: 'hold' | 'resume' | 'constrain' | 'clear', item: string, text?: string) => post('/api/control', { token, verb, item, text });
export const interrupt = (token: string, agent: string, steer?: string) => post('/api/interrupt', { token, agent, steer });
export const rewind = (token: string, id: string, force = false) => post('/api/rewind', { token, id, force });
/** "3 edits · 2 tests (1 failed) · now Edit": what a running agent is doing, or nothing. */
export function liveLine(l?: Live | null): string {
  if (!l) return '';
  const n = (k: number, w: string) => (k ? `${k} ${w}${k === 1 ? '' : 's'}` : '');
  const tests = l.tests ? `${n(l.tests, 'test')}${l.failed ? ` (${l.failed} failed)` : ''}` : '';
  const loop = l.cycles > 1 ? `${l.cycles} fix loops` : '';
  return [n(l.edits, 'edit'), n(l.commands, 'command'), tests, loop, l.last ? `now ${l.last}` : ''].filter(Boolean).join(' · ');
}
export const decideGate = (token: string, g: Gate, approve: boolean) => post('/api/gate', { token, name: g.name, id: g.id, approve });

/** What changed since the human was last here (server `seen.rs`). */
export interface Catchup {
  since: string;
  moved: { id: string; title: string; from?: WorkLane; to: WorkLane; yours: boolean }[];
  more: number;
  waiting_on_you: number;
  commits: number;
  branches: number;
  verdicts: number;
  messages: number;
  /** Older history fell out of the server's window: the counts may be short. */
  partial?: boolean;
  /** The room's position when this was built; Dismiss sends it back. */
  upto?: number;
}

/** One agent's availability (server `usage.rs`): its limit windows, spend and state. */
export interface UsageWindow { label: string; used: number; resets?: string }
export interface Usage {
  state: 'ok' | 'low' | 'out';
  until?: string;
  reason?: string;
  windows: UsageWindow[];
  source?: string;
  observed?: string;
  spent_today: number;
  budget?: number;
  held?: number;
}

/** `2026-11-24T15:00` -> `15:00`. */
export const hhmm = (at?: string) => (at ? at.split('T')[1] ?? at : '');

/** "out until 15:00 (5h window used up)", the same words the server's status lines use. */
export function usageWhy(u: Usage): string {
  const until = u.until ? ` until ${hhmm(u.until)}` : '';
  return `${u.state}${until}${u.reason ? ` (${u.reason})` : ''}`;
}

/** A one-line account of where a usage reading came from, for hover text. */
export function usageSource(u: Usage): string {
  const parts = [u.source ? `From the ${u.source}${u.observed ? `, read ${timeLabel(u.observed)}` : ''}.` : 'No window reading yet.'];
  if (u.spent_today > 0 || u.budget) parts.push(`$${u.spent_today.toFixed(2)} today${u.budget ? ` of $${u.budget.toFixed(2)}` : ''}.`);
  return parts.join(' ');
}

export interface Snapshot {
  catchup?: Catchup;
  usage?: Record<string, Usage>;
  room: string;
  rev: number;
  paused: boolean;
  gates?: Gate[];
  holds?: string[];
  constraints?: Constraint[];
  hop: number;
  budget: number;
  me: string;
  token: string;
  agents: Record<string, AgentState>;
  messages: Message[];
  graph: {
    items: GraphNode[];
    edges: Edge[];
    now: Record<string, { text: string; at: string; running: boolean }>;
    /** Unmerged branch -> components it changes, largest first. */
    touches?: Record<string, Touch[]>;
    merged?: string[];
  };
}

export function useSnapshot(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    const load = () => {
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(async () => {
        try {
          const r = await fetch('/api/state');
          if (r.ok && alive) {
            const s: Snapshot = await r.json();
            setRoster(s.agents ?? {});
            setSnap(s);
          }
        } catch { /* the stream reconnects and triggers another load */ }
      }, 120);
    };
    // A hidden tab drops its stream, so the server can sleep; showing it again reconnects and
    // catches up in one fetch.
    let es: EventSource | null = null;
    const connect = () => {
      if (es || document.hidden) return;
      es = new EventSource('/api/events');
      es.onmessage = load;
    };
    const onVis = () => {
      if (document.hidden) { es?.close(); es = null; } else { connect(); load(); }
    };
    document.addEventListener('visibilitychange', onVis);
    connect();
    load();
    return () => {
      alive = false;
      es?.close();
      document.removeEventListener('visibilitychange', onVis);
      window.clearTimeout(timer.current);
    };
  }, []);
  return snap;
}

export async function fetchDetail(id: string): Promise<string> {
  const r = await fetch(`/api/detail?id=${encodeURIComponent(id)}`);
  return r.ok ? (await r.json()).detail : '';
}

/** Long input becomes summary + detail automatically: first sentence (<=140) up front. */
export function splitForSend(text: string): { text: string; detail?: string } {
  const t = text.trim();
  if (t.length <= 140) return { text: t };
  const m = /^(.{20,138}?[.!?])\s/.exec(t);
  const head = m ? m[1] : t.slice(0, 137).trimEnd() + '…';
  return { text: head, detail: t };
}

export async function send(token: string, text: string): Promise<string | null> {
  const body = { token, ...splitForSend(text) };
  const r = await fetch('/api/say', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
  return r.ok ? null : (await r.text()) || `error ${r.status}`;
}

/** One of your rooms (server `projects.rs`), for the project switcher. */
export interface RoomSummary {
  name: string;
  path: string;
  current: boolean;
  running: boolean;
  waiting_on_you: number;
  in_flight: number;
  new: number;
  last: string;
}

export async function fetchRooms(): Promise<RoomSummary[]> {
  const r = await fetch('/api/rooms');
  if (!r.ok) throw new Error(`could not read your rooms (${r.status})`);
  return r.json();
}

/** Start (or find) another room's server; resolves to its URL. */
export async function openRoom(token: string, path: string): Promise<string> {
  const r = await fetch('/api/rooms/open', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ token, path, web: true }) });
  if (!r.ok) throw new Error((await r.text()) || `error ${r.status}`);
  return (await r.json()).url;
}

/** Dismiss the catch-up built at `upto`: the seen mark moves to now. The server refuses (409)
 *  when rows arrived since, and the next snapshot shows the newer strip. */
export async function markSeen(token: string, upto?: number) {
  await fetch('/api/seen', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ token, upto }) });
}

export const setPaused = (token: string, paused: boolean) => post('/api/pause', { token, paused });

const NAMES: Record<string, string> = { claude: 'Claude', codex: 'Codex', trio: 'Trio', both: 'Both', all: 'All', github: 'GitHub' };

/** The room's agents in room.toml order, their glyphs and roles: set from each snapshot. */
let ROSTER: { name: string; glyph: string; roles: string[] }[] = [];

export function setRoster(agents: Record<string, AgentState>) {
  ROSTER = Object.entries(agents)
    .filter(([, a]) => a.enabled || a.attached || a.order !== undefined && a.order < 1000)
    .sort(([an, a], [bn, b]) => (a.order ?? 1000) - (b.order ?? 1000) || an.localeCompare(bn))
    .map(([name, a]) => ({ name, glyph: a.glyph ?? name, roles: a.roles ?? [] }));
}

const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

/** Display name; the room's human (`snap.me`) is always "You". */
export function nameOf(who: string, me: string): string {
  return who === me ? 'You' : NAMES[who] ?? capital(who);
}

/** The shape an agent is drawn with (Claude a circle, Codex a triangle, others by position). */
export function glyphOf(who: string): string {
  return ROSTER.find((r) => r.name === who)?.glyph ?? who;
}

/** The room's agent handles in order; Claude and Codex until a snapshot names the agents. */
export function agentNames(): string[] {
  return ROSTER.length > 0 ? ROSTER.map((r) => r.name) : ['claude', 'codex'];
}

/** The roles an agent holds; a `@<role>` mention addresses each of them. */
export function rolesOf(who: string): string[] {
  return ROSTER.find((r) => r.name === who)?.roles ?? [];
}

/** Every role some agent holds, for `@<role>` mentions. */
export function roleNames(): string[] {
  return [...new Set(ROSTER.flatMap((r) => r.roles))];
}

/** Lane order, used by the chat gutter, the island and the time strip: you, then the agents. */
export const lanes = (me: string) => [me, ...agentNames()];

export function timeLabel(at: string): string {
  const [d, t] = at.split('T');
  const today = new Date().toLocaleDateString('sv'); // local YYYY-MM-DD, same clock as the ledger
  return d === today ? (t ?? '').slice(0, 5) : `${d.slice(5)} ${(t ?? '').slice(0, 5)}`;
}

export const STATE_LABEL: Record<string, string> = {
  open: 'open', claimed: 'claimed', review: 'in review', changes: 'changes requested', pass: 'passed',
  blocked: 'blocked', branch: 'branch', merged: 'merged', component: 'component',
};

export interface Component { part: string; lines: number; files: number; branches: { branch: string; lines: number; files: number }[]; hot: boolean }

/** Components across the given unmerged branches, with who touches each and how much. */
export function components(touches: Record<string, Touch[]>, branches: string[]): Map<string, Component> {
  const out = new Map<string, Component>();
  for (const b of branches) {
    for (const t of touches[b] ?? []) {
      const c = out.get(t.part) ?? { part: t.part, lines: 0, files: 0, branches: [], hot: false };
      c.lines += t.lines;
      c.files += t.files;
      c.branches.push({ branch: b, lines: t.lines, files: t.files });
      c.hot = c.branches.length >= 2;
      out.set(t.part, c);
    }
  }
  return out;
}

export interface AgentSpendReport {
  runs: number;
  failed_runs: number;
  secs: number;
  cost_usd: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  cache_hit_ratio: number;
}

export interface SpendReport {
  room: string;
  total_runs: number;
  total_failed_runs: number;
  total_secs: number;
  total_cost_usd: number;
  total_input_tokens: number;
  total_output_tokens: number;
  total_cache_read_tokens: number;
  total_cache_write_tokens: number;
  cache_hit_ratio: number;
  agents: Record<string, AgentSpendReport>;
  hints: string[];
}

export interface CacheReport {
  room: string;
  enabled: boolean;
  active_enabled: boolean;
  restart_required: boolean;
  root: string;
  entries: { env: string; path: string; exists: boolean; scope: string }[];
}

export interface ToolInventory {
  room: string;
  disabled_tools: string[];
  tools: {
    name: string;
    bin: string;
    category: string;
    purpose: string;
    install_hint: string;
    enabled: boolean;
    installed: boolean;
    resolved_path?: string;
  }[];
}

export interface AutomateReport {
  room: string;
  min_count: number;
  events_scanned: number;
  suggestions: {
    pattern: string;
    count: number;
    target: string;
    recommendation: string;
    sample_summaries: string[];
    est_saved_tokens: number;
    est_saved_usd: number;
  }[];
}

export interface ContextSlice {
  room: string;
  query: string;
  budget_tokens: number;
  est_tokens: number;
  total_available_tokens: number;
  tokens_saved: number;
  included: { skill: string; block: string | null; path: string; score: number; est_tokens: number; body: string }[];
  skipped: { skill: string; block: string | null; reason: string; est_tokens: number }[];
}

async function fetchJson<T>(url: string, signal?: AbortSignal): Promise<T> {
  const r = await fetch(url, { signal });
  if (!r.ok) {
    const msg = await r.text().catch(() => '');
    throw new Error(msg.trim() || `${url}: ${r.status}`);
  }
  return r.json();
}

export const fetchSpend = (signal?: AbortSignal) => fetchJson<SpendReport>('/api/spend', signal);
export const fetchCache = (signal?: AbortSignal) => fetchJson<CacheReport>('/api/cache', signal);
export const fetchTools = (signal?: AbortSignal) => fetchJson<ToolInventory>('/api/tools', signal);
export const fetchAutomate = (signal?: AbortSignal) => fetchJson<AutomateReport>('/api/automate', signal);
export const fetchContext = (query: string, budget = 4000, signal?: AbortSignal) =>
  fetchJson<ContextSlice>(`/api/context?q=${encodeURIComponent(query)}&budget=${encodeURIComponent(String(budget))}`, signal);

export interface OrchestrationCfg {
  recipe: string;
  max_concurrent_agents: number;
  max_subagents: number;
  count_human_wake: boolean;
  allow_orchestrate: Record<string, string[]>;
}

export interface SafeConfig {
  me?: string;
  shared_cache: boolean;
  eco_mode?: boolean;
  hop_budget: number;
  cache_ttl: string;
  local_keep_alive: string;
  disabled_tools: string[];
  toolchains?: ToolchainCfg;
  orchestration?: OrchestrationCfg;
}

export interface SafeConfigPatch {
  me?: string;
  shared_cache?: boolean;
  eco_mode?: boolean;
  hop_budget?: number;
  cache_ttl?: string;
  local_keep_alive?: string;
  disabled_tools?: string[];
  toggle_tool?: { name: string; enabled: boolean };
  toolchains?: ToolchainCfg;
  orchestration?: OrchestrationCfg;
}

export const fetchConfig = (signal?: AbortSignal) => fetchJson<SafeConfig>('/api/config', signal);

export async function saveConfig(
  token: string,
  patch: SafeConfigPatch,
  signal?: AbortSignal,
): Promise<{ config: SafeConfig; restart_required: boolean }> {
  const r = await fetch('/api/config', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, ...patch }),
    signal,
  });
  if (!r.ok) {
    const msg = await r.text().catch(() => '');
    throw new Error(msg.trim() || `config: ${r.status}`);
  }
  return r.json();
}

export interface FileView {
  path: string;
  bytes: number;
  content: string;
}

export interface DiffView {
  stat: string;
  diff: string;
  truncated: boolean;
}

export const fetchMarkdownList = (signal?: AbortSignal) =>
  fetchJson<{ files: string[] }>('/api/files', signal);

export const fetchMarkdownFile = (relPath: string, signal?: AbortSignal) =>
  fetchJson<FileView>(`/api/file?path=${encodeURIComponent(relPath)}`, signal);

export async function saveSourceFile(token: string, relPath: string, content: string): Promise<FileView> {
  const res = await fetch('/api/file', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, path: relPath, content }),
  });
  if (!res.ok) throw new Error(await res.text() || `HTTP ${res.status}`);
  return (await res.json()) as FileView;
}

export interface WorktreeInfo {
  path: string;
  branch: string;
  head: string;
  is_main: boolean;
}

export interface WorktreesResponse {
  worktrees: WorktreeInfo[];
  cache?: {
    room: string;
    enabled: boolean;
    entries: { env: string; path: string; exists: boolean }[];
  } | null;
  storage_env?: StorageEnvInfo;
}

export const fetchWorktrees = (signal?: AbortSignal) => fetchJson<WorktreesResponse>('/api/worktrees', signal);

export async function createWorktree(token: string, name: string): Promise<{ worktrees: WorktreeInfo[] }> {
  const res = await fetch('/api/worktrees', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, action: 'create', name }),
  });
  if (!res.ok) throw new Error(await res.text() || `HTTP ${res.status}`);
  return (await res.json()) as { worktrees: WorktreeInfo[] };
}

export async function pruneWorktrees(token: string): Promise<{ worktrees: WorktreeInfo[] }> {
  const res = await fetch('/api/worktrees', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, action: 'prune' }),
  });
  if (!res.ok) throw new Error(await res.text() || `HTTP ${res.status}`);
  return (await res.json()) as { worktrees: WorktreeInfo[] };
}

export const fetchGitDiff = (signal?: AbortSignal) => fetchJson<DiffView>('/api/diff', signal);

export interface GroupCfg {
  folders: string[];
  context?: string | null;
  skills: string[];
}

export const fetchGroups = (signal?: AbortSignal) =>
  fetchJson<{ groups: Record<string, GroupCfg> }>('/api/groups', signal);

export async function saveGroup(
  token: string,
  name: string,
  folders: string[],
  context: string,
  signal?: AbortSignal,
): Promise<{ groups: Record<string, GroupCfg> }> {
  const r = await fetch('/api/groups', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, action: 'set', name, folders, context }),
    signal,
  });
  if (!r.ok) {
    const msg = await r.text().catch(() => '');
    throw new Error(msg.trim() || `groups: ${r.status}`);
  }
  return r.json();
}

export async function removeGroup(
  token: string,
  name: string,
  signal?: AbortSignal,
): Promise<{ groups: Record<string, GroupCfg> }> {
  const r = await fetch('/api/groups', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token, action: 'remove', name }),
    signal,
  });
  if (!r.ok) {
    const msg = await r.text().catch(() => '');
    throw new Error(msg.trim() || `groups: ${r.status}`);
  }
  return r.json();
}

export interface PrStatus {
  open: boolean;
  branch: string;
  number: number | null;
  title: string | null;
  state: string | null;
  url: string | null;
  review_decision: string | null;
  ci: { passed: number; failed: number; pending: number };
  reviews: { id: string; author: string; state: string; body: string }[];
}

export const fetchPrStatus = (signal?: AbortSignal) => fetchJson<PrStatus>('/api/pr', signal);

export interface OtelModelStats {
  model: string;
  spans: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  avg_duration_ms: number;
  errors: number;
}

export interface OtelToolStats {
  name: string;
  calls: number;
  errors: number;
  total_duration_ms: number;
  avg_duration_ms: number;
}

export interface OtelOptimization {
  kind: string;
  severity: string;
  summary: string;
  action: string;
}

export interface OtelReport {
  spans_buffered: number;
  total_spans_ingested: number;
  metrics_ingested: number;
  total_input_tokens: number;
  total_output_tokens: number;
  total_cache_read_tokens: number;
  total_cache_write_tokens: number;
  error_spans: number;
  models: OtelModelStats[];
  tools: OtelToolStats[];
  optimizations: OtelOptimization[];
  otlp_endpoint: string;
  header_name: string;
}

export const fetchOtel = (signal?: AbortSignal) => fetchJson<OtelReport>('/api/otel', signal);

export interface VersionInfo {
  version: string;
  update_cmd: string;
}

export interface StorageBucket {
  label: string;
  path: string;
  exists: boolean;
  bytes: number;
  files: number;
  truncated: boolean;
}

export interface StorageReport {
  total_bytes: number;
  buckets: StorageBucket[];
  hints: string[];
}

export const fetchVersion = (signal?: AbortSignal) => fetchJson<VersionInfo>('/api/version', signal);
export const fetchStorage = (signal?: AbortSignal) => fetchJson<StorageReport>('/api/storage', signal);

export interface HygieneFinding {
  severity: string;
  category: string;
  path: string;
  detail: string;
  action: string;
}

export interface HygieneReport {
  score: number;
  files_scanned: number;
  summary: { high: number; warn: number; info: number; todo_markers: number };
  findings: HygieneFinding[];
}

export interface CodeMapHub {
  path: string;
  in_degree: number;
  out_degree: number;
  symbols: number;
}

export interface CodeMapNode {
  id: string;
  label: string;
  group: string;
  lang: string;
  degree: number;
  symbols: number;
}

export interface CodeMapEdge {
  source: string;
  target: string;
}

export interface CodeMapOverview {
  head_sha: string;
  total_files: number;
  total_symbols: number;
  hubs: CodeMapHub[];
  orphans: string[];
  nodes?: CodeMapNode[];
  edges?: CodeMapEdge[];
}

export const fetchHygiene = (signal?: AbortSignal) => fetchJson<HygieneReport>('/api/hygiene', signal);
export const fetchCodeMap = (signal?: AbortSignal) => fetchJson<CodeMapOverview>('/api/codemap', signal);

export interface HandoffResponse {
  markdown: string;
}

export const fetchHandoff = (signal?: AbortSignal) => fetchJson<HandoffResponse>('/api/handoff', signal);

export interface LspServerStatus {
  lang: string;
  binary: string;
  available: boolean;
  install_hint: string;
}

export const fetchLspStatus = (signal?: AbortSignal) =>
  fetchJson<{ servers: LspServerStatus[] }>('/api/lsp', signal).then((r) => r.servers);

export function wsUrl(pathWithQuery: string): string {
  const proto = window.location.protocol === 'https:' ? 'wss:' : 'ws:';
  return `${proto}//${window.location.host}${pathWithQuery}`;
}

export interface DiffFileEntry {
  path: string;
  status: string;
  added: number;
  removed: number;
  base: string;
  modified: string;
}

export const fetchDiffFiles = (signal?: AbortSignal) =>
  fetchJson<{ files: DiffFileEntry[] }>('/api/diff/files', signal).then((r) => r.files);

export interface StorageEnvInfo {
  fs_type: string;
  cow_capable: boolean;
  jj_installed: boolean;
  jj_repo: boolean;
}

export interface ToolchainCfg {
  python?: string | null;
  rust?: string | null;
  node?: string | null;
  go?: string | null;
  java?: string | null;
  cc?: string | null;
}

export interface DetectedToolchain {
  kind: string;
  label: string;
  path: string;
  version: string;
  source: string;
}

export interface RunConfig {
  name: string;
  command: string;
  source: string;
}

export interface ExternalIde {
  id: string;
  label: string;
  available: boolean;
}

export interface ImportedTheme {
  id: string;
  name: string;
  source: string;
  background: string;
  foreground: string;
  accent: string;
  keyword: string;
  string: string;
  comment: string;
}

export interface ToolchainsResponse {
  detected: DetectedToolchain[];
  selected: ToolchainCfg;
  run_configs: RunConfig[];
}

export interface ExtensionsResponse {
  themes: ImportedTheme[];
  run_configs: RunConfig[];
  external_ides: ExternalIde[];
}

export const fetchToolchains = (signal?: AbortSignal) =>
  fetchJson<ToolchainsResponse>('/api/toolchains', signal);

export const fetchExtensions = (signal?: AbortSignal) =>
  fetchJson<ExtensionsResponse>('/api/extensions', signal);

export async function importThemeAsset(
  token: string,
  kind: 'vscode-theme' | 'jetbrains-icls',
  name: string,
  content: string,
): Promise<{ theme: ImportedTheme }> {
  const r = await fetch('/api/extensions/import', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ token, kind, name, content }),
  });
  if (!r.ok) throw new Error((await r.text()) || `import failed (${r.status})`);
  return r.json();
}

export async function openInExternalIde(
  token: string,
  ide: string,
  path: string,
  line: number,
): Promise<string> {
  return post('/api/extensions/open-ide', { token, ide, path, line });
}

export async function createJjWorkspace(token: string, name: string): Promise<{ worktrees: WorktreeInfo[] }> {
  const r = await fetch('/api/worktrees', {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ token, action: 'jj-workspace', name }),
  });
  if (!r.ok) throw new Error((await r.text()) || `jj workspace failed (${r.status})`);
  return r.json();
}
