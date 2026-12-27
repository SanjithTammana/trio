//! How a project is probably tested, by the files it has. Only ever shown to the person, never run by itself.

use std::path::Path;

const MOST: usize = 5;

fn read(p: &Path) -> String {
    // A file somebody made very long is none that tells how to test.
    let small = std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() < 512 * 1024);
    if small { std::fs::read_to_string(p).unwrap_or_default() } else { String::new() }
}

fn node(d: &Path) -> Option<String> {
    let p: serde_json::Value = serde_json::from_str(&read(&d.join("package.json"))).ok()?;
    let script = p["scripts"]["test"].as_str()?;
    // What `npm init` puts there.
    if script.trim().is_empty() || script.contains("no test specified") {
        return None;
    }
    let has = |f: &str| d.join(f).is_file();
    Some(
        if has("pnpm-lock.yaml") {
            "pnpm test"
        } else if has("yarn.lock") {
            "yarn test"
        } else if has("bun.lock") || has("bun.lockb") {
            "bun run test"
        } else {
            "npm test"
        }
        .into(),
    )
}

fn python(d: &Path) -> Option<String> {
    let tests = |d: &Path| {
        std::fs::read_dir(d).into_iter().flatten().take(500).flatten().any(|f| {
            let n = f.file_name().to_string_lossy().to_string();
            n.ends_with(".py") && (n.starts_with("test_") || n.ends_with("_test.py") || n == "conftest.py")
        })
    };
    let known = d.join("pytest.ini").is_file() || read(&d.join("pyproject.toml")).contains("[tool.pytest");
    if !known && !tests(d) && !tests(&d.join("tests")) {
        return None;
    }
    // The project's own Python has what its tests need.
    let own =
        if cfg!(windows) { [".venv\\Scripts\\python.exe", "venv\\Scripts\\python.exe"] } else { [".venv/bin/python", "venv/bin/python"] };
    let python = own.into_iter().find(|p| d.join(p).is_file()).unwrap_or(if cfg!(windows) { "python" } else { "python3" });
    Some(format!("{python} -m pytest -q"))
}

fn of(d: &Path) -> Vec<String> {
    let has = |f: &str| d.join(f).is_file();
    let ends = |all: &[&str]| {
        std::fs::read_dir(d).into_iter().flatten().take(500).flatten().any(|f| {
            let n = f.file_name().to_string_lossy().to_lowercase();
            all.iter().any(|e| n.ends_with(e))
        })
    };
    let mut out: Vec<String> = [node(d), python(d)].into_iter().flatten().collect();
    if has("Cargo.toml") {
        out.push("cargo test".into());
    }
    if has("go.mod") {
        out.push("go test ./...".into());
    }
    if has(if cfg!(windows) { "gradlew.bat" } else { "gradlew" }) {
        out.push(if cfg!(windows) { "gradlew.bat test" } else { "./gradlew test" }.into());
    } else if has("pom.xml") {
        out.push("mvn test".into());
    }
    if ends(&[".sln", ".slnx", ".csproj"]) {
        out.push("dotnet test".into());
    }
    if has("Package.swift") {
        out.push("swift test".into());
    }
    out
}

/// The best first: of the project itself, then of the folders in it.
pub(crate) fn ideas(place: &str) -> Vec<String> {
    let root = Path::new(place);
    let mut out = of(root);
    let mut folders: Vec<String> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .take(500)
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        // A name that a shell would read as more than a name is left out.
        .filter(|n| !n.starts_with('.') && n.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)))
        .filter(|n| !matches!(n.as_str(), "node_modules" | "target" | "build" | "dist" | "venv" | "vendor" | "test" | "tests"))
        .collect();
    folders.sort();
    for f in folders {
        if out.len() >= MOST {
            break;
        }
        out.extend(of(&root.join(&f)).into_iter().map(|c| format!("cd {f} && {c}")));
    }
    out.truncate(MOST);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_tell() {
        let d = std::env::temp_dir().join(format!("trio-ideas-{}", std::process::id()));
        let put = |f: &str, t: &str| {
            std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
            std::fs::write(d.join(f), t).unwrap();
        };
        let all = || ideas(&d.to_string_lossy());
        put("package.json", r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#);
        assert!(all().is_empty(), "{:?}", all());
        put("package.json", r#"{"scripts":{"test":"vitest"}}"#);
        put("web & more/package.json", r#"{"scripts":{"test":"x"}}"#);
        put("node_modules/package.json", r#"{"scripts":{"test":"x"}}"#);
        assert_eq!(all(), ["npm test"]);
        put("yarn.lock", "");
        put("core/Cargo.toml", "");
        put("tests/test_a.py", "");
        assert_eq!(all().len(), 3);
        assert!(all()[0] == "yarn test" && all()[1].ends_with("-m pytest -q") && all()[2] == "cd core && cargo test", "{:?}", all());
        std::fs::remove_dir_all(&d).unwrap();
        assert!(all().is_empty());
    }
}
