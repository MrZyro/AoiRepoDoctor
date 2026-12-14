// AoiRepoDoctor web scanner.
//
// Pure analysis logic shared by the browser UI and the Node test suite.
// It mirrors the Rust CLI checks: given a repo file tree plus the text
// contents of selected files, it returns a deploy-readiness report.
// Secret values are never included in the report — only file and type.

const PLATFORM_ENV_VARS = new Set([
  "PATH", "HOME", "PWD", "USER", "SHELL", "TERM", "LANG", "HOSTNAME",
  "PORT", "NODE_ENV", "CI", "TZ", "TMPDIR", "TEMP", "TMP",
]);

const CODE_EXTS = new Set([
  "rs", "py", "js", "ts", "jsx", "tsx", "mjs", "cjs", "go", "php", "rb", "java",
]);

const TEXT_EXTS = new Set([
  ...CODE_EXTS,
  "json", "toml", "yaml", "yml", "md", "txt", "sh", "env", "cfg", "ini", "xml",
]);

const SKIP_SECRET_FILES = new Set([
  ".env.example", "sample.env", ".env.sample", "Cargo.lock",
  "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "go.sum",
]);

export function parseRepoInput(input) {
  if (!input) return null;
  let value = String(input).trim();
  value = value.replace(/^https?:\/\/(www\.)?github\.com\//i, "");
  value = value.replace(/^git@github\.com:/i, "");
  value = value.replace(/\.git$/i, "").replace(/\/+$/, "");
  const parts = value.split("/").filter(Boolean);
  if (parts.length !== 2) return null;
  const valid = (part) =>
    /^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(part) && !part.includes("..");
  if (!valid(parts[0]) || !valid(parts[1])) return null;
  return { owner: parts[0], repo: parts[1] };
}

function fileName(path) {
  return path.split("/").pop() || path;
}

function extension(path) {
  const name = fileName(path);
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

function isEnvName(name) {
  return (
    name.length >= 2 &&
    /^[A-Z_][A-Z0-9_]*$/.test(name) &&
    !PLATFORM_ENV_VARS.has(name) &&
    !name.startsWith("GITHUB_") &&
    !name.startsWith("RUNNER_")
  );
}

function extractEnvVars(content, out) {
  for (const match of content.matchAll(/process\.env\.([A-Za-z0-9_]+)/g)) {
    if (isEnvName(match[1])) out.add(match[1]);
  }
  const patterns = [
    /process\.env\[\s*["']([A-Za-z0-9_]+)["']\s*\]/g,
    /os\.getenv\(\s*["']([A-Za-z0-9_]+)["']/g,
    /os\.environ\.get\(\s*["']([A-Za-z0-9_]+)["']/g,
    /os\.environ\[\s*["']([A-Za-z0-9_]+)["']\s*\]/g,
    /env::var(?:_os)?\(\s*["']([A-Za-z0-9_]+)["']/g,
    /os\.(?:Getenv|LookupEnv)\(\s*["']([A-Za-z0-9_]+)["']/g,
    /(?<![\w.])getenv\(\s*["']([A-Za-z0-9_]+)["']/g,
  ];
  for (const pattern of patterns) {
    for (const match of content.matchAll(pattern)) {
      if (isEnvName(match[1])) out.add(match[1]);
    }
  }
}

function looksLikePlaceholder(value) {
  const lower = value.toLowerCase();
  return [
    "example", "placeholder", "your-", "your_", "xxxx", "changeme",
    "redacted", "password", "username", "<", ">", "{", "}", "$", "*",
  ].some((marker) => lower.includes(marker));
}

// Returns the kinds of secrets found. Values are never returned.
export function secretKinds(content) {
  const kinds = [];
  // Split literals so this source file does not match its own scanner.
  const keyMarkers = [
    "-----BEGIN " + "PRIVATE KEY-----",
    "-----BEGIN RSA " + "PRIVATE KEY-----",
    "-----BEGIN EC " + "PRIVATE KEY-----",
    "-----BEGIN OPENSSH " + "PRIVATE KEY-----",
  ];
  if (keyMarkers.some((marker) => content.includes(marker))) {
    kinds.push("private key");
  }
  if (
    /\bgh[pousr]_[A-Za-z0-9_-]{30,}/.test(content) ||
    /\bgithub_pat_[A-Za-z0-9_-]{20,}/.test(content)
  ) {
    kinds.push("GitHub token");
  }
  if (/\bAKIA[A-Z0-9]{16}\b/.test(content)) kinds.push("AWS access key");
  if (/\bxox[bpar]-[A-Za-z0-9-]{10,}/.test(content)) kinds.push("Slack token");
  if (/\bsk-proj-[A-Za-z0-9_-]{20,}/.test(content) || /\bsk-[A-Za-z0-9_-]{32,}/.test(content)) {
    kinds.push("API secret key");
  }
  if (/(?<![0-9])[0-9]{8,10}:[A-Za-z0-9_-]{35}(?![A-Za-z0-9_-])/.test(content)) {
    kinds.push("Telegram bot token");
  }
  const urlPattern =
    /\b(?:mongodb(?:\+srv)?|postgres(?:ql)?|mysql|redis|amqp):\/\/([^\s"'`]+)/g;
  for (const match of content.matchAll(urlPattern)) {
    const authority = match[1];
    const at = authority.indexOf("@");
    if (at > 0) {
      const credentials = authority.slice(0, at);
      const colon = credentials.indexOf(":");
      if (colon >= 0) {
        const password = credentials.slice(colon + 1);
        if (password.length >= 4 && !looksLikePlaceholder(authority)) {
          kinds.push("database URL with password");
          break;
        }
      }
    }
  }
  return kinds;
}

function computeScore(findings) {
  const count = (severity) => findings.filter((f) => f.severity === severity).length;
  const deduction =
    Math.min(count("error") * 15, 60) +
    Math.min(count("warning") * 5, 30) +
    Math.min(count("info"), 5);
  return Math.max(0, Math.min(100, 100 - deduction));
}

export function gradeFor(score) {
  if (score >= 90) return "Excellent";
  if (score >= 75) return "Good";
  if (score >= 50) return "Needs work";
  return "Not ready";
}

/**
 * Decide whether a file's text contents are worth downloading for
 * content-based checks. Dotfiles such as .gitignore and .env.example
 * have no extension and must be included.
 */
export function shouldFetchContent(file) {
  const name = fileName(file.path);
  if ((file.size ?? 0) > 256 * 1024) return false;
  if (
    ["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "Cargo.lock", "go.sum"].includes(name)
  ) {
    return false;
  }
  if (name.endsWith(".min.js")) return false;
  // Dotfiles (.gitignore, .env.example, .dockerignore, ...) are config.
  if (name.startsWith(".")) return true;
  const ext = extension(file.path);
  return ext === "" || TEXT_EXTS.has(ext);
}

/**
 * Analyze a repository.
 * @param {object} input
 * @param {string} input.target Label shown in the report (owner/repo).
 * @param {Array<{path: string, size?: number}>} input.tree Repo files.
 * @param {Map<string, string>} input.contents Text contents by path.
 * @param {boolean} [input.truncated] True when the file tree was truncated.
 */
export function analyzeRepo({ target, tree, contents, truncated = false }) {
  const files = tree.filter((f) => f.path && !f.path.endsWith("/"));
  const names = new Set(files.map((f) => f.path));
  const has = (path) => names.has(path);
  const sizeOf = (path) => files.find((f) => f.path === path)?.size ?? 0;
  const contentOf = (path) => contents.get(path) ?? null;
  const findings = [];
  const add = (severity, code, title, detail, fix) =>
    findings.push({ severity, code, title, detail, fix });

  const extCount = (exts) => files.filter((f) => exts.includes(extension(f.path))).length;

  // Runtime detection
  const runtimes = [];
  if (has("Cargo.toml") || extCount(["rs"]) > 0) runtimes.push("Rust");
  if (has("go.mod") || extCount(["go"]) > 0) runtimes.push("Go");
  if (has("package.json") || extCount(["js", "ts", "jsx", "tsx", "mjs", "cjs"]) > 0) {
    runtimes.push("Node.js");
  }
  if (
    has("requirements.txt") || has("pyproject.toml") || has("Pipfile") ||
    has("setup.py") || extCount(["py"]) > 0
  ) {
    runtimes.push("Python");
  }
  const primaryRuntime = has("Cargo.toml")
    ? "Rust"
    : has("go.mod")
      ? "Go"
      : has("package.json")
        ? "Node.js"
        : has("requirements.txt") || has("pyproject.toml") || has("Pipfile")
          ? "Python"
          : (runtimes[0] ?? null);

  if (runtimes.length === 0) {
    add(
      "error",
      "runtime-unknown",
      "Could not detect a runtime",
      "No Cargo.toml, go.mod, package.json, requirements.txt, pyproject.toml, or source files were found. Hosting platforms will not know how to build this repo.",
      "Add the manifest for your stack (for example package.json, requirements.txt, Cargo.toml, or go.mod) at the repo root.",
    );
  }

  if (truncated) {
    add(
      "info",
      "tree-truncated",
      "This repo is very large, so the scan is partial",
      "GitHub returned a truncated file list. Checks ran on the files that were listed.",
      "For a complete scan, run the AoiRepoDoctor CLI locally.",
    );
  }

  // Lockfiles
  const nodeLockfiles = [
    "package-lock.json", "pnpm-lock.yaml", "yarn.lock", "bun.lockb", "bun.lock",
  ].filter(has);
  if (nodeLockfiles.length > 1) {
    add(
      "error",
      "multiple-lockfiles",
      `Multiple Node.js lockfiles found: ${nodeLockfiles.join(", ")}`,
      "Platforms such as Heroku fail the build when more than one package-manager lockfile is present.",
      "Keep the lockfile of the one package manager you use, delete the others from the repo, and add the deleted names to .gitignore so they do not come back.",
    );
  } else if (primaryRuntime === "Node.js" && nodeLockfiles.length === 0) {
    add(
      "warning",
      "missing-lockfile",
      "No Node.js lockfile found",
      "Without a lockfile, every deploy can install different dependency versions.",
      "Run your package manager's install once (npm install, pnpm install, or yarn) and commit the generated lockfile.",
    );
  }

  // Basic repo files
  if (!has("README.md") && !has("README")) {
    add(
      "warning",
      "missing-readme",
      "No README.md at the repo root",
      "Visitors and future you will not know what this project is or how to run it.",
      "Add a README.md with what the project does, setup steps, and required environment variables.",
    );
  } else if (sizeOf("README.md") > 0 && sizeOf("README.md") < 200) {
    add(
      "info",
      "small-readme",
      "README.md is very small",
      "A short README rarely explains setup well enough for a fresh deploy.",
      "Add setup steps, run commands, and the list of environment variables.",
    );
  }

  const gitignore = contentOf(".gitignore");
  if (!has(".gitignore")) {
    add(
      "warning",
      "missing-gitignore",
      "No .gitignore at the repo root",
      "Build output, dependencies, and secret files can be committed by accident.",
      "Add a .gitignore for your stack, including .env and your build/dependency folders.",
    );
  }
  const gitignoreHas = (needle) =>
    (gitignore ?? "")
      .split("\n")
      .some((line) => {
        const trimmed = line.trim().replace(/^\//, "");
        return trimmed === needle || trimmed === `${needle}/` || trimmed === `${needle}/*`;
      });

  if (!has("LICENSE") && !has("LICENSE.md") && !has("LICENSE.txt")) {
    add(
      "info",
      "missing-license",
      "No LICENSE file found",
      "Without a license, other people legally cannot reuse your code.",
      "Add a LICENSE file (MIT is a common choice for open-source tools and bots).",
    );
  }

  const hasCi = files.some(
    (f) => f.path.startsWith(".github/workflows/") && /\.(yml|yaml)$/.test(f.path),
  );
  if (!hasCi) {
    add(
      "info",
      "missing-ci",
      "No GitHub Actions workflow found",
      "Broken code can reach your deploy platform before anyone notices.",
      "Add a .github/workflows/ci.yml that builds and tests the project on every push.",
    );
  }

  const hasTests =
    files.some(
      (f) =>
        f.path.startsWith("tests/") ||
        f.path.includes("/tests/") ||
        fileName(f.path).startsWith("test_") ||
        fileName(f.path).endsWith("_test.go") ||
        fileName(f.path).includes(".test.") ||
        fileName(f.path).includes(".spec."),
    ) ||
    files.some((f) => {
      if (!["rs", "py", "go"].includes(extension(f.path))) return false;
      const content = contentOf(f.path) ?? "";
      return (
        content.includes("#[cfg(test)]") ||
        content.includes("\ndef test_") ||
        content.includes("\nfunc Test")
      );
    });
  if (!hasTests) {
    add(
      "info",
      "missing-tests",
      "No tests found",
      "Deploys are safer when at least the core logic is covered by tests.",
      "Add a small test suite for the most important behaviour and run it in CI.",
    );
  }

  // Deployment entrypoint
  const deployConfigs = [
    "Dockerfile", "Procfile", "heroku.yml", "render.yaml", "railway.json",
    "fly.toml", "vercel.json", "netlify.toml", "app.json", "aoi.json",
    "start", "start.sh",
  ];
  if (!deployConfigs.some(has) && runtimes.length > 0) {
    add(
      "warning",
      "missing-deploy-config",
      "No deployment config found",
      "No Dockerfile, Procfile, start script, or platform config was found. If this is a deployable app or bot, the platform may not know how to start it. Library-only repos can ignore this.",
      "Add a Dockerfile or Procfile with the exact start command for your app.",
    );
  }

  // Per-runtime checks
  if (primaryRuntime === "Node.js") {
    const packageJson = contentOf("package.json") ?? "";
    if (packageJson && !packageJson.includes('"start"') && !has("Dockerfile") && !has("Procfile")) {
      add(
        "warning",
        "missing-start-script",
        'package.json has no "start" script',
        "Most Node.js platforms start your app with `npm start` / `pnpm start`.",
        'Add a "start" script to package.json with the production start command.',
      );
    }
    if (!gitignoreHas("node_modules")) {
      add(
        "warning",
        "node-modules-not-ignored",
        "node_modules is not in .gitignore",
        "Committing node_modules makes the repo huge and deploys slow.",
        "Add `node_modules/` to .gitignore.",
      );
    }
  } else if (primaryRuntime === "Python") {
    if (!has("requirements.txt") && !has("pyproject.toml") && !has("Pipfile")) {
      add(
        "warning",
        "missing-python-deps",
        "No Python dependency file found",
        "The deploy platform cannot install your packages without requirements.txt, pyproject.toml, or a Pipfile.",
        "Add requirements.txt (pip freeze > requirements.txt) or a pyproject.toml.",
      );
    }
    const entrypoints = [
      "main.py", "app.py", "bot.py", "run.py", "__main__.py",
      "manage.py", "wsgi.py", "asgi.py",
    ];
    if (!files.some((f) => entrypoints.includes(fileName(f.path))) && !has("Dockerfile") && !has("Procfile")) {
      add(
        "warning",
        "missing-python-entrypoint",
        "No obvious Python entrypoint found",
        "No main.py, app.py, bot.py, or similar start file was found.",
        "Add a clear entrypoint file, or a Procfile/Dockerfile that shows the start command.",
      );
    }
  } else if (primaryRuntime === "Rust") {
    if (!has("Cargo.lock")) {
      add(
        "warning",
        "missing-cargo-lock",
        "Cargo.lock is not committed",
        "For applications and bots, committing Cargo.lock keeps builds reproducible.",
        "Run `cargo build` once and commit the generated Cargo.lock.",
      );
    }
    const cargoToml = contentOf("Cargo.toml") ?? "";
    if (!has("src/main.rs") && !cargoToml.includes("[[bin]]")) {
      add(
        "info",
        "rust-library-only",
        "No Rust binary target found",
        "This looks like a library crate (src/lib.rs only), so there is nothing to deploy directly.",
        "If this should run as an app or bot, add src/main.rs or a [[bin]] section to Cargo.toml.",
      );
    }
    if (!gitignoreHas("target")) {
      add(
        "warning",
        "target-not-ignored",
        "target/ is not in .gitignore",
        "Rust build output is large and should never be committed.",
        "Add `/target` to .gitignore.",
      );
    }
  } else if (primaryRuntime === "Go") {
    const goMod = contentOf("go.mod") ?? "";
    if (goMod.includes("require") && !has("go.sum")) {
      add(
        "warning",
        "missing-go-sum",
        "go.sum is missing",
        "Go builds need go.sum to verify module downloads.",
        "Run `go mod tidy` and commit go.sum.",
      );
    }
    if (!files.some((f) => fileName(f.path) == "main.go")) {
      add(
        "info",
        "missing-go-main",
        "No main.go found",
        "This looks like a Go library rather than a deployable program.",
        "If this should run as a service, add a main package (main.go).",
      );
    }
  }

  // Large files
  for (const file of files.filter((f) => (f.size ?? 0) > 50 * 1024 * 1024).slice(0, 5)) {
    add(
      "error",
      "file-too-large",
      `Very large file: ${file.path} (${((file.size ?? 0) / 1048576).toFixed(1)} MB)`,
      "GitHub rejects files over 100 MB and large files make every clone and deploy slow.",
      "Remove the file from the repo, host it as a release asset or external download, and add it to .gitignore.",
    );
  }

  // .env present in the repo
  if (has(".env")) {
    add(
      "error",
      "env-file-present",
      "A .env file is committed in this repo",
      "Anyone who can see the repo can read the secrets inside it.",
      "Remove .env from git, commit only .env.example with empty values, and rotate every secret that was in it.",
    );
  }

  // Environment variables used vs documented
  const used = new Set();
  for (const file of files) {
    if (!CODE_EXTS.has(extension(file.path))) continue;
    const content = contentOf(file.path);
    if (content) extractEnvVars(content, used);
  }
  if (used.size > 0) {
    const examplePath = [".env.example", "sample.env", ".env.sample"].find(has);
    if (!examplePath) {
      const names = [...used].sort().slice(0, 20);
      add(
        "warning",
        "missing-env-example",
        "Code uses environment variables but there is no .env.example",
        `Variables found in code: ${names.join(", ")}${used.size > 20 ? ", …" : ""}`,
        "Add a .env.example listing every variable name with empty or dummy values (never real secrets).",
      );
    } else {
      const documented = new Set(
        (contentOf(examplePath) ?? "")
          .split("\n")
          .map((line) => line.trim().replace(/^export\s+/, ""))
          .filter((line) => line && !line.startsWith("#") && line.includes("="))
          .map((line) => line.split("=")[0].trim()),
      );
      const missing = [...used].filter((name) => !documented.has(name)).sort().slice(0, 20);
      if (missing.length > 0) {
        add(
          "warning",
          "undocumented-env-vars",
          "Some environment variables are missing from .env.example",
          `Not documented: ${missing.join(", ")}`,
          "Add these names to .env.example so a fresh deploy knows what to configure.",
        );
      }
    }
  }

  // Possible secrets (values never reported)
  for (const file of files) {
    const name = fileName(file.path);
    if (SKIP_SECRET_FILES.has(name) || name.endsWith(".min.js")) continue;
    const ext = extension(file.path);
    if (ext && !TEXT_EXTS.has(ext)) continue;
    const content = contentOf(file.path);
    if (!content) continue;
    for (const kind of secretKinds(content)) {
      add(
        "error",
        "possible-secret",
        `Possible ${kind} in ${file.path}`,
        "The value is intentionally not shown here. Since this file is on GitHub, treat the secret as exposed.",
        "Remove the secret from the code, load it from an environment variable instead, and rotate/revoke the exposed secret.",
      );
    }
  }

  const order = { error: 0, warning: 1, info: 2 };
  findings.sort((a, b) => order[a.severity] - order[b.severity]);

  const score = computeScore(findings);
  return {
    target,
    runtimes,
    primaryRuntime,
    filesScanned: files.length,
    findings,
    score,
    grade: gradeFor(score),
    errors: findings.filter((f) => f.severity === "error").length,
    warnings: findings.filter((f) => f.severity === "warning").length,
    info: findings.filter((f) => f.severity === "info").length,
  };
}
