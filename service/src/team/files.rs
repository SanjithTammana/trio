//! Files the person attaches. A file the team can already see is only named; anything else is copied
//! to `.trio/files` in the folder the team works in, which Git ignores, so every agent can open it
//! with its own tools.

use crate::agents::attach::{Saved, begin, kind_of};
use crate::team::hub::Hub;
use serde_json::Value;
use std::io::Write;
use std::path::Path;

/// The largest file that is copied.
const MOST: u64 = 25 << 20;

impl Hub {
    /// Attach the file at `path`. The answer is the line that names it in a message.
    pub fn attach(&self, chat: &str, path: &str) -> Result<String, String> {
        let place = self.chat(chat).ok_or("That chat is gone")?.place().to_string();
        let from = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
        let root = std::fs::canonicalize(&place).map_err(|e| format!("{place}: {e}"))?;
        let name = from.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let m = std::fs::metadata(&from).map_err(|e| e.to_string())?;
        if let Ok(inside) = from.strip_prefix(&root) {
            return Ok(format!(
                "Attached {}: {}",
                if m.is_dir() { "folder" } else { kind_of(&name) },
                inside.display().to_string().replace('\\', "/")
            ));
        }
        if !m.is_file() {
            return Err(format!("{name} is not a file"));
        }
        if m.len() > MOST {
            return Err(format!("{name} is over {} MB. Put it in the project and name it instead.", MOST >> 20));
        }
        self.keep(chat, &name, &std::fs::read(&from).map_err(|e| format!("{name}: {e}"))?)
    }

    /// Keep `bytes` as an attached file.
    fn keep(&self, chat: &str, name: &str, bytes: &[u8]) -> Result<String, String> {
        if bytes.is_empty() || bytes.len() as u64 > MOST {
            return Err(format!("{name} is empty or over {} MB", MOST >> 20));
        }
        let place = self.chat(chat).ok_or("That chat is gone")?.place().to_string();
        let root = Path::new(&place).canonicalize().map_err(|e| format!("{place}: {e}"))?;
        let _ = std::fs::create_dir(root.join(".trio"));
        let mut to = begin(&root, name)?;
        if let Err(e) = to.file.write_all(bytes).and_then(|()| to.file.sync_all()) {
            to.abandon();
            return Err(format!("{name}: {e}"));
        }
        Ok(Saved { path: to.path, kind: kind_of(name), bytes: bytes.len() }.line())
    }

    /// The words of an editor's message. Files come as links, as their text, or whole, as a picture
    /// from a phone does.
    pub(crate) fn words(&self, chat: &str, prompt: &Value) -> Result<String, String> {
        let whole = |v: &Value, kind: &Value, data: &str| {
            let end = match kind.as_str().unwrap_or("") {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/gif" => "gif",
                "image/webp" => "webp",
                "image/heic" => "heic",
                "application/pdf" => "pdf",
                _ => "bin",
            };
            let name = v["uri"]
                .as_str()
                .and_then(|u| u.rsplit('/').next())
                .filter(|n| n.contains('.') && n.len() < 100)
                .map_or_else(|| format!("attached.{end}"), str::to_string);
            decode(data).ok_or_else(|| format!("{name} could not be read")).and_then(|b| self.keep(chat, &name, &b))
        };
        let mut out = Vec::new();
        for b in prompt.as_array().into_iter().flatten() {
            out.extend(match b["type"].as_str().unwrap_or("") {
                "text" => b["text"].as_str().map(str::to_string),
                "resource_link" => b["uri"].as_str().map(|u| format!("[{}]({u})", b["name"].as_str().unwrap_or("file"))),
                "image" => b["data"].as_str().map(|d| whole(b, &b["mimeType"], d)).transpose()?,
                "resource" => {
                    let r = &b["resource"];
                    let uri = r["uri"].as_str().unwrap_or("attached");
                    Some(match (r["text"].as_str(), r["blob"].as_str()) {
                        (Some(t), _) => format!("{uri}\n```\n{t}\n```"),
                        (None, Some(d)) => whole(r, &r["mimeType"], d)?,
                        _ => uri.to_string(),
                    })
                }
                _ => None,
            });
        }
        Ok(out.join("\n\n").trim().to_string())
    }
}

/// Base64, as JSON carries bytes.
fn decode(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut have, mut bits) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()).take_while(|c| *c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        have = have << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((have >> bits) as u8);
            have &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_read_as_others_write_it() {
        assert_eq!(decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(decode("aGVs\nbG8h").unwrap(), b"hello!");
        assert_eq!(decode("+/-_").unwrap(), [0xfb, 0xff, 0xbf]);
        assert!(decode("a*b").is_none());
    }
}
