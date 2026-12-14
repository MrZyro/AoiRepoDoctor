# AoiRepoDoctor Web UI

A static web UI for [AoiRepoDoctor](../README.md). Paste a public GitHub
repo and get a deploy-readiness report in the browser.

There is **no backend and no build step**: the page calls the public GitHub
API for the file tree, reads a limited set of text files from
`raw.githubusercontent.com`, and runs the same checks as the Rust CLI in
[`scanner.js`](scanner.js). Secret values are never displayed.

## Run locally

```bash
cd web
python3 -m http.server 8000
# open http://localhost:8000
```

Any static file server works. Opening `index.html` directly from disk will
not work because the page uses ES modules.

## Deploy on GitHub Pages (recommended)

This repo ships a workflow at `.github/workflows/pages.yml` that publishes
this folder on every push to `main`.

One-time setup:

1. Open the repo on GitHub → **Settings** → **Pages**.
2. Under **Build and deployment**, set **Source** to **GitHub Actions**.
3. Push to `main` (or run the "Deploy web UI to GitHub Pages" workflow
   manually from the Actions tab).

The site goes live at `https://mrzyro.github.io/AoiRepoDoctor/`.

## Deploy on Vercel

Import the repo in Vercel and set **Root Directory** to `web`. No build
command or output directory settings are needed.

## Tests

```bash
node --test web/tests/*.test.mjs
```

## Limits

- Public repositories only.
- The unauthenticated GitHub API allows about 60 requests per hour per IP;
  each scan uses 2 API requests plus raw file downloads.
- Content checks read at most 80 text files of up to 256 KB each. For very
  large repos, use the CLI for a complete scan.
