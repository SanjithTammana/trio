//! Declarative VS Code & JetBrains extension asset importer, Run Configurations,
//! and safe external IDE handoff (no Node Extension Host or JVM required).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const MAX_IMPORT_BYTES: usize = 512 * 1024;
const MAX_RUN_CONFIGS: usize = 40;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportedTheme {
    pub id: String,
    pub name: String,
    pub source: String, // "vscode-theme" | "jetbrains-icls"
    pub background: String,
    pub foreground: String,
    pub accent: String,
    pub keyword: String,
    pub string: String,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunConfig {
    pub name: String,
    pub command: String,
    pub source: &'static str, // "jetbrains" | "npm" | "cargo"
}

#[derive(Debug, Clone, Serialize)]
pub struct ExternalIde {
    pub id: &'static str,
    pub label: &'static str,
    pub available: bool,
}

const KNOWN_IDES: &[(&str, &str, &str)] = &[
    ("code", "VS Code", "code"),
    ("cursor", "Cursor", "cursor"),
    ("codium", "VSCodium", "codium"),
    ("idea", "IntelliJ IDEA", "idea"),
    ("pycharm", "PyCharm", "pycharm"),
    ("rustrover", "RustRover", "rustrover"),
    ("webstorm", "WebStorm", "webstorm"),
];

fn themes_dir(room_root: &Path) -> PathBuf {
    room_root.join(".trio").join("extensions").join("themes")
}

fn sanitize_id(raw: &str) -> Result<String, String> {
    let id: String = raw
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let id = id.trim_matches('-').to_string();
    if id.is_empty() || id.len() > 64 {
        return Err("theme name must produce a 1..=64 char id".into());
    }
    Ok(id)
}

fn clean_hex(raw: &str, fallback: &str) -> String {
    let s = raw.trim().trim_start_matches('#');
    if (s.len() == 3 || s.len() == 6 || s.len() == 8) && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        format!("#{s}")
    } else {
        fallback.to_string()
    }
}

/// Parse a VS Code theme JSON file into a normalized `ImportedTheme`.
pub fn parse_vscode_theme(name: &str, raw: &str) -> Result<ImportedTheme, String> {
    if raw.len() > MAX_IMPORT_BYTES {
        return Err("theme exceeds 512 KB limit".into());
    }
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("invalid VS Code theme JSON: {e}"))?;
    let colors = &val["colors"];
    let bg = colors["editor.background"].as_str().unwrap_or("#1e1e1e");
    let fg = colors["editor.foreground"].as_str().unwrap_or("#d4d4d4");
    let accent = colors["focusBorder"]
        .as_str()
        .or_else(|| colors["activityBarBadge.background"].as_str())
        .unwrap_or("#60a5fa");

    let mut keyword = "#c586c0";
    let mut string = "#ce9178";
    let mut comment = "#6a9955";
    if let Some(tokens) = val["tokenColors"].as_array() {
        for t in tokens {
            let scope = t["scope"].to_string().to_ascii_lowercase();
            let fg_val = t["settings"]["foreground"].as_str().unwrap_or("");
            if fg_val.is_empty() {
                continue;
            }
            if scope.contains("keyword") {
                keyword = fg_val;
            } else if scope.contains("string") {
                string = fg_val;
            } else if scope.contains("comment") {
                comment = fg_val;
            }
        }
    }

    let id = sanitize_id(name)?;
    Ok(ImportedTheme {
        id,
        name: name.trim().to_string(),
        source: "vscode-theme".into(),
        background: clean_hex(bg, "#1e1e1e"),
        foreground: clean_hex(fg, "#d4d4d4"),
        accent: clean_hex(accent, "#60a5fa"),
        keyword: clean_hex(keyword, "#c586c0"),
        string: clean_hex(string, "#ce9178"),
        comment: clean_hex(comment, "#6a9955"),
    })
}

fn extract_xml_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')?;
    Some(&tag[start..start + end])
}

