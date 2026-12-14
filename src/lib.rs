//! AoiRepoDoctor — scan a repository for problems that commonly break
//! deployments, before the deploy happens.
//!
//! The scanner is deliberately dependency-free: it only reads files, never
//! executes code from the scanned repository, and never prints secret values
//! it may find (only the file, line, and type of secret).

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_FILES: usize = 10_000;
const MAX_TEXT_BYTES: u64 = 512 * 1024;
const IGNORED_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".next",
    "dist",
    "build",
    "out",
    "__pycache__",
    ".venv",
    "venv",
    "vendor",
    ".idea",
    ".vscode",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "ERROR",
            Severity::Warning => "WARNING",
            Severity::Info => "INFO",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Severity::Error => "❌",
            Severity::Warning => "⚠️",
            Severity::Info => "ℹ️",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub severity: Severity,
    pub code: &'static str,
    pub title: String,
    pub detail: String,
    pub fix: String,
}

impl Finding {
    fn new(
        severity: Severity,
        code: &'static str,
        title: impl Into<String>,
        detail: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            severity,
            code,
            title: title.into(),
            detail: detail.into(),
            fix: fix.into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub target: String,
    pub runtimes: Vec<String>,
    pub primary_runtime: Option<String>,
    pub files_scanned: usize,
    pub findings: Vec<Finding>,
    pub score: u8,
}

impl Report {
    pub fn count(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == severity)
            .count()
    }

    pub fn grade(&self) -> &'static str {
        match self.score {
            90..=100 => "Excellent",
            75..=89 => "Good",
            50..=74 => "Needs work",
            _ => "Not ready",
        }
    }

    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("🩺 AoiRepoDoctor\n");
        out.push_str(&format!("Target:  {}\n", self.target));
        match &self.primary_runtime {
            Some(primary) => {
                let others: Vec<&str> = self
                    .runtimes
                    .iter()
                    .map(String::as_str)
                    .filter(|r| *r != primary.as_str())
                    .collect();
                if others.is_empty() {
                    out.push_str(&format!("Runtime: {primary}\n"));
                } else {
                    out.push_str(&format!(
                        "Runtime: {primary} (also detected: {})\n",
                        others.join(", ")
                    ));
                }
            }
            None => out.push_str("Runtime: unknown\n"),
        }
        out.push_str(&format!("Files scanned: {}\n", self.files_scanned));
        out.push_str(&format!("Score:   {}/100 ({})\n", self.score, self.grade()));

        if self.findings.is_empty() {
            out.push_str("\n✅ No problems found. This repo looks ready to deploy.\n");
            return out;
        }

        out.push('\n');
        for finding in &self.findings {
            out.push_str(&format!(
                "{} {} [{}] {}\n",
                finding.severity.icon(),
                finding.severity.label(),
                finding.code,
                finding.title
            ));
            if !finding.detail.is_empty() {
                out.push_str(&format!("   {}\n", finding.detail));
            }
            if !finding.fix.is_empty() {
                out.push_str(&format!("   Fix: {}\n", finding.fix));
            }
        }

        out.push_str(&format!(
            "\nSummary: {} error(s), {} warning(s), {} info\n",
            self.count(Severity::Error),
            self.count(Severity::Warning),
            self.count(Severity::Info)
        ));
        if self.count(Severity::Error) > 0 {
            out.push_str("Verdict: Fix the errors before deploying.\n");
        } else if self.count(Severity::Warning) > 0 {
            out.push_str("Verdict: Deployable, but fix the warnings when you can.\n");
        } else {
            out.push_str("Verdict: Ready to deploy.\n");
        }
        out
    }

    pub fn to_json(&self) -> String {
        let runtimes = self
            .runtimes
            .iter()
            .map(|r| format!("\"{}\"", json_escape(r)))
            .collect::<Vec<_>>()
            .join(",");
        let primary = match &self.primary_runtime {
            Some(p) => format!("\"{}\"", json_escape(p)),
            None => "null".to_string(),
        };
        let findings = self
            .findings
            .iter()
            .map(|f| {
                format!(
                    "{{\"severity\":\"{}\",\"code\":\"{}\",\"title\":\"{}\",\"detail\":\"{}\",\"fix\":\"{}\"}}",
                    f.severity.label().to_lowercase(),
                    f.code,
                    json_escape(&f.title),
                    json_escape(&f.detail),
                    json_escape(&f.fix)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"target\":\"{}\",\"runtimes\":[{}],\"primary_runtime\":{},\"files_scanned\":{},\"score\":{},\"grade\":\"{}\",\"errors\":{},\"warnings\":{},\"info\":{},\"findings\":[{}]}}",
            json_escape(&self.target),
            runtimes,
            primary,
            self.files_scanned,
            self.score,
            self.grade(),
            self.count(Severity::Error),
            self.count(Severity::Warning),
            self.count(Severity::Info),
            findings
        )
    }
}

pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

struct ScannedFile {
    rel: String,
    abs: PathBuf,
    size: u64,
}

fn collect_files(root: &Path) -> io::Result<Vec<ScannedFile>> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(t) => t,
                Err(_) => continue,
            };
            if file_type.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if file_type.is_dir() {
                if !IGNORED_DIRS.contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if file_type.is_file() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                files.push(ScannedFile {
                    rel,
                    abs: path,
                    size,
                });
                if files.len() >= MAX_FILES {
                    files.sort_by(|a, b| a.rel.cmp(&b.rel));
                    return Ok(files);
                }
            }
        }
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(files)
}

