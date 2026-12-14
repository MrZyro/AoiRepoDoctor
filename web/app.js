import { analyzeRepo, parseRepoInput } from "./scanner.js";

const MAX_CONTENT_FILES = 80;
const MAX_FILE_BYTES = 256 * 1024;
const FETCH_BATCH = 8;

const form = document.getElementById("scan-form");
const input = document.getElementById("repo-input");
const button = document.getElementById("scan-button");
const status = document.getElementById("status");
const reportSection = document.getElementById("report");
const findingsEl = document.getElementById("findings");
const noFindingsEl = document.getElementById("no-findings");

let currentReport = null;
let currentFilter = "all";

function setStatus(message, isError = false) {
  status.textContent = message;
  status.classList.toggle("is-error", isError);
}

async function githubJson(url) {
  const response = await fetch(url, {
    headers: { Accept: "application/vnd.github+json" },
  });
  if (response.status === 404) {
    throw new Error("Repository not found. Check the name — private repos are not supported.");
  }
  if (response.status === 403 || response.status === 429) {
    throw new Error(
      "GitHub API rate limit reached for your network. Wait a few minutes and try again, or run the CLI locally.",
    );
  }
  if (!response.ok) {
    throw new Error(`GitHub API error (${response.status}). Please try again.`);
  }
  return response.json();
}

function shouldFetchContent(file) {
  const name = file.path.split("/").pop();
  if ((file.size ?? 0) > MAX_FILE_BYTES) return false;
  if (["package-lock.json", "pnpm-lock.yaml", "yarn.lock", "Cargo.lock", "go.sum"].includes(name)) {
    return false;
  }
  if (name.endsWith(".min.js")) return false;
  const ext = name.includes(".") ? name.split(".").pop().toLowerCase() : "";
  const textExts = new Set([
    "rs", "py", "js", "ts", "jsx", "tsx", "mjs", "cjs", "go", "php", "rb",
    "java", "json", "toml", "yaml", "yml", "md", "txt", "sh", "env", "cfg",
    "ini", "xml",
  ]);
  return ext === "" || textExts.has(ext);
}

function contentPriority(file) {
  // Root config files first, then source folders, then everything else.
  const depth = file.path.split("/").length;
  const rootBonus = depth === 1 ? 0 : 100;
  const sourceBonus = /^(src|app|lib|bot|plugins|modules)\//.test(file.path) ? 10 : 50;
  return rootBonus + sourceBonus + depth;
}

async function fetchContents(owner, repo, branch, tree) {
  const candidates = tree
    .filter(shouldFetchContent)
    .sort((a, b) => contentPriority(a) - contentPriority(b))
    .slice(0, MAX_CONTENT_FILES);
  const contents = new Map();
  for (let i = 0; i < candidates.length; i += FETCH_BATCH) {
    const batch = candidates.slice(i, i + FETCH_BATCH);
    await Promise.all(
      batch.map(async (file) => {
        const encodedPath = file.path.split("/").map(encodeURIComponent).join("/");
        const url = `https://raw.githubusercontent.com/${owner}/${repo}/${encodeURIComponent(branch)}/${encodedPath}`;
        try {
          const response = await fetch(url);
          if (response.ok) contents.set(file.path, await response.text());
        } catch {
          // A file that fails to load simply skips content-based checks.
        }
      }),
    );
    setStatus(
      `Reading files… ${Math.min(i + FETCH_BATCH, candidates.length)}/${candidates.length}`,
    );
  }
  return contents;
}

async function scan(owner, repo) {
  setStatus("Fetching repository…");
  const meta = await githubJson(`https://api.github.com/repos/${owner}/${repo}`);
  const branch = meta.default_branch || "main";

  setStatus("Listing files…");
  const treeData = await githubJson(
    `https://api.github.com/repos/${owner}/${repo}/git/trees/${encodeURIComponent(branch)}?recursive=1`,
  );
  const tree = (treeData.tree || [])
    .filter((entry) => entry.type === "blob")
    .map((entry) => ({ path: entry.path, size: entry.size ?? 0 }));

  const contents = await fetchContents(owner, repo, branch, tree);
  setStatus("Running checks…");
  return analyzeRepo({
    target: `${owner}/${repo}`,
    tree,
    contents,
    truncated: Boolean(treeData.truncated),
  });
}