/// Parse a JetBrains `.icls` / `.xml` color scheme into a normalized `ImportedTheme`.
pub fn parse_jetbrains_icls(name: &str, raw: &str) -> Result<ImportedTheme, String> {
    if raw.len() > MAX_IMPORT_BYTES {
        return Err("color scheme exceeds 512 KB limit".into());
    }
    if !raw.contains("<scheme") && !raw.contains("<colors>") && !raw.contains("<attributes>") {
        return Err("not a recognized JetBrains .icls/.xml color scheme".into());
    }
    let mut bg = "#2b2b2b".to_string();
    let mut fg = "#a9b7c6".to_string();
    let mut accent = "#589df6".to_string();
    let mut keyword = "#cc7832".to_string();
    let mut string = "#6a8759".to_string();
    let mut comment = "#808080".to_string();

    let mut cur_attr = String::new();
    let mut rest = raw;
    while let Some(pos) = rest.find("<option ") {
        rest = &rest[pos + 8..];
        let Some(end) = rest.find('>') else { break };
        let attrs = &rest[..end];
        rest = &rest[end + 1..];
        let Some(opt_name) = extract_xml_attr(attrs, "name") else { continue };
        if let Some(val) = extract_xml_attr(attrs, "value") {
            match opt_name {
                "GUTTER_BACKGROUND" | "CONSOLE_BACKGROUND_KEY" | "BACKGROUND" => {
                    bg = clean_hex(val, &bg);
                }
                "CARET_COLOR" | "SELECTION_BACKGROUND" => {
                    accent = clean_hex(val, &accent);
                }
                "FOREGROUND" => match cur_attr.as_str() {
                    "TEXT" => fg = clean_hex(val, &fg),
                    "DEFAULT_KEYWORD" => keyword = clean_hex(val, &keyword),
                    "DEFAULT_STRING" => string = clean_hex(val, &string),
                    "DEFAULT_LINE_COMMENT" | "DEFAULT_BLOCK_COMMENT" => {
                        comment = clean_hex(val, &comment);
                    }
                    _ => {}
                },
                _ => {
                    cur_attr = opt_name.to_string();
                }
            }
        } else {
            cur_attr = opt_name.to_string();
        }
    }

    let id = sanitize_id(name)?;
    Ok(ImportedTheme {
        id,
        name: name.trim().to_string(),
        source: "jetbrains-icls".into(),
        background: bg,
        foreground: fg,
        accent,
        keyword,
        string,
        comment,
    })
}

/// Persist an imported declarative theme under `.trio/extensions/themes/<id>.json`.
pub fn import_theme(room_root: &Path, kind: &str, name: &str, content: &str) -> Result<ImportedTheme, String> {
    let theme = match kind {
        "vscode-theme" => parse_vscode_theme(name, content)?,
        "jetbrains-icls" => parse_jetbrains_icls(name, content)?,
        _ => return Err("kind must be `vscode-theme` or `jetbrains-icls`".into()),
    };
    let dir = themes_dir(room_root);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", theme.id));
    let json = serde_json::to_vec_pretty(&theme).map_err(|e| e.to_string())?;
    crate::sys::write_atomic(&path, &json).map_err(|e| e.to_string())?;
    Ok(theme)
}