fn read_text(file: &ScannedFile) -> Option<String> {
    if file.size > MAX_TEXT_BYTES {
        return None;
    }
    let bytes = fs::read(&file.abs).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn extension(rel: &str) -> String {
    Path::new(rel)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn file_name(rel: &str) -> &str {
    rel.rsplit('/').next().unwrap_or(rel)
}

/// Scan a local directory and return a deploy-readiness report.
pub fn scan_path(root: &Path, target_label: &str) -> io::Result<Report> {
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("not a directory: {}", root.display()),
        ));
    }
    let files = collect_files(root)?;
    let names: HashSet<&str> = files.iter().map(|f| f.rel.as_str()).collect();
    let has = |rel: &str| names.contains(rel);
    let root_file = |rel: &str| files.iter().find(|f| f.rel == rel);
    let mut findings: Vec<Finding> = Vec::new();

    // ---- Runtime detection -------------------------------------------------
    let ext_count = |exts: &[&str]| {
        files
            .iter()
            .filter(|f| exts.contains(&extension(&f.rel).as_str()))
            .count()
    };
    let mut runtimes: Vec<String> = Vec::new();
    if has("Cargo.toml") || ext_count(&["rs"]) > 0 {
        runtimes.push("Rust".to_string());
    }
    if has("go.mod") || ext_count(&["go"]) > 0 {
        runtimes.push("Go".to_string());
    }
    if has("package.json") || ext_count(&["js", "ts", "jsx", "tsx", "mjs", "cjs"]) > 0 {
        runtimes.push("Node.js".to_string());
    }
    if has("requirements.txt")
        || has("pyproject.toml")
        || has("Pipfile")
        || has("setup.py")
        || ext_count(&["py"]) > 0
    {
        runtimes.push("Python".to_string());
    }
    let primary_runtime = if has("Cargo.toml") {
        Some("Rust".to_string())
    } else if has("go.mod") {
        Some("Go".to_string())
    } else if has("package.json") {
        Some("Node.js".to_string())
    } else if has("requirements.txt") || has("pyproject.toml") || has("Pipfile") {
        Some("Python".to_string())
    } else {
        runtimes.first().cloned()
    };

    if runtimes.is_empty() {
        findings.push(Finding::new(
            Severity::Error,
            "runtime-unknown",
            "Could not detect a runtime",
            "No Cargo.toml, go.mod, package.json, requirements.txt, pyproject.toml, or source files were found. Hosting platforms will not know how to build this repo.",
            "Add the manifest for your stack (for example package.json, requirements.txt, Cargo.toml, or go.mod) at the repo root.",
        ));
    }

    // ---- Lockfiles ----------------------------------------------------------
    let node_lockfiles: Vec<&str> = [
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "bun.lockb",
        "bun.lock",
    ]
    .into_iter()
    .filter(|name| has(name))
    .collect();
    if node_lockfiles.len() > 1 {
        findings.push(Finding::new(
            Severity::Error,
            "multiple-lockfiles",
            format!("Multiple Node.js lockfiles found: {}", node_lockfiles.join(", ")),
            "Platforms such as Heroku fail the build when more than one package-manager lockfile is present.",
            "Keep the lockfile of the one package manager you use, delete the others from the repo, and add the deleted names to .gitignore so they do not come back.",
        ));
    } else if primary_runtime.as_deref() == Some("Node.js") && node_lockfiles.is_empty() {
        findings.push(Finding::new(
            Severity::Warning,
            "missing-lockfile",
            "No Node.js lockfile found",
            "Without a lockfile, every deploy can install different dependency versions.",
            "Run your package manager's install once (npm install, pnpm install, or yarn) and commit the generated lockfile.",
        ));
    }

    // ---- Basic repo files ---------------------------------------------------
    match root_file("README.md").or_else(|| root_file("README")) {
        None => findings.push(Finding::new(
            Severity::Warning,
            "missing-readme",
            "No README.md at the repo root",
            "Visitors and future you will not know what this project is or how to run it.",
            "Add a README.md with what the project does, setup steps, and required environment variables.",
        )),
        Some(readme) if readme.size < 200 => findings.push(Finding::new(
            Severity::Info,
            "small-readme",
            "README.md is very small",
            "A short README rarely explains setup well enough for a fresh deploy.",
            "Add setup steps, run commands, and the list of environment variables.",
        )),
        _ => {}
    }

    let gitignore = root_file(".gitignore").and_then(read_text);
    if gitignore.is_none() {
        findings.push(Finding::new(
            Severity::Warning,
            "missing-gitignore",
            "No .gitignore at the repo root",
            "Build output, dependencies, and secret files can be committed by accident.",
            "Add a .gitignore for your stack, including .env and your build/dependency folders.",
        ));
    }
    let gitignore_has = |needle: &str| {
        gitignore
            .as_deref()
            .map(|content| {
                content.lines().any(|line| {
                    let line = line.trim().trim_start_matches('/');
                    line == needle || line == format!("{needle}/") || line == format!("{needle}/*")
                })
            })
            .unwrap_or(false)
    };

    if !has("LICENSE") && !has("LICENSE.md") && !has("LICENSE.txt") {
        findings.push(Finding::new(
            Severity::Info,
            "missing-license",
            "No LICENSE file found",
            "Without a license, other people legally cannot reuse your code.",
            "Add a LICENSE file (MIT is a common choice for open-source tools and bots).",
        ));
    }

    let has_ci = files.iter().any(|f| {
        f.rel.starts_with(".github/workflows/")
            && (f.rel.ends_with(".yml") || f.rel.ends_with(".yaml"))
    });
    if !has_ci {
        findings.push(Finding::new(
            Severity::Info,
            "missing-ci",
            "No GitHub Actions workflow found",
            "Broken code can reach your deploy platform before anyone notices.",
            "Add a .github/workflows/ci.yml that builds and tests the project on every push.",
        ));
    }

    let has_tests = files.iter().any(|f| {
        f.rel.starts_with("tests/")
            || f.rel.contains("/tests/")
            || file_name(&f.rel).starts_with("test_")
            || file_name(&f.rel).ends_with("_test.go")
            || file_name(&f.rel).contains(".test.")
            || file_name(&f.rel).contains(".spec.")
    }) || files.iter().any(|f| {
        // Inline test modules, e.g. Rust's #[cfg(test)] or Python test functions.
        matches!(extension(&f.rel).as_str(), "rs" | "py" | "go")
            && read_text(f)
                .map(|content| {
                    content.contains("#[cfg(test)]")
                        || content.contains("\ndef test_")
                        || content.contains("\nfunc Test")
                })
                .unwrap_or(false)
    });
    if !has_tests {
        findings.push(Finding::new(
            Severity::Info,
            "missing-tests",
            "No tests found",
            "Deploys are safer when at least the core logic is covered by tests.",
            "Add a small test suite for the most important behaviour and run it in CI.",
        ));
    }

    // ---- Deployment entrypoint ---------------------------------------------
    let deploy_configs = [
        "Dockerfile",
        "Procfile",
        "heroku.yml",
        "render.yaml",
        "railway.json",
        "fly.toml",
        "vercel.json",
        "netlify.toml",
        "app.json",
        "aoi.json",
        "start",
        "start.sh",
    ];
    let has_deploy_config = deploy_configs.iter().any(|name| has(name));
    if !has_deploy_config && !runtimes.is_empty() {
        findings.push(Finding::new(
            Severity::Warning,
            "missing-deploy-config",
            "No deployment config found",
            "No Dockerfile, Procfile, start script, or platform config was found. If this is a deployable app or bot, the platform may not know how to start it. Library-only repos can ignore this.",
            "Add a Dockerfile or Procfile with the exact start command for your app.",
        ));
    }

    // ---- Per-runtime checks --------------------------------------------------
    match primary_runtime.as_deref() {
        Some("Node.js") => {
            let package_json = root_file("package.json").and_then(read_text);
            if let Some(content) = package_json {
                if !content.contains("\"start\"") && !has("Dockerfile") && !has("Procfile") {
                    findings.push(Finding::new(
                        Severity::Warning,
                        "missing-start-script",
                        "package.json has no \"start\" script",
                        "Most Node.js platforms start your app with `npm start` / `pnpm start`.",
                        "Add a \"start\" script to package.json with the production start command.",
                    ));
                }
            }
            if !gitignore_has("node_modules") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "node-modules-not-ignored",
                    "node_modules is not in .gitignore",
                    "Committing node_modules makes the repo huge and deploys slow.",
                    "Add `node_modules/` to .gitignore.",
                ));
            }
        }
        Some("Python") => {
            if !has("requirements.txt") && !has("pyproject.toml") && !has("Pipfile") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "missing-python-deps",
                    "No Python dependency file found",
                    "The deploy platform cannot install your packages without requirements.txt, pyproject.toml, or a Pipfile.",
                    "Add requirements.txt (pip freeze > requirements.txt) or a pyproject.toml.",
                ));
            }
            let entrypoints = [
                "main.py",
                "app.py",
                "bot.py",
                "run.py",
                "__main__.py",
                "manage.py",
                "wsgi.py",
                "asgi.py",
            ];
            let has_entry = files
                .iter()
                .any(|f| entrypoints.contains(&file_name(&f.rel)));
            if !has_entry && !has("Dockerfile") && !has("Procfile") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "missing-python-entrypoint",
                    "No obvious Python entrypoint found",
                    "No main.py, app.py, bot.py, or similar start file was found.",
                    "Add a clear entrypoint file, or a Procfile/Dockerfile that shows the start command.",
                ));
            }
        }
        Some("Rust") => {
            if !has("Cargo.lock") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "missing-cargo-lock",
                    "Cargo.lock is not committed",
                    "For applications and bots, committing Cargo.lock keeps builds reproducible.",
                    "Run `cargo build` once and commit the generated Cargo.lock.",
                ));
            }
            let cargo_toml = root_file("Cargo.toml")
                .and_then(read_text)
                .unwrap_or_default();
            if !has("src/main.rs") && !cargo_toml.contains("[[bin]]") {
                findings.push(Finding::new(
                    Severity::Info,
                    "rust-library-only",
                    "No Rust binary target found",
                    "This looks like a library crate (src/lib.rs only), so there is nothing to deploy directly.",
                    "If this should run as an app or bot, add src/main.rs or a [[bin]] section to Cargo.toml.",
                ));
            }
            if !gitignore_has("target") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "target-not-ignored",
                    "target/ is not in .gitignore",
                    "Rust build output is large and should never be committed.",
                    "Add `/target` to .gitignore.",
                ));
            }
        }
        Some("Go") => {
            let go_mod = root_file("go.mod").and_then(read_text).unwrap_or_default();
            if go_mod.contains("require") && !has("go.sum") {
                findings.push(Finding::new(
                    Severity::Warning,
                    "missing-go-sum",
                    "go.sum is missing",
                    "Go builds need go.sum to verify module downloads.",
                    "Run `go mod tidy` and commit go.sum.",
                ));
            }
            if !files.iter().any(|f| file_name(&f.rel) == "main.go") {
                findings.push(Finding::new(
                    Severity::Info,
                    "missing-go-main",
                    "No main.go found",
                    "This looks like a Go library rather than a deployable program.",
                    "If this should run as a service, add a main package (main.go).",
                ));
            }
        }
        _ => {}
    }

    // ---- Large files ---------------------------------------------------------
    for file in files.iter().filter(|f| f.size > 50 * 1024 * 1024).take(5) {
        findings.push(Finding::new(
            Severity::Error,
            "file-too-large",
            format!("Very large file: {} ({:.1} MB)", file.rel, file.size as f64 / 1_048_576.0),
            "GitHub rejects files over 100 MB and large files make every clone and deploy slow.",
            "Remove the file from the repo, host it as a release asset or external download, and add it to .gitignore.",
        ));
    }

    // ---- .env present ---------------------------------------------------------
    if has(".env") {
        let ignored = gitignore_has(".env");
        findings.push(Finding::new(
            if ignored { Severity::Warning } else { Severity::Error },
            "env-file-present",
            "A .env file exists in the scanned folder",
            if ignored {
                "It is listed in .gitignore, but double-check it was never committed in the past."
            } else {
                "It is not protected by .gitignore. If this folder is pushed, your secrets go with it."
            },
            "Keep .env out of git, commit only .env.example with empty values, and rotate any secret that was ever pushed.",
        ));
    }

    // ---- Environment variables used vs documented -----------------------------
    check_env_vars(&files, &mut findings);

    // ---- Secret patterns (values are never printed) ----------------------------
    check_secrets(&files, &mut findings);

    // Sort errors first, then warnings, then info; stable within a severity.
    findings.sort_by_key(|f| std::cmp::Reverse(f.severity));

    let score = compute_score(&findings);
    Ok(Report {
        target: target_label.to_string(),
        runtimes,
        primary_runtime,
        files_scanned: files.len(),
        findings,
        score,
    })
}