function escapeHtml(value) {
  return String(value)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function scoreColor(score) {
  if (score >= 75) return "#34d399";
  if (score >= 50) return "#fbbf24";
  return "#f87171";
}

function renderFindings() {
  if (!currentReport) return;
  const visible = currentReport.findings.filter(
    (f) => currentFilter === "all" || f.severity === currentFilter,
  );
  findingsEl.innerHTML = visible
    .map(
      (f) => `
      <article class="finding finding-${f.severity}">
        <div class="finding-head">
          <span class="severity severity-${f.severity}">${f.severity}</span>
          <span class="finding-code">[${escapeHtml(f.code)}]</span>
        </div>
        <h3>${escapeHtml(f.title)}</h3>
        ${f.detail ? `<p>${escapeHtml(f.detail)}</p>` : ""}
        ${f.fix ? `<p class="fix"><strong>Fix:</strong> ${escapeHtml(f.fix)}</p>` : ""}
      </article>`,
    )
    .join("");
  noFindingsEl.hidden = visible.length !== 0;
  noFindingsEl.textContent =
    currentReport.findings.length === 0
      ? "No problems found. This repo looks ready to deploy."
      : `No ${currentFilter} findings.`;
}

function renderReport(report) {
  currentReport = report;
  document.getElementById("report-title").textContent = report.target;
  document.getElementById("report-grade").textContent =
    `${report.grade} — ${report.score}/100`;
  document.getElementById("report-grade").style.color = scoreColor(report.score);
  document.getElementById("meta-runtime").textContent = report.primaryRuntime
    ? report.runtimes.length > 1
      ? `${report.primaryRuntime} (+${report.runtimes.length - 1} more)`
      : report.primaryRuntime
    : "Unknown";
  document.getElementById("meta-files").textContent = String(report.filesScanned);
  document.getElementById("meta-errors").textContent = String(report.errors);
  document.getElementById("meta-warnings").textContent = String(report.warnings);
  document.getElementById("meta-info").textContent = String(report.info);
  document.getElementById("open-repo").href = `https://github.com/${report.target}`;

  const ring = document.getElementById("ring-value");
  const circumference = 326.7;
  ring.style.stroke = scoreColor(report.score);
  ring.style.strokeDashoffset = String(circumference);
  requestAnimationFrame(() => {
    ring.style.strokeDashoffset = String(
      circumference * (1 - report.score / 100),
    );
  });

  const scoreEl = document.getElementById("score-number");
  const start = performance.now();
  const animate = (now) => {
    const progress = Math.min(1, (now - start) / 800);
    scoreEl.textContent = String(Math.round(report.score * progress));
    if (progress < 1) requestAnimationFrame(animate);
  };
  requestAnimationFrame(animate);

  renderFindings();
  reportSection.hidden = false;
  reportSection.scrollIntoView({ behavior: "smooth", block: "start" });
}

function reportAsText(report) {
  const lines = [
    `AoiRepoDoctor report for ${report.target}`,
    `Score: ${report.score}/100 (${report.grade})`,
    `Runtime: ${report.primaryRuntime ?? "unknown"} · Files scanned: ${report.filesScanned}`,
    `Errors: ${report.errors} · Warnings: ${report.warnings} · Info: ${report.info}`,
    "",
  ];
  for (const f of report.findings) {
    lines.push(`${f.severity.toUpperCase()} [${f.code}] ${f.title}`);
    if (f.detail) lines.push(`  ${f.detail}`);
    if (f.fix) lines.push(`  Fix: ${f.fix}`);
  }
  if (report.findings.length === 0) lines.push("No problems found.");
  lines.push("", "Scanned with AoiRepoDoctor");
  return lines.join("\n");
}

async function copyText(text, successMessage) {
  try {
    await navigator.clipboard.writeText(text);
    setStatus(successMessage);
  } catch {
    setStatus("Copy failed — your browser blocked clipboard access.", true);
  }
}

async function runScan(rawInput) {
  const parsed = parseRepoInput(rawInput);
  if (!parsed) {
    setStatus("Enter a GitHub repo like owner/repo or a full github.com URL.", true);
    return;
  }
  button.disabled = true;
  button.textContent = "Scanning…";
  try {
    const report = await scan(parsed.owner, parsed.repo);
    renderReport(report);
    setStatus("");
    const url = new URL(window.location.href);
    url.searchParams.set("repo", `${parsed.owner}/${parsed.repo}`);
    window.history.replaceState({}, "", url);
  } catch (error) {
    setStatus(error.message || "Something went wrong while scanning.", true);
  } finally {
    button.disabled = false;
    button.textContent = "Scan repo";
  }
}

form.addEventListener("submit", (event) => {
  event.preventDefault();
  runScan(input.value);
});

for (const chip of document.querySelectorAll(".chip")) {
  chip.addEventListener("click", () => {
    input.value = chip.dataset.repo;
    runScan(chip.dataset.repo);
  });
}

for (const filterButton of document.querySelectorAll(".filter")) {
  filterButton.addEventListener("click", () => {
    document
      .querySelectorAll(".filter")
      .forEach((b) => b.classList.toggle("is-active", b === filterButton));
    currentFilter = filterButton.dataset.filter;
    renderFindings();
  });
}

document.getElementById("copy-report").addEventListener("click", () => {
  if (currentReport) copyText(reportAsText(currentReport), "Report copied.");
});

document.getElementById("copy-link").addEventListener("click", () => {
  copyText(window.location.href, "Share link copied.");
});

// Auto-scan when arriving from a share link like ?repo=owner/repo
const initialRepo = new URLSearchParams(window.location.search).get("repo");
if (initialRepo) {
  input.value = initialRepo;
  runScan(initialRepo);
}