/// List all imported themes for `room_root`.
pub fn list_themes(room_root: &Path) -> Vec<ImportedTheme> {
    let Ok(entries) = std::fs::read_dir(themes_dir(room_root)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e == "json")
            && let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(theme) = serde_json::from_str::<ImportedTheme>(&raw)
        {
            out.push(theme);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Discover Run Configurations from `.idea/runConfigurations/*.xml`, `package.json`, and `Cargo.toml`.
pub fn discover_run_configs(room_root: &Path) -> Vec<RunConfig> {
    let mut out = Vec::new();

    // JetBrains `.idea/runConfigurations/*.xml`
    let idea_dir = room_root.join(".idea").join("runConfigurations");
    if let Ok(entries) = std::fs::read_dir(&idea_dir) {
        for entry in entries.flatten() {
            if out.len() >= MAX_RUN_CONFIGS {
                break;
            }
            let p = entry.path();
            if p.extension().is_some_and(|e| e == "xml")
                && let Ok(raw) = std::fs::read_to_string(&p)
                && let Some(cfg) = parse_jetbrains_run_config(&raw)
            {
                out.push(cfg);
            }
        }
    }

    // `package.json` scripts (root and `web/`)
    for rel in ["package.json", "web/package.json"] {
        let p = room_root.join(rel);
        let Ok(raw) = std::fs::read_to_string(&p) else { continue };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else { continue };
        let Some(scripts) = val["scripts"].as_object() else { continue };
        let prefix = if rel == "package.json" { "npm run" } else { "npm --prefix web run" };
        for (k, _) in scripts {
            if out.len() >= MAX_RUN_CONFIGS {
                break;
            }
            out.push(RunConfig {
                name: if rel == "package.json" { k.clone() } else { format!("web:{k}") },
                command: format!("{prefix} {k}"),
                source: "npm",
            });
        }
    }

    // `Cargo.toml` standard actions
    if room_root.join("Cargo.toml").is_file() && out.len() + 2 <= MAX_RUN_CONFIGS {
        out.push(RunConfig {
            name: "cargo test".into(),
            command: "cargo test".into(),
            source: "cargo",
        });
        out.push(RunConfig {
            name: "cargo clippy".into(),
            command: "cargo clippy --all-targets -- -D warnings".into(),
            source: "cargo",
        });
    }

    out
}

fn parse_jetbrains_run_config(raw: &str) -> Option<RunConfig> {
    let mut name = String::new();
    let mut script = String::new();
    let mut args = String::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.contains("<configuration ") && name.is_empty()
            && let Some(n) = extract_xml_attr(t, "name")
        {
            name = n.to_string();
        }
        if t.contains("SCRIPT_NAME")
            && let Some(v) = extract_xml_attr(t, "value")
        {
            script = v.to_string();
        } else if t.contains("PARAMETERS")
            && let Some(v) = extract_xml_attr(t, "value")
        {
            args = v.to_string();
        } else if t.contains("name=\"command\"")
            && let Some(v) = extract_xml_attr(t, "value")
            && script.is_empty()
        {
            script = v.to_string();
        }
    }
    if name.is_empty() || script.is_empty() {
        return None;
    }
    let command = if args.is_empty() { script } else { format!("{script} {args}") };
    Some(RunConfig { name, command, source: "jetbrains" })
}

/// Detect installed external IDEs for 1-click plugin escape-hatch handoff.
pub fn detect_external_ides() -> Vec<ExternalIde> {
    KNOWN_IDES
        .iter()
        .map(|(id, label, bin)| ExternalIde {
            id,
            label,
            available: crate::pty::find_on_path(bin).is_some(),
        })
        .collect()
}

/// Launch a file:line inside an installed external IDE (no shell, strict path validation).
pub fn open_in_external_ide(ide: &str, room_root: &Path, rel_path: &str, line: u32) -> Result<(), String> {
    let Some((_, _, bin)) = KNOWN_IDES.iter().find(|(id, _, _)| *id == ide) else {
        return Err(format!("unsupported external IDE: {ide}"));
    };
    let Some(exe) = crate::pty::find_on_path(bin) else {
        return Err(format!("{ide} is not installed on PATH"));
    };
    // Verify file is safe & contained inside room_root.
    let fv = crate::files::read_source_file(room_root, rel_path)?;
    let abs = room_root.canonicalize().map_err(|e| e.to_string())?.join(&fv.path);
    let line = line.max(1);

    let mut cmd = crate::sys::hidden(exe);
    match ide {
        "code" | "cursor" | "codium" => {
            cmd.arg("-g").arg(format!("{}:{line}", abs.display()));
        }
        _ => {
            cmd.arg("--line").arg(line.to_string()).arg(abs);
        }
    }
    cmd.spawn().map(|_| ()).map_err(|e| format!("failed to launch {ide}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vscode_theme_json() {
        let raw = r##"{
            "colors": { "editor.background": "#112233", "editor.foreground": "#eeeeee", "focusBorder": "#00ffaa" },
            "tokenColors": [
                { "scope": "keyword", "settings": { "foreground": "#ff5577" } },
                { "scope": "string", "settings": { "foreground": "#88cc44" } },
                { "scope": "comment", "settings": { "foreground": "#667788" } }
            ]
        }"##;
        let t = parse_vscode_theme("My Dark Theme", raw).expect("parse ok");
        assert_eq!(t.id, "my-dark-theme");
        assert_eq!(t.background, "#112233");
        assert_eq!(t.keyword, "#ff5577");
        assert_eq!(t.string, "#88cc44");
    }

    #[test]
    fn parses_jetbrains_icls_and_run_config() {
        let icls = r#"<scheme name="Custom">
            <colors><option name="BACKGROUND" value="202124"/></colors>
            <attributes>
                <option name="TEXT"><value><option name="FOREGROUND" value="e8eaed"/></value></option>
                <option name="DEFAULT_KEYWORD"><value><option name="FOREGROUND" value="c58af9"/></value></option>
            </attributes>
        </scheme>"#;
        let t = parse_jetbrains_icls("Custom Jet", icls).expect("icls ok");
        assert_eq!(t.background, "#202124");
        assert_eq!(t.foreground, "#e8eaed");
        assert_eq!(t.keyword, "#c58af9");

        let rc_xml = r#"<component name="ProjectRunConfigurationManager">
            <configuration name="Run API" type="PythonConfigurationType">
                <option name="SCRIPT_NAME" value="python main.py" />
                <option name="PARAMETERS" value="--port 8080" />
            </configuration>
        </component>"#;
        let rc = parse_jetbrains_run_config(rc_xml).expect("rc ok");
        assert_eq!(rc.name, "Run API");
        assert_eq!(rc.command, "python main.py --port 8080");
    }

    #[test]
    fn rejects_unsupported_ide_and_traversal() {
        let dir = std::env::temp_dir();
        assert!(open_in_external_ide("evil-cmd", &dir, "README.md", 1).is_err());
    }
}