fn compute_score(findings: &[Finding]) -> u8 {
    let errors = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .count() as i32;
    let warnings = findings
        .iter()
        .filter(|f| f.severity == Severity::Warning)
        .count() as i32;
    let infos = findings
        .iter()
        .filter(|f| f.severity == Severity::Info)
        .count() as i32;
    let deduction = (errors * 15).min(60) + (warnings * 5).min(30) + infos.min(5);
    (100 - deduction).clamp(0, 100) as u8
}

const PLATFORM_ENV_VARS: &[&str] = &[
    "PATH", "HOME", "PWD", "USER", "SHELL", "TERM", "LANG", "HOSTNAME", "PORT", "NODE_ENV", "CI",
    "TZ", "TMPDIR", "TEMP", "TMP",
];

fn is_env_name(name: &str) -> bool {
    name.len() >= 2
        && name
            .chars()
            .next()
            .map(|c| c.is_ascii_uppercase() || c == '_')
            .unwrap_or(false)
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !PLATFORM_ENV_VARS.contains(&name)
        && !name.starts_with("GITHUB_")
        && !name.starts_with("RUNNER_")
}

fn extract_quoted_after(content: &str, needle: &str, out: &mut BTreeSet<String>) {
    let mut rest = content;
    while let Some(pos) = rest.find(needle) {
        let after = &rest[pos + needle.len()..];
        let after = after.trim_start();
        if let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
            let inner = &after[quote.len_utf8()..];
            if let Some(end) = inner.find(quote) {
                let name = &inner[..end];
                if is_env_name(name) {
                    out.insert(name.to_string());
                }
            }
        }
        rest = &rest[pos + needle.len()..];
    }
}

