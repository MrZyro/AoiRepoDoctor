<div align="center">

# 🩺 AoiRepoDoctor

**Find why your GitHub repo will fail to deploy — before you deploy it.**

A fast, dependency-free Rust CLI that scans a repository for the problems
that commonly break deployments, then tells you exactly how to fix them.

[![CI](https://github.com/MrZyro/AoiRepoDoctor/actions/workflows/ci.yml/badge.svg)](https://github.com/MrZyro/AoiRepoDoctor/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-000000?logo=rust&logoColor=white)](https://www.rust-lang.org)

</div>

---

## Why?

Deploys usually fail for boring, predictable reasons:

- Both `package-lock.json` **and** `pnpm-lock.yaml` are committed, so the
  platform refuses to build.
- The runtime is misdetected — a Rust bot treated as Python, for example.
- The code needs `BOT_TOKEN` and `MONGO_URI`, but nobody documented them.
- A real secret was committed to GitHub.
- There is no start command, Dockerfile, or Procfile, so the platform does
  not know how to run the app.

AoiRepoDoctor checks for all of these in seconds, locally or in CI, and
gives the repo a deploy-readiness score out of 100.

## 🌐 Web UI

No install needed: paste a public GitHub repo and get the report in your
browser.

**[mrzyro.github.io/AoiRepoDoctor](https://mrzyro.github.io/AoiRepoDoctor/)**

The web UI is a static page in [`web/`](web/README.md) — no backend, no
build step. Scans run against the public GitHub API, and shareable links
look like `?repo=owner/repo`.

## Example

```console
$ aoi-repo-doctor ./my-bot

🩺 AoiRepoDoctor
Target:  ./my-bot
Runtime: Node.js
Files scanned: 4
Score:   52/100 (Needs work)

❌ ERROR [multiple-lockfiles] Multiple Node.js lockfiles found: package-lock.json, pnpm-lock.yaml
   Platforms such as Heroku fail the build when more than one package-manager lockfile is present.
   Fix: Keep the lockfile of the one package manager you use, delete the others from the repo, and add the deleted names to .gitignore so they do not come back.
⚠️ WARNING [missing-env-example] Code uses environment variables but there is no .env.example
   Variables found in code: BOT_TOKEN, MONGO_URI
   Fix: Add a .env.example listing every variable name with empty or dummy values (never real secrets).
⚠️ WARNING [missing-start-script] package.json has no "start" script
   Most Node.js platforms start your app with `npm start` / `pnpm start`.
   Fix: Add a "start" script to package.json with the production start command.

Summary: 1 error(s), 6 warning(s), 3 info
Verdict: Fix the errors before deploying.
```

## What it checks

| Check | What it catches |
| --- | --- |
| Runtime detection | Rust, Go, Node.js, and Python repos — and repos no platform could build |
| Lockfile conflicts | Multiple Node.js lockfiles, or a missing lockfile |
| Entrypoints | Missing `start` script, Python entrypoint, Rust binary, or Go `main.go` |
| Deployment config | No Dockerfile, Procfile, start script, or platform config |
| Environment variables | Variables used in code but missing from `.env.example` |
| Possible secrets | Private keys, GitHub/AWS/Slack/API tokens, Telegram bot tokens, and database URLs with passwords |
| `.env` exposure | A `.env` file present without `.gitignore` protection |
| Repo hygiene | Missing README, `.gitignore`, LICENSE, CI workflow, or tests |
| Large files | Files over 50 MB that slow down clones and deploys |

> **Privacy:** AoiRepoDoctor only reads files. It never executes code from
> the scanned repo, and when it finds a possible secret it reports only the
> file and the type of secret — never the value.

## Install

### From source (Cargo)

```bash
cargo install --git https://github.com/MrZyro/AoiRepoDoctor
```

### Prebuilt binary (Linux x86_64)

Download `aoi-repo-doctor-linux-x86_64` from the
[latest release](https://github.com/MrZyro/AoiRepoDoctor/releases/latest),
verify it against the `.sha256` file, then:

```bash
chmod +x aoi-repo-doctor-linux-x86_64
./aoi-repo-doctor-linux-x86_64 --help
```

### Docker

```bash
docker build -t aoi-repo-doctor .
docker run --rm -v "$PWD:/repo" aoi-repo-doctor /repo
```

## Usage

```bash
# Scan the current folder
aoi-repo-doctor .

# Scan a local repo
aoi-repo-doctor scan ./my-bot

# Scan a public GitHub repo (shallow-cloned to a temp folder, then deleted)
aoi-repo-doctor https://github.com/MrZyro/AoiRustTgMusicBot

# Machine-readable output for scripts
aoi-repo-doctor . --json

# Fail CI on warnings too, not just errors
aoi-repo-doctor . --fail-on warning
```

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | No findings at or above the `--fail-on` level |
| `1` | Findings at or above the `--fail-on` level (default: errors) |
| `2` | Usage error, unreadable path, or failed clone |

### Use it in GitHub Actions

```yaml
- name: Check deploy readiness
  run: |
    cargo install --git https://github.com/MrZyro/AoiRepoDoctor
    aoi-repo-doctor . --fail-on error
```

## How the score works

Every repo starts at 100. Errors deduct 15 points each (max 60), warnings
deduct 5 each (max 30), and info findings deduct 1 each (max 5).

| Score | Grade |
| --- | --- |
| 90–100 | Excellent |
| 75–89 | Good |
| 50–74 | Needs work |
| 0–49 | Not ready |

## Roadmap

- [x] Web UI: paste a GitHub link, get a shareable report
- [ ] GitHub Action published to the Marketplace
- [ ] More runtimes (Java, PHP, Ruby, .NET)
- [ ] Auto-fix mode for safe fixes (`.gitignore`, `.env.example` stubs)
- [ ] Config file to disable checks per repo

## Contributing

Issues and pull requests are welcome. If AoiRepoDoctor missed a deploy
problem that bit you, open an issue with the repo layout that caused it —
that is exactly the kind of check this tool should learn.

```bash
git clone https://github.com/MrZyro/AoiRepoDoctor
cd AoiRepoDoctor
cargo test
cargo run -- .
```

## License

[MIT](LICENSE) © Aoi (MrZyro)

---

<div align="center">

Built by [Aoi (@MrZyro)](https://github.com/MrZyro) while building
[AoiNetwork](https://t.me/aoinetwork) — after one too many failed deploys.

</div>
