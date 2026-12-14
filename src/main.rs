use aoi_repo_doctor::{scan_path, Severity};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

const HELP: &str = "\
🩺 AoiRepoDoctor — find why your GitHub repo will fail to deploy, before you deploy it.

USAGE:
    aoi-repo-doctor [scan] <path-or-github-url> [options]

EXAMPLES:
    aoi-repo-doctor .
    aoi-repo-doctor scan ./my-bot
    aoi-repo-doctor https://github.com/MrZyro/AoiRustTgMusicBot
    aoi-repo-doctor . --json
    aoi-repo-doctor . --fail-on warning

OPTIONS:
    --json                 Print the report as JSON (for CI and scripts)
    --fail-on <level>      Exit with code 1 when findings reach this level:
                           error (default), warning, or never
    --strict               Same as --fail-on warning
    -h, --help             Show this help
    -V, --version          Show the version

EXIT CODES:
    0  No findings at or above the --fail-on level
    1  Findings at or above the --fail-on level
    2  Usage error, unreadable path, or failed clone
";

#[derive(Clone, Copy, PartialEq)]
enum FailOn {
    Error,
    Warning,
    Never,
}

struct Args {
    target: String,
    json: bool,
    fail_on: FailOn,
}

fn parse_args() -> Result<Option<Args>, String> {
    let mut target: Option<String> = None;
    let mut json = false;
    let mut fail_on = FailOn::Error;
    let mut iter = std::env::args().skip(1).peekable();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("aoi-repo-doctor {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--json" => json = true,
            "--strict" => fail_on = FailOn::Warning,
            "--fail-on" => {
                let value = iter.next().ok_or_else(|| {
                    "--fail-on needs a value: error, warning, or never".to_string()
                })?;
                fail_on = match value.as_str() {
                    "error" => FailOn::Error,
                    "warning" => FailOn::Warning,
                    "never" => FailOn::Never,
                    other => return Err(format!("unknown --fail-on level: {other}")),
                };
            }
            "scan" if target.is_none() => {
                // Optional subcommand: `aoi-repo-doctor scan <target>`
                continue;
            }
            _ if arg.starts_with('-') && arg != "-" => {
                return Err(format!("unknown option: {arg}\n\n{HELP}"));
            }
            _ => {
                if target.is_some() {
                    return Err(format!("unexpected extra argument: {arg}\n\n{HELP}"));
                }
                target = Some(arg);
            }
        }
    }

    Ok(Some(Args {
        target: target.unwrap_or_else(|| ".".to_string()),
        json,
        fail_on,
    }))
}

fn is_github_url(target: &str) -> bool {
    target.starts_with("https://github.com/")
}

/// Validate `https://github.com/owner/repo` (optional `.git` / trailing slash)
/// so the clone argument can never smuggle in flags or another host.
fn validate_github_url(target: &str) -> Result<String, String> {
    let rest = target
        .strip_prefix("https://github.com/")
        .ok_or_else(|| "only https://github.com/owner/repo URLs are supported".to_string())?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let parts: Vec<&str> = rest.split('/').collect();
    let valid_part = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            && !part.starts_with('.')
            && !part.starts_with('-')
    };
    if parts.len() != 2 || !parts.iter().all(|p| valid_part(p)) {
        return Err(format!(
            "expected a GitHub repo URL like https://github.com/owner/repo, got: {target}"
        ));
    }
    Ok(format!("https://github.com/{}/{}.git", parts[0], parts[1]))
}

fn clone_github_repo(url: &str) -> Result<PathBuf, String> {
    let clone_url = validate_github_url(url)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "aoi-repo-doctor-clone-{}-{stamp}",
        std::process::id()
    ));
    let output = Command::new("git")
        .args(["clone", "--depth", "1", "--quiet", "--", &clone_url])
        .arg(&dir)
        .output()
        .map_err(|e| format!("could not run git (is it installed?): {e}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first_line = stderr.lines().next().unwrap_or("unknown git error");
        return Err(format!(
            "could not clone {url} — is the repo public? ({first_line})"
        ));
    }
    Ok(dir)
}

fn run() -> Result<u8, String> {
    let Some(args) = parse_args()? else {
        return Ok(0);
    };

    let (scan_dir, cleanup_dir) = if is_github_url(&args.target) {
        let dir = clone_github_repo(&args.target)?;
        (dir.clone(), Some(dir))
    } else {
        (PathBuf::from(&args.target), None)
    };

    let result = scan_path(&scan_dir, &args.target)
        .map_err(|e| format!("could not scan {}: {e}", args.target));

    if let Some(dir) = cleanup_dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    let report = result?;

    if args.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_text());
    }

    let failed = match args.fail_on {
        FailOn::Error => report.count(Severity::Error) > 0,
        FailOn::Warning => report.count(Severity::Error) > 0 || report.count(Severity::Warning) > 0,
        FailOn::Never => false,
    };
    Ok(if failed { 1 } else { 0 })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}