fn extract_env_vars(content: &str, out: &mut BTreeSet<String>) {
    // Dot-style access, as used by Node.js.
    let mut rest = content;
    while let Some(pos) = rest.find("process.env.") {
        let after = &rest[pos + "process.env.".len()..];
        let name: String = after
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if is_env_name(&name) {
            out.insert(name);
        }
        rest = &rest[pos + "process.env.".len()..];
    }
    for needle in [
        "process.env[",
        "os.getenv(",
        "os.environ.get(",
        "os.environ[",
        "env::var(",
        "env::var_os(",
        "os.Getenv(",
        "os.LookupEnv(",
        "getenv(",
    ] {
        extract_quoted_after(content, needle, out);
    }
}

fn check_env_vars(files: &[ScannedFile], findings: &mut Vec<Finding>) {
    let code_exts = [
        "rs", "py", "js", "ts", "jsx", "tsx", "mjs", "cjs", "go", "php", "rb", "java",
    ];
    let mut used: BTreeSet<String> = BTreeSet::new();
    for file in files {
        if !code_exts.contains(&extension(&file.rel).as_str()) {
            continue;
        }
        if let Some(content) = read_text(file) {
            extract_env_vars(&content, &mut used);
        }
    }
    if used.is_empty() {
        return;
    }

    let example = files
        .iter()
        .find(|f| f.rel == ".env.example" || f.rel == "sample.env" || f.rel == ".env.sample");
    match example {
        None => {
            let names: Vec<&str> = used.iter().take(20).map(String::as_str).collect();
            findings.push(Finding::new(
                Severity::Warning,
                "missing-env-example",
                "Code uses environment variables but there is no .env.example",
                format!(
                    "Variables found in code: {}{}",
                    names.join(", "),
                    if used.len() > 20 { ", …" } else { "" }
                ),
                "Add a .env.example listing every variable name with empty or dummy values (never real secrets).",
            ));
        }
        Some(example_file) => {
            let documented: BTreeSet<String> = read_text(example_file)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| {
                    let line = line.trim().trim_start_matches("export ").trim();
                    if line.is_empty() || line.starts_with('#') {
                        return None;
                    }
                    line.split('=').next().map(|k| k.trim().to_string())
                })
                .collect();
            let missing: Vec<&str> = used
                .iter()
                .filter(|name| !documented.contains(*name))
                .take(20)
                .map(String::as_str)
                .collect();
            if !missing.is_empty() {
                findings.push(Finding::new(
                    Severity::Warning,
                    "undocumented-env-vars",
                    "Some environment variables are missing from .env.example",
                    format!("Not documented: {}", missing.join(", ")),
                    "Add these names to .env.example so a fresh deploy knows what to configure.",
                ));
            }
        }
    }
}

