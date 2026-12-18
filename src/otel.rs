//! Zero-dependency OTLP/HTTP JSON receiver, adaptive optimizer, and exporter.
//!
//! Privacy model: only numeric counts, timings, status codes, model identifiers, and tool names
//! are retained. Prompt text, completions, tool inputs/outputs, span names, service names,
//! operation names, and non-allowlisted metric names are dropped during ingestion.

use crate::model::Body;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Maximum number of live spans retained in memory per room server.
pub const MAX_SPANS: usize = 500;
/// Maximum number of distinct metric series retained in memory.
const MAX_METRIC_KEYS: usize = 100;
/// Maximum size of `.trio/server.json` read by the CLI.
const MAX_SERVER_INFO_BYTES: u64 = 4096;
/// HTTP body limit enforced on `/v1/traces` and `/v1/metrics`.
pub const MAX_BODY_BYTES: usize = 512 * 1024;
/// Required authentication header matching `App::token`.
pub const OTEL_HEADER: &str = "x-trio-otel";

/// Allowed metric name prefixes so custom metric names cannot leak private workspace names.
const ALLOWED_METRIC_PREFIXES: &[&str] = &["claude_code.", "gen_ai.", "codex.", "trio."];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SpanRecord {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub has_usage: bool,
    pub duration_ms: u64,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelStats {
    pub model: String,
    pub spans: usize,
    pub usage_spans: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub avg_duration_ms: u64,
    pub errors: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolStats {
    pub name: String,
    pub calls: usize,
    pub errors: usize,
    pub total_duration_ms: u64,
    pub avg_duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdaptiveOptimization {
    pub kind: &'static str,
    pub severity: &'static str,
    pub summary: String,
    pub action: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct OtelReport {
    pub spans_buffered: usize,
    pub total_spans_ingested: u64,
    pub metrics_ingested: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_cache_write_tokens: u64,
    pub error_spans: usize,
    pub models: Vec<ModelStats>,
    pub tools: Vec<ToolStats>,
    pub metric_totals: BTreeMap<String, f64>,
    pub optimizations: Vec<AdaptiveOptimization>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct IngestResult {
    pub accepted: usize,
}

#[derive(Debug, Default)]
pub struct OtelStore {
    spans: VecDeque<SpanRecord>,
    total_spans_ingested: u64,
    metrics_ingested: u64,
    metric_totals: BTreeMap<String, f64>,
}

impl OtelStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_span(&mut self, span: SpanRecord) {
        if self.spans.len() >= MAX_SPANS {
            self.spans.pop_front();
        }
        self.spans.push_back(span);
        self.total_spans_ingested = self.total_spans_ingested.saturating_add(1);
    }

    /// Parse OTLP/HTTP JSON `resourceSpans[].scopeSpans[].spans[]`, keeping only privacy-safe metadata.
    pub fn ingest_traces(&mut self, payload: &Value) -> IngestResult {
        let mut accepted = 0usize;
        let Some(resource_spans) = payload.get("resourceSpans").and_then(Value::as_array) else {
            return IngestResult { accepted };
        };
        for rs in resource_spans {
            let service = rs
                .get("resource")
                .and_then(|r| r.get("attributes"))
                .and_then(Value::as_array)
                .and_then(|attrs| find_str_attr(attrs, &["service.name"]))
                .unwrap_or_default()
                .to_ascii_lowercase();
            let Some(scope_spans) = rs.get("scopeSpans").and_then(Value::as_array) else {
                continue;
            };
            for ss in scope_spans {
                let Some(spans) = ss.get("spans").and_then(Value::as_array) else {
                    continue;
                };
                for sp in spans {
                    let attrs = sp.get("attributes").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                    let start_ns = sp.get("startTimeUnixNano").and_then(parse_u64_strict).unwrap_or(0);
                    let end_ns = sp.get("endTimeUnixNano").and_then(parse_u64_strict).unwrap_or(start_ns);
                    let duration_ms = end_ns.saturating_sub(start_ns) / 1_000_000;
                    let is_error = is_error_status(sp.get("status"));

                    let model = find_str_attr(attrs, &["gen_ai.response.model", "gen_ai.request.model", "model"])
                        .map(|s| truncate_safe(&s, 80));
                    let tool = find_str_attr(attrs, &["gen_ai.tool.name", "tool.name", "tool_name"])
                        .map(|s| truncate_safe(&s, 64));

                    let raw_input = find_u64_attr_opt(attrs, &[
                        "gen_ai.usage.input_tokens",
                        "gen_ai.usage.prompt_tokens",
                        "input_tokens",
                    ]);
                    let raw_output = find_u64_attr_opt(attrs, &[
                        "gen_ai.usage.output_tokens",
                        "gen_ai.usage.completion_tokens",
                        "output_tokens",
                    ]);
                    let raw_cache_read = find_u64_attr_opt(attrs, &[
                        "gen_ai.usage.cache_read_input_tokens",
                        "gen_ai.usage.cache_read.input_tokens",
                        "gen_ai.usage.cached_tokens",
                        "cache_read_tokens",
                    ]);
                    let raw_cache_write = find_u64_attr_opt(attrs, &[
                        "gen_ai.usage.cache_creation_input_tokens",
                        "gen_ai.usage.cache_creation.input_tokens",
                        "gen_ai.usage.cache_write_tokens",
                        "cache_creation_tokens",
                        "cache_write_tokens",
                    ]);

                    let has_usage = raw_input.is_some()
                        || raw_output.is_some()
                        || raw_cache_read.is_some()
                        || raw_cache_write.is_some();

                    let cache_read_tokens = raw_cache_read.unwrap_or(0);
                    let cache_write_tokens = raw_cache_write.unwrap_or(0);
                    // Normalize uncached input: Codex / OpenAI-style `input_tokens` includes `cached_tokens`,
                    // while Anthropic / Claude Code `gen_ai.usage.input_tokens` is uncached only.
                    let input_includes_cached = service.contains("codex")
                        || has_attr_key(attrs, "gen_ai.usage.cached_tokens");
                    let input_tokens = if input_includes_cached {
                        raw_input.unwrap_or(0).saturating_sub(cache_read_tokens)
                    } else {
                        raw_input.unwrap_or(0)
                    };
                    let output_tokens = raw_output.unwrap_or(0);

                    self.push_span(SpanRecord {
                        model,
                        tool,
                        input_tokens,
                        output_tokens,
                        cache_read_tokens,
                        cache_write_tokens,
                        has_usage,
                        duration_ms,
                        is_error,
                    });
                    accepted += 1;
                }
            }
        }
        IngestResult { accepted }
    }

    /// Parse OTLP/HTTP JSON `resourceMetrics[].scopeMetrics[].metrics[]` numeric data points.
    /// Respects aggregation temporality: delta (`1`) accumulates; cumulative (`2`) and gauges replace.
    pub fn ingest_metrics(&mut self, payload: &Value) -> IngestResult {
        let mut accepted = 0usize;
        let Some(resource_metrics) = payload.get("resourceMetrics").and_then(Value::as_array) else {
            return IngestResult { accepted };
        };
        for rm in resource_metrics {
            let Some(scope_metrics) = rm.get("scopeMetrics").and_then(Value::as_array) else {
                continue;
            };
            for sm in scope_metrics {
                let Some(metrics) = sm.get("metrics").and_then(Value::as_array) else {
                    continue;
                };
                for m in metrics {
                    let raw_name = m.get("name").and_then(Value::as_str).unwrap_or("");
                    if !is_allowed_metric_name(raw_name) {
                        continue;
                    }
                    let key = truncate_safe(raw_name, 80);

                    let mut metric_val: Option<f64> = None;
                    let mut is_delta = false;

                    if let Some(sum) = m.get("sum") {
                        is_delta = parse_temporality(sum.get("aggregationTemporality")) == Some(1);
                        if let Some(points) = sum.get("dataPoints").and_then(Value::as_array) {
                            metric_val = aggregate_points(points, is_delta);
                        }
                    } else if let Some(gauge) = m.get("gauge") {
                        is_delta = false;
                        if let Some(points) = gauge.get("dataPoints").and_then(Value::as_array) {
                            // Gauge is a snapshot; keep the latest finite sample.
                            metric_val = points
                                .iter()
                                .rev()
                                .find_map(|pt| parse_f64_any(pt.get("asDouble").or_else(|| pt.get("asInt"))))
                                .filter(|v| v.is_finite());
                        }
                    } else if let Some(hist) = m.get("histogram") {
                        is_delta = parse_temporality(hist.get("aggregationTemporality")) == Some(1);
                        if let Some(points) = hist.get("dataPoints").and_then(Value::as_array) {
                            metric_val = aggregate_histogram_sum(points, is_delta);
                        }
                    }

                    if let Some(val) = metric_val.filter(|v| v.is_finite()) {
                        let can_insert = self.metric_totals.contains_key(&key) || self.metric_totals.len() < MAX_METRIC_KEYS;
                        if can_insert {
                            if is_delta {
                                let prev = self.metric_totals.get(&key).copied().unwrap_or(0.0);
                                let next = prev + val;
                                if next.is_finite() {
                                    self.metric_totals.insert(key, next);
                                    self.metrics_ingested = self.metrics_ingested.saturating_add(1);
                                    accepted += 1;
                                }
                            } else {
                                self.metric_totals.insert(key, val);
                                self.metrics_ingested = self.metrics_ingested.saturating_add(1);
                                accepted += 1;
                            }
                        }
                    }
                }
            }
        }
        IngestResult { accepted }
    }

    pub fn report(&self) -> OtelReport {
        #[derive(Default)]
        struct ModelAcc {
            spans: usize,
            usage_spans: usize,
            input_tokens: u64,
            output_tokens: u64,
            cache_read_tokens: u64,
            cache_write_tokens: u64,
            usage_duration_ms: u64,
            total_ms: u64,
            errors: usize,
        }

        let mut total_input = 0u64;
        let mut total_output = 0u64;
        let mut total_cache_read = 0u64;
        let mut total_cache_write = 0u64;
        let mut error_spans = 0usize;

        let mut model_map: BTreeMap<String, ModelAcc> = BTreeMap::new();
        let mut tool_map: BTreeMap<String, (usize, usize, u64)> = BTreeMap::new();

        for sp in &self.spans {
            total_input = total_input.saturating_add(sp.input_tokens);
            total_output = total_output.saturating_add(sp.output_tokens);
            total_cache_read = total_cache_read.saturating_add(sp.cache_read_tokens);
            total_cache_write = total_cache_write.saturating_add(sp.cache_write_tokens);
            if sp.is_error {
                error_spans += 1;
            }
            if let Some(ref model) = sp.model {
                let e = model_map.entry(model.clone()).or_default();
                e.spans += 1;
                e.total_ms = e.total_ms.saturating_add(sp.duration_ms);
                if sp.has_usage {
                    e.usage_spans += 1;
                    e.input_tokens = e.input_tokens.saturating_add(sp.input_tokens);
                    e.output_tokens = e.output_tokens.saturating_add(sp.output_tokens);
                    e.cache_read_tokens = e.cache_read_tokens.saturating_add(sp.cache_read_tokens);
                    e.cache_write_tokens = e.cache_write_tokens.saturating_add(sp.cache_write_tokens);
                    e.usage_duration_ms = e.usage_duration_ms.saturating_add(sp.duration_ms);
                }
                if sp.is_error {
                    e.errors += 1;
                }
            }
            if let Some(ref tool) = sp.tool {
                let e = tool_map.entry(tool.clone()).or_insert((0, 0, 0));
                e.0 += 1;
                if sp.is_error {
                    e.1 += 1;
                }
                e.2 = e.2.saturating_add(sp.duration_ms);
            }
        }

        let mut models: Vec<ModelStats> = model_map
            .into_iter()
            .map(|(model, acc)| ModelStats {
                model,
                spans: acc.spans,
                usage_spans: acc.usage_spans,
                input_tokens: acc.input_tokens,
                output_tokens: acc.output_tokens,
                cache_read_tokens: acc.cache_read_tokens,
                cache_write_tokens: acc.cache_write_tokens,
                avg_duration_ms: if acc.spans > 0 { acc.total_ms / acc.spans as u64 } else { 0 },
                errors: acc.errors,
            })
            .collect();
        models.sort_by(|a, b| b.spans.cmp(&a.spans).then_with(|| a.model.cmp(&b.model)));

        let mut all_tools: Vec<ToolStats> = tool_map
            .into_iter()
            .map(|(name, (calls, errors, total_duration_ms))| ToolStats {
                name,
                calls,
                errors,
                total_duration_ms,
                avg_duration_ms: if calls > 0 { total_duration_ms / calls as u64 } else { 0 },
            })
            .collect();
        all_tools.sort_by(|a, b| b.total_duration_ms.cmp(&a.total_duration_ms).then_with(|| b.calls.cmp(&a.calls)));
        let total_tool_ms: u64 = all_tools.iter().map(|t| t.total_duration_ms).sum();

        let mut optimizations = Vec::new();

        // 1. Frontier model used on short, fast turns (qualified by spans carrying usage).
        for m in &models {
            if is_frontier_model(&m.model) && m.usage_spans >= 5 {
                let avg_out = m.output_tokens / m.usage_spans as u64;
                if avg_out < 250 && m.avg_duration_ms < 15_000 {
                    optimizations.push(AdaptiveOptimization {
                        kind: "frontier-on-short-turns",
                        severity: "warn",
                        summary: format!(
                            "{} handled {} short spans with usage (avg {} out tok, {} ms).",
                            m.model, m.usage_spans, avg_out, m.avg_duration_ms
                        ),
                        action: "Route quick edits and lookups to a smaller tier with `trio route` to reduce latency and spend.".to_string(),
                    });
                }
            }
        }

        // 2. Repeated tool failures (>= 3 errors), evaluated across ALL tools before top-10 truncation.
        for t in &all_tools {
            if t.errors >= 3 {
                optimizations.push(AdaptiveOptimization {
                    kind: "repeated-tool-failure",
                    severity: "warn",
                    summary: format!("Tool `{}` failed {} of {} calls.", t.name, t.errors, t.calls),
                    action: format!("Add a deterministic preflight or wrapper script for `{}` so agents stop retrying broken calls.", t.name),
                });
            }
        }

        // 3. Tool latency hotspot (>= 40% of total tool time).
        if total_tool_ms >= 10_000 {
            for t in &all_tools {
                if t.calls >= 2 && (t.total_duration_ms as f64 / total_tool_ms as f64) >= 0.40 {
                    let pct = (t.total_duration_ms as f64 * 100.0 / total_tool_ms as f64).round() as u64;
                    optimizations.push(AdaptiveOptimization {
                        kind: "tool-latency-hotspot",
                        severity: "info",
                        summary: format!(
                            "Tool `{}` accounts for {}% of live tool time ({} ms across {} calls).",
                            t.name, pct, t.total_duration_ms, t.calls
                        ),
                        action: format!("Cache, narrow scope, or run targeted subsets for `{}`.", t.name),
                    });
                }
            }
        }

        // 4. Low live prompt cache hit ratio (< 30% on > 10k prompt tokens).
        let total_prompt = total_input.saturating_add(total_cache_read).saturating_add(total_cache_write);
        if total_prompt > 10_000 {
            let hit = total_cache_read as f64 / total_prompt as f64;
            if hit < 0.30 {
                let pct = (hit * 100.0).round() as u64;
                optimizations.push(AdaptiveOptimization {
                    kind: "low-live-cache-hit",
                    severity: "warn",
                    summary: format!(
                        "Live OTLP prompt cache hit ratio is {}% across {} prompt tokens.",
                        pct, total_prompt
                    ),
                    action: "Stabilize system/context prefixes and enable `auto_context = true` to avoid busting the prompt cache.".to_string(),
                });
            }
        }

        all_tools.truncate(10);

        OtelReport {
            spans_buffered: self.spans.len(),
            total_spans_ingested: self.total_spans_ingested,
            metrics_ingested: self.metrics_ingested,
            total_input_tokens: total_input,
            total_output_tokens: total_output,
            total_cache_read_tokens: total_cache_read,
            total_cache_write_tokens: total_cache_write,
            error_spans,
            models,
            tools: all_tools,
            metric_totals: self.metric_totals.clone(),
            optimizations,
        }
    }
}

/// Export `.trio/room.jsonl` `Body::RunFinished` events as an OTLP/HTTP JSON `resourceSpans` payload.
pub fn export_room_otlp(room_root: &Path) -> Result<Value, String> {
    let ledger = room_root.join(".trio").join("room.jsonl");
    let events = crate::spend::read_ledger_events(&ledger)?.unwrap_or_default();
    let mut spans = Vec::new();
    for (idx, ev) in events.iter().enumerate() {
        if let Body::RunFinished { agent, exit, secs, cost, tokens, .. } = &ev.body {
            // Ledger timestamp records completion; subtract run duration to obtain start time.
            let end_ns = parse_ledger_timestamp_ns(&ev.at).unwrap_or(0);
            let dur_ns = secs.saturating_mul(1_000_000_000);
            let start_ns = end_ns.saturating_sub(dur_ns);
            let (trace_id, span_id) = deterministic_ids(&ev.id, agent, idx);

            let mut attrs = vec![
                json!({"key": "gen_ai.operation.name", "value": {"stringValue": "agent_run"}}),
                json!({"key": "gen_ai.agent.name", "value": {"stringValue": agent}}),
                json!({"key": "trio.exit_code", "value": {"intValue": exit.to_string()}}),
            ];
            if let Some(c) = cost {
                attrs.push(json!({"key": "gen_ai.usage.cost_usd", "value": {"doubleValue": c}}));
            }
            if let Some(t) = tokens {
                if let Some(v) = t.input {
                    attrs.push(json!({"key": "gen_ai.usage.input_tokens", "value": {"intValue": v.to_string()}}));
                }
                if let Some(v) = t.output {
                    attrs.push(json!({"key": "gen_ai.usage.output_tokens", "value": {"intValue": v.to_string()}}));
                }
                if let Some(v) = t.cache_read {
                    attrs.push(json!({"key": "gen_ai.usage.cache_read_input_tokens", "value": {"intValue": v.to_string()}}));
                }
                if let Some(v) = t.cache_write {
                    attrs.push(json!({"key": "gen_ai.usage.cache_creation_input_tokens", "value": {"intValue": v.to_string()}}));
                }
            }
            let status_code = if *exit == 0 { 1 } else { 2 };
            spans.push(json!({
                "traceId": trace_id,
                "spanId": span_id,
                "name": format!("trio.run.{agent}"),
                "startTimeUnixNano": start_ns.to_string(),
                "endTimeUnixNano": end_ns.to_string(),
                "attributes": attrs,
                "status": { "code": status_code },
            }));
        }
    }
    Ok(json!({
        "resourceSpans": [{
            "resource": {
                "attributes": [
                    {"key": "service.name", "value": {"stringValue": "trio"}}
                ]
            },
            "scopeSpans": [{
                "scope": {"name": "trio.ledger", "version": env!("CARGO_PKG_VERSION")},
                "spans": spans
            }]
        }]
    }))
}

/// CLI entrypoint: `trio otel [room-dir] [--export] [--json]`.
pub fn cmd(args: &[String]) -> Result<(), String> {
    let mut room_dir: Option<PathBuf> = None;
    let mut do_export = false;
    let mut as_json = false;
    for a in args {
        match a.as_str() {
            "--export" => do_export = true,
            "--json" => as_json = true,
            s if s.starts_with('-') => return Err(format!("unknown flag: {s}")),
            s => {
                if room_dir.is_some() {
                    return Err("usage: trio otel [room-dir] [--export] [--json]".into());
                }
                room_dir = Some(PathBuf::from(s));
            }
        }
    }
    let root = room_dir.unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    // Handle offline export before reading live server metadata.
    if do_export {
        let payload = export_room_otlp(&root)?;
        let out = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
        println!("{out}");
        return Ok(());
    }

    let port = read_server_port(&root).unwrap_or(8964);
    let endpoint = format!("http://127.0.0.1:{port}");
    let info = json!({
        "endpoint": endpoint,
        "header_name": OTEL_HEADER,
        "traces_url": format!("{endpoint}/v1/traces"),
        "metrics_url": format!("{endpoint}/v1/metrics"),
        "report_url": format!("{endpoint}/api/otel"),
        "claude_code_env": {
            "CLAUDE_CODE_ENABLE_TELEMETRY": "1",
            "OTEL_METRICS_EXPORTER": "otlp",
            "OTEL_LOGS_EXPORTER": "otlp",
            "OTEL_TRACES_EXPORTER": "otlp",
            "OTEL_EXPORTER_OTLP_PROTOCOL": "http/json",
            "OTEL_EXPORTER_OTLP_ENDPOINT": endpoint,
            "OTEL_EXPORTER_OTLP_HEADERS": format!("{OTEL_HEADER}=<server-token>"),
        },
        "codex_config_toml": format!(
            "[otel]\ntrace_exporter = {{ otlp-http = {{ endpoint = \"{endpoint}/v1/traces\", protocol = \"json\", headers = {{ \"{OTEL_HEADER}\" = \"<server-token>\" }} }} }}\nmetrics_exporter = {{ otlp-http = {{ endpoint = \"{endpoint}/v1/metrics\", protocol = \"json\", headers = {{ \"{OTEL_HEADER}\" = \"<server-token>\" }} }} }}"
        )
    });
    if as_json {
        println!("{}", serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?);
    } else {
        println!("Trio OTLP/HTTP JSON receiver");
        println!("  Traces:  {endpoint}/v1/traces");
        println!("  Metrics: {endpoint}/v1/metrics");
        println!("  Report:  {endpoint}/api/otel");
        println!("  Header:  {OTEL_HEADER}: <server-token>");
        println!();
        println!("Claude Code (bash):");
        println!("  export CLAUDE_CODE_ENABLE_TELEMETRY=1");
        println!("  export OTEL_METRICS_EXPORTER=otlp OTEL_TRACES_EXPORTER=otlp OTEL_LOGS_EXPORTER=otlp");
        println!("  export OTEL_EXPORTER_OTLP_PROTOCOL=http/json");
        println!("  export OTEL_EXPORTER_OTLP_ENDPOINT={endpoint}");
        println!("  export OTEL_EXPORTER_OTLP_HEADERS={OTEL_HEADER}=<server-token>");
        println!();
        println!("Claude Code (PowerShell):");
        println!("  $env:CLAUDE_CODE_ENABLE_TELEMETRY = \"1\"");
        println!("  $env:OTEL_METRICS_EXPORTER = \"otlp\"; $env:OTEL_TRACES_EXPORTER = \"otlp\"; $env:OTEL_LOGS_EXPORTER = \"otlp\"");
        println!("  $env:OTEL_EXPORTER_OTLP_PROTOCOL = \"http/json\"");
        println!("  $env:OTEL_EXPORTER_OTLP_ENDPOINT = \"{endpoint}\"");
        println!("  $env:OTEL_EXPORTER_OTLP_HEADERS = \"{OTEL_HEADER}=<server-token>\"");
        println!();
        println!("Codex (~/.codex/config.toml):");
        println!("  [otel]");
        println!("  trace_exporter = {{ otlp-http = {{ endpoint = \"{endpoint}/v1/traces\", protocol = \"json\", headers = {{ \"{OTEL_HEADER}\" = \"<server-token>\" }} }} }}");
        println!("  metrics_exporter = {{ otlp-http = {{ endpoint = \"{endpoint}/v1/metrics\", protocol = \"json\", headers = {{ \"{OTEL_HEADER}\" = \"<server-token>\" }} }} }}");
        println!();
        println!("Export room ledger as OTLP JSON:");
        println!("  trio otel {} --export", root.display());
    }
    Ok(())
}

fn read_server_port(root: &Path) -> Option<u16> {
    let path = crate::hook::server_info_path(root);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_SERVER_INFO_BYTES {
        return None;
    }
    let f = std::fs::File::open(&path).ok()?;
    let mut raw = String::new();
    f.take(MAX_SERVER_INFO_BYTES).read_to_string(&mut raw).ok()?;
    let info: crate::hook::ServerInfo = serde_json::from_str(&raw).ok()?;
    Some(info.port)
}

fn is_allowed_metric_name(name: &str) -> bool {
    !name.is_empty() && ALLOWED_METRIC_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn is_frontier_model(model: &str) -> bool {
    let m = model.to_ascii_lowercase();
    ["opus", "sonnet", "gpt-5", "o3", "o4", "gemini-2.5-pro", "-pro"]
        .iter()
        .any(|needle| m.contains(needle))
}

fn is_error_status(status: Option<&Value>) -> bool {
    let Some(code) = status.and_then(|s| s.get("code")) else {
        return false;
    };
    match code {
        Value::Number(n) => n.as_u64() == Some(2),
        Value::String(s) => s.eq_ignore_ascii_case("STATUS_CODE_ERROR") || s == "2",
        _ => false,
    }
}

fn has_attr_key(attrs: &[Value], key: &str) -> bool {
    attrs.iter().any(|a| a.get("key").and_then(Value::as_str) == Some(key))
}

fn find_str_attr(attrs: &[Value], keys: &[&str]) -> Option<String> {
    for want in keys {
        for a in attrs {
            if a.get("key").and_then(Value::as_str) == Some(*want)
                && let Some(s) = a.get("value").and_then(|v| v.get("stringValue")).and_then(Value::as_str)
                && !s.is_empty()
            {
                return Some(s.to_string());
            }
        }
    }
    None
}

fn find_u64_attr_opt(attrs: &[Value], keys: &[&str]) -> Option<u64> {
    for want in keys {
        for a in attrs {
            if a.get("key").and_then(Value::as_str) == Some(*want)
                && let Some(v) = a.get("value")
                && let Some(n) = v
                    .get("intValue")
                    .or_else(|| v.get("doubleValue"))
                    .and_then(parse_u64_strict)
            {
                return Some(n);
            }
        }
    }
    None
}

/// Strictly parse non-negative integer counts inside `u64` range (never saturating floats).
fn parse_u64_strict(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_f64_any(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse::<f64>().ok(),
        _ => None,
    }
}

fn parse_temporality(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) if s.eq_ignore_ascii_case("AGGREGATION_TEMPORALITY_DELTA") || s == "1" => Some(1),
        Value::String(s) if s.eq_ignore_ascii_case("AGGREGATION_TEMPORALITY_CUMULATIVE") || s == "2" => Some(2),
        _ => None,
    }
}

fn aggregate_points(points: &[Value], is_delta: bool) -> Option<f64> {
    if is_delta {
        let mut total = 0.0f64;
        let mut saw = false;
        for pt in points {
            if let Some(n) = parse_f64_any(pt.get("asDouble").or_else(|| pt.get("asInt"))) {
                let next = total + n;
                if !next.is_finite() {
                    return None;
                }
                total = next;
                saw = true;
            }
        }
        saw.then_some(total)
    } else {
        points
            .iter()
            .rev()
            .find_map(|pt| parse_f64_any(pt.get("asDouble").or_else(|| pt.get("asInt"))))
            .filter(|v| v.is_finite())
    }
}

fn aggregate_histogram_sum(points: &[Value], is_delta: bool) -> Option<f64> {
    if is_delta {
        let mut total = 0.0f64;
        let mut saw = false;
        for pt in points {
            if let Some(n) = parse_f64_any(pt.get("sum")) {
                let next = total + n;
                if !next.is_finite() {
                    return None;
                }
                total = next;
                saw = true;
            }
        }
        saw.then_some(total)
    } else {
        points
            .iter()
            .rev()
            .find_map(|pt| parse_f64_any(pt.get("sum")))
            .filter(|v| v.is_finite())
    }
}

fn truncate_safe(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

fn fnv1a_64(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed ^ 0xcbf29ce484222325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    if h == 0 { 1 } else { h }
}

fn deterministic_ids(event_id: &str, agent: &str, idx: usize) -> (String, String) {
    let key = format!("{event_id}:{agent}:{idx}");
    let hi = fnv1a_64(0x9e3779b97f4a7c15, key.as_bytes());
    let lo = fnv1a_64(0x517cc1b727220a95, key.as_bytes());
    let span = fnv1a_64(0x6c62272e07bb0142, key.as_bytes());
    (format!("{hi:016x}{lo:016x}"), format!("{span:016x}"))
}

/// Parse ledger timestamps: both RFC3339 (`YYYY-MM-DDTHH:MM:SS(.frac)?(Z|±HH:MM)`)
/// and legacy Trio local format (`YYYY-MM-DDTHH:MM`).
fn parse_ledger_timestamp_ns(ts: &str) -> Option<u64> {
    if ts.len() < 16 {
        return None;
    }
    let y: i64 = ts.get(0..4)?.parse().ok()?;
    let m: i64 = ts.get(5..7)?.parse().ok()?;
    let d: i64 = ts.get(8..10)?.parse().ok()?;
    let hh: i64 = ts.get(11..13)?.parse().ok()?;
    let mm: i64 = ts.get(14..16)?.parse().ok()?;
    let (ss, rest) = if ts.len() >= 19 && ts.as_bytes().get(16) == Some(&b':') {
        (ts.get(17..19)?.parse::<i64>().ok()?, &ts[19..])
    } else {
        (0, &ts[16..])
    };
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    let mut frac_ns = 0u64;
    let tz_part = if let Some(after_dot) = rest.strip_prefix('.') {
        let digits_end = after_dot.find(|c: char| !c.is_ascii_digit()).unwrap_or(after_dot.len());
        let frac = &after_dot[..digits_end];
        let mut scale = 100_000_000u64;
        for b in frac.bytes().take(9) {
            frac_ns = frac_ns.saturating_add(u64::from(b - b'0') * scale);
            scale /= 10;
        }
        &after_dot[digits_end..]
    } else {
        rest
    };

    let offset_secs: i64 = if tz_part.is_empty() || tz_part.eq_ignore_ascii_case("z") {
        0
    } else if (tz_part.starts_with('+') || tz_part.starts_with('-')) && tz_part.len() >= 6 {
        let sign = if tz_part.starts_with('+') { 1i64 } else { -1i64 };
        let oh: i64 = tz_part.get(1..3)?.parse().ok()?;
        let om: i64 = tz_part.get(4..6)?.parse().ok()?;
        sign * (oh * 3600 + om * 60)
    } else {
        0
    };

    let days = days_from_civil(y, m as u32, d as u32);
    if days < 0 {
        return None;
    }
    let local_secs = days
        .checked_mul(86_400)?
        .checked_add(hh * 3_600 + mm * 60 + ss)?;
    let utc_secs = local_secs.checked_sub(offset_secs)?;
    if utc_secs < 0 {
        return None;
    }
    Some((utc_secs as u64).saturating_mul(1_000_000_000).saturating_add(frac_ns))
}

/// Howard Hinnant's civil-to-days conversion relative to 1970-01-01.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(m) + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;
    use crate::source::append;

    #[test]
    fn ingest_traces_drops_content_and_bounds_ring() {
        let mut store = OtelStore::new();
        let payload = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{"key": "service.name", "value": {"stringValue": "private-workspace-name"}}]
                },
                "scopeSpans": [{
                    "spans": [{
                        "name": "SECRET_SPAN_NAME",
                        "startTimeUnixNano": "1000000000",
                        "endTimeUnixNano": "2500000000",
                        "attributes": [
                            {"key": "gen_ai.request.model", "value": {"stringValue": "claude-opus-4"}},
                            {"key": "gen_ai.tool.name", "value": {"stringValue": "bash"}},
                            {"key": "gen_ai.usage.input_tokens", "value": {"intValue": "500"}},
                            {"key": "gen_ai.usage.output_tokens", "value": {"intValue": "120"}},
                            {"key": "gen_ai.usage.cache_creation_tokens", "value": {"intValue": "200"}},
                            {"key": "gen_ai.prompt", "value": {"stringValue": "SECRET_PROMPT_SHOULD_DROP"}},
                            {"key": "gen_ai.completion", "value": {"stringValue": "SECRET_OUTPUT_SHOULD_DROP"}}
                        ],
                        "status": {"code": 2}
                    }]
                }]
            }]
        });
        let res = store.ingest_traces(&payload);
        assert_eq!(res.accepted, 1);
        let report = store.report();
        assert_eq!(report.spans_buffered, 1);
        assert_eq!(report.error_spans, 1);
        assert_eq!(report.total_input_tokens, 500);
        assert_eq!(report.total_output_tokens, 120);
        let serialized = serde_json::to_string(&report).unwrap();
        assert!(!serialized.contains("SECRET_PROMPT_SHOULD_DROP"));
        assert!(!serialized.contains("SECRET_OUTPUT_SHOULD_DROP"));
        assert!(!serialized.contains("SECRET_SPAN_NAME"));
        assert!(!serialized.contains("private-workspace-name"));

        for _ in 0..520 {
            store.ingest_traces(&payload);
        }
        assert_eq!(store.report().spans_buffered, MAX_SPANS);
    }

    #[test]
    fn codex_cached_tokens_normalized_and_cache_creation_supported() {
        let mut store = OtelStore::new();
        let payload = json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{"key": "service.name", "value": {"stringValue": "codex"}}]
                },
                "scopeSpans": [{
                    "spans": [{
                        "name": "codex.turn",
                        "attributes": [
                            {"key": "gen_ai.usage.input_tokens", "value": {"intValue": "12000"}},
                            {"key": "gen_ai.usage.cached_tokens", "value": {"intValue": "4000"}}
                        ]
                    }]
                }]
            }]
        });
        store.ingest_traces(&payload);
        let r = store.report();
        assert_eq!(r.total_input_tokens, 8000);
        assert_eq!(r.total_cache_read_tokens, 4000);
        // 4000 / (8000 + 4000) = 33.3% >= 30%, so no false low-live-cache-hit warning.
        assert!(!r.optimizations.iter().any(|o| o.kind == "low-live-cache-hit"));
    }

    #[test]
    fn metrics_respect_temporality_allowlist_and_overflow() {
        let mut store = OtelStore::new();
        let payload = json!({
            "resourceMetrics": [{
                "scopeMetrics": [{
                    "metrics": [
                        {
                            "name": "claude_code.token.usage",
                            "sum": {
                                "aggregationTemporality": 2,
                                "dataPoints": [{"asDouble": 10.0}]
                            }
                        },
                        {
                            "name": "private.repo.secret.counter",
                            "sum": {
                                "aggregationTemporality": 1,
                                "dataPoints": [{"asDouble": 99.0}]
                            }
                        },
                        {
                            "name": "gen_ai.overflow.test",
                            "sum": {
                                "aggregationTemporality": 1,
                                "dataPoints": [{"asDouble": 1e308}, {"asDouble": 1e308}]
                            }
                        }
                    ]
                }]
            }]
        });
        store.ingest_metrics(&payload);
        let payload2 = json!({
            "resourceMetrics": [{
                "scopeMetrics": [{
                    "metrics": [{
                        "name": "claude_code.token.usage",
                        "sum": {
                            "aggregationTemporality": 2,
                            "dataPoints": [{"asDouble": 15.0}]
                        }
                    }]
                }]
            }]
        });
        store.ingest_metrics(&payload2);
        let r = store.report();
        assert_eq!(r.metric_totals.get("claude_code.token.usage").copied(), Some(15.0));
        assert!(!r.metric_totals.contains_key("private.repo.secret.counter"));
        assert!(!r.metric_totals.contains_key("gen_ai.overflow.test"));
    }

    #[test]
    fn adaptive_optimizations_trigger_and_detect_hidden_failures() {
        let mut store = OtelStore::new();
        for _ in 0..5 {
            store.push_span(SpanRecord {
                model: Some("claude-opus-4".into()),
                tool: Some("cargo-test".into()),
                input_tokens: 3000,
                output_tokens: 100,
                cache_read_tokens: 500,
                cache_write_tokens: 1000,
                has_usage: true,
                duration_ms: 4000,
                is_error: true,
            });
        }
        // Add 10 slower tools so the failing tool would be pushed past top-10 if checked after truncation.
        for i in 0..10 {
            store.push_span(SpanRecord {
                model: None,
                tool: Some(format!("slow-{i}")),
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                has_usage: false,
                duration_ms: 500,
                is_error: false,
            });
        }
        for _ in 0..3 {
            store.push_span(SpanRecord {
                model: None,
                tool: Some("fast-broken".into()),
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_write_tokens: 0,
                has_usage: false,
                duration_ms: 1,
                is_error: true,
            });
        }
        let report = store.report();
        let kinds: Vec<&str> = report.optimizations.iter().map(|o| o.kind).collect();
        assert!(kinds.contains(&"frontier-on-short-turns"), "got {kinds:?}");
        assert!(kinds.contains(&"repeated-tool-failure"), "got {kinds:?}");
        assert!(kinds.contains(&"tool-latency-hotspot"), "got {kinds:?}");
        assert!(kinds.contains(&"low-live-cache-hit"), "got {kinds:?}");
        assert!(report.optimizations.iter().any(|o| o.summary.contains("fast-broken")));
    }

    #[test]
    fn oversized_json_int_is_rejected() {
        let oversized: Value = serde_json::from_str("18446744073709551616").unwrap();
        assert_eq!(parse_u64_strict(&oversized), None);
    }

    #[test]
    fn export_room_otlp_includes_ids_and_legacy_timestamps() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("trio-otel-exp-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(root.join(".trio")).unwrap();
        let ledger = root.join(".trio").join("room.jsonl");
        append(
            &ledger,
            &Event {
                id: "e1".into(),
                at: "2026-12-18T12:00".into(),
                from: "claude".into(),
                body: Body::RunFinished {
                    agent: "claude".into(),
                    exit: 0,
                    secs: 12,
                    cost: Some(0.42),
                    tokens: Some(crate::usage::Tokens {
                        input: Some(1200),
                        output: Some(300),
                        cache_read: Some(800),
                        cache_write: Some(200),
                        cache_write_1h: None,
                        cache_write_5m: None,
                        context: None,
                        window: None,
                    }),
                    totals: None,
                },
            },
        )
        .unwrap();
        let payload = export_room_otlp(&root).unwrap();
        let spans = payload["resourceSpans"][0]["scopeSpans"][0]["spans"].as_array().unwrap();
        assert_eq!(spans.len(), 1);
        let sp = &spans[0];
        assert_eq!(sp["name"], "trio.run.claude");
        assert_eq!(sp["traceId"].as_str().unwrap().len(), 32);
        assert_eq!(sp["spanId"].as_str().unwrap().len(), 16);
        let start_ns: u64 = sp["startTimeUnixNano"].as_str().unwrap().parse().unwrap();
        let end_ns: u64 = sp["endTimeUnixNano"].as_str().unwrap().parse().unwrap();
        assert!(start_ns > 1_700_000_000_000_000_000, "unexpected epoch start: {start_ns}");
        assert_eq!(end_ns - start_ns, 12_000_000_000);
        let _ = std::fs::remove_dir_all(root);
    }
}