fn looks_like_placeholder(value: &str) -> bool {
    let lower = value.to_lowercase();
    [
        "example",
        "placeholder",
        "your-",
        "your_",
        "xxxx",
        "changeme",
        "redacted",
        "password",
        "username",
        "user:pass",
        "<",
        ">",
        "{",
        "}",
        "$",
        "*",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// Find a token that starts with one of `prefixes` followed by at least
/// `min_tail` token characters. Returns only whether it matched.
fn has_prefixed_token(content: &str, prefixes: &[&str], min_tail: usize) -> bool {
    for prefix in prefixes {
        let mut rest = content;
        while let Some(pos) = rest.find(prefix) {
            let tail = &rest[pos + prefix.len()..];
            let tail_len = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .count();
            if tail_len >= min_tail {
                return true;
            }
            rest = &rest[pos + prefix.len()..];
        }
    }
    false
}

fn has_aws_key(content: &str) -> bool {
    let bytes = content.as_bytes();
    let mut i = 0;
    while i + 20 <= bytes.len() {
        if &bytes[i..i + 4] == b"AKIA"
            && bytes[i + 4..i + 20]
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return true;
        }
        i += 1;
    }
    false
}

fn has_telegram_token(content: &str) -> bool {
    // Shape: 8-10 digits, ':', then 35 token characters.
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let digits = i - start;
            if (8..=10).contains(&digits) && i < bytes.len() && bytes[i] == b':' {
                let tail_start = i + 1;
                let mut j = tail_start;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-')
                {
                    j += 1;
                }
                if j - tail_start == 35 {
                    return true;
                }
            }
        } else {
            i += 1;
        }
    }
    false
}

fn has_credential_url(content: &str) -> bool {
    for scheme in [
        "mongodb+srv://",
        "mongodb://",
        "postgres://",
        "postgresql://",
        "mysql://",
        "redis://",
        "amqp://",
    ] {
        let mut rest = content;
        while let Some(pos) = rest.find(scheme) {
            let after = &rest[pos + scheme.len()..];
            let authority: String = after
                .chars()
                .take_while(|c| !c.is_whitespace() && *c != '"' && *c != '\'' && *c != '`')
                .collect();
            if let Some(at) = authority.find('@') {
                let credentials = &authority[..at];
                if let Some(colon) = credentials.find(':') {
                    let password = &credentials[colon + 1..];
                    if password.len() >= 4 && !looks_like_placeholder(&authority) {
                        return true;
                    }
                }
            }
            rest = &rest[pos + scheme.len()..];
        }
    }
    false
}

/// Returns the kinds of secrets found in `content`. Values are never returned.
fn secret_kinds(content: &str) -> Vec<&'static str> {
    let mut kinds = Vec::new();
    // Split literals so this source file does not match its own scanner.
    let private_key_marker = concat!("-----BEGIN ", "PRIVATE KEY-----");
    let rsa_key_marker = concat!("-----BEGIN RSA ", "PRIVATE KEY-----");
    let ec_key_marker = concat!("-----BEGIN EC ", "PRIVATE KEY-----");
    let openssh_key_marker = concat!("-----BEGIN OPENSSH ", "PRIVATE KEY-----");
    if content.contains(private_key_marker)
        || content.contains(rsa_key_marker)
        || content.contains(ec_key_marker)
        || content.contains(openssh_key_marker)
    {
        kinds.push("private key");
    }
    if has_prefixed_token(content, &["ghp_", "gho_", "ghu_", "ghs_", "ghr_"], 30)
        || has_prefixed_token(content, &["github_pat_"], 20)
    {
        kinds.push("GitHub token");
    }
    if has_aws_key(content) {
        kinds.push("AWS access key");
    }
    if has_prefixed_token(content, &["xoxb-", "xoxp-", "xoxa-", "xoxr-"], 10) {
        kinds.push("Slack token");
    }
    if has_prefixed_token(content, &["sk-proj-"], 20) || has_prefixed_token(content, &["sk-"], 32) {
        kinds.push("API secret key");
    }
    if has_telegram_token(content) {
        kinds.push("Telegram bot token");
    }
    if has_credential_url(content) {
        kinds.push("database URL with password");
    }
    kinds
}

fn check_secrets(files: &[ScannedFile], findings: &mut Vec<Finding>) {
    let skip_names = [
        ".env.example",
        "sample.env",
        ".env.sample",
        "Cargo.lock",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
        "go.sum",
    ];
    let text_exts = [
        "rs", "py", "js", "ts", "jsx", "tsx", "mjs", "cjs", "go", "php", "rb", "java", "json",
        "toml", "yaml", "yml", "md", "txt", "sh", "env", "cfg", "ini", "xml",
    ];
    for file in files {
        let name = file_name(&file.rel);
        if skip_names.contains(&name) || name.ends_with(".min.js") {
            continue;
        }
        let ext = extension(&file.rel);
        let extensionless = ext.is_empty();
        if !extensionless && !text_exts.contains(&ext.as_str()) {
            continue;
        }
        let Some(content) = read_text(file) else {
            continue;
        };
        for kind in secret_kinds(&content) {
            findings.push(Finding::new(
                Severity::Error,
                "possible-secret",
                format!("Possible {kind} in {}", file.rel),
                "The value is intentionally not shown here. If this file is or was pushed to GitHub, treat the secret as exposed.",
                "Remove the secret from the code, load it from an environment variable instead, and rotate/revoke the exposed secret.",
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_repo(files: &[(&str, &str)]) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("aoi-repo-doctor-test-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (rel, content) in files {
            let path = dir.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, content).unwrap();
        }
        dir
    }

    fn codes(report: &Report) -> Vec<&str> {
        report.findings.iter().map(|f| f.code).collect()
    }

    #[test]
    fn detects_multiple_lockfiles() {
        let dir = temp_repo(&[
            (
                "package.json",
                "{\"scripts\":{\"start\":\"node index.js\"}}",
            ),
            ("package-lock.json", "{}"),
            ("pnpm-lock.yaml", "lockfileVersion: '9.0'\n"),
            ("index.js", "console.log('hi');\n"),
        ]);
        let report = scan_path(&dir, "test").unwrap();
        assert_eq!(report.primary_runtime.as_deref(), Some("Node.js"));
        assert!(codes(&report).contains(&"multiple-lockfiles"));
        assert!(report.count(Severity::Error) >= 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_rust_and_undocumented_env_vars() {
        let dir = temp_repo(&[
            (
                "Cargo.toml",
                "[package]\nname = \"bot\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("Cargo.lock", "# lock\n"),
            (
                "src/main.rs",
                "fn main() { let _ = std::env::var(\"BOT_TOKEN\"); }\n",
            ),
        ]);
        let report = scan_path(&dir, "test").unwrap();
        assert_eq!(report.primary_runtime.as_deref(), Some("Rust"));
        assert!(codes(&report).contains(&"missing-env-example"));
        let finding = report
            .findings
            .iter()
            .find(|f| f.code == "missing-env-example")
            .unwrap();
        assert!(finding.detail.contains("BOT_TOKEN"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn env_example_satisfies_documented_vars() {
        let dir = temp_repo(&[
            ("requirements.txt", "requests\n"),
            ("main.py", "import os\nTOKEN = os.getenv(\"BOT_TOKEN\")\n"),
            (".env.example", "BOT_TOKEN=\n"),
        ]);
        let report = scan_path(&dir, "test").unwrap();
        assert_eq!(report.primary_runtime.as_deref(), Some("Python"));
        assert!(!codes(&report).contains(&"missing-env-example"));
        assert!(!codes(&report).contains(&"undocumented-env-vars"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_is_reported_without_printing_the_value() {
        // Build the fake token at runtime so this source file stays clean.
        let fake_token = format!("ghp_{}", "a".repeat(36));
        let dir = temp_repo(&[
            ("requirements.txt", "requests\n"),
            ("main.py", &format!("TOKEN = \"{fake_token}\"\n")),
        ]);
        let report = scan_path(&dir, "test").unwrap();
        assert!(codes(&report).contains(&"possible-secret"));
        assert!(!report.to_text().contains(&fake_token));
        assert!(!report.to_json().contains(&fake_token));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_node_repo_scores_high() {
        let readme = format!("# App\n\n{}", "Setup and usage notes. ".repeat(20));
        let dir = temp_repo(&[
            (
                "package.json",
                "{\"scripts\":{\"start\":\"node index.js\"}}",
            ),
            ("package-lock.json", "{}"),
            ("index.js", "console.log('hi');\n"),
            ("README.md", &readme),
            (".gitignore", "node_modules/\n.env\n"),
            ("LICENSE", "MIT\n"),
            (
                "Dockerfile",
                "FROM node:22-slim\nCMD [\"node\", \"index.js\"]\n",
            ),
            (".github/workflows/ci.yml", "name: CI\non: [push]\n"),
            ("index.test.js", "// tests\n"),
        ]);
        let report = scan_path(&dir, "test").unwrap();
        assert_eq!(report.count(Severity::Error), 0, "{}", report.to_text());
        assert!(report.score >= 90, "score was {}", report.score);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_runtime_is_an_error() {
        let dir = temp_repo(&[("notes.txt", "hello\n")]);
        let report = scan_path(&dir, "test").unwrap();
        assert!(report.primary_runtime.is_none());
        assert!(codes(&report).contains(&"runtime-unknown"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn json_escapes_special_characters() {
        assert_eq!(json_escape("a\"b\\c\nd"), "a\\\"b\\\\c\\nd");
    }
}
