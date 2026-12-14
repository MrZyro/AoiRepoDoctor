import assert from "node:assert/strict";
import test from "node:test";
import { analyzeRepo, parseRepoInput, shouldFetchContent } from "../scanner.js";

function repo(files) {
  return {
    target: "test/repo",
    tree: Object.entries(files).map(([path, content]) => ({
      path,
      size: content.length,
    })),
    contents: new Map(Object.entries(files)),
  };
}

const codes = (report) => report.findings.map((f) => f.code);

test("parses GitHub URLs and owner/repo shorthand", () => {
  assert.deepEqual(parseRepoInput("https://github.com/MrZyro/AoiRepoDoctor"), {
    owner: "MrZyro",
    repo: "AoiRepoDoctor",
  });
  assert.deepEqual(parseRepoInput("MrZyro/AoiRepoDoctor.git"), {
    owner: "MrZyro",
    repo: "AoiRepoDoctor",
  });
  assert.equal(parseRepoInput("https://example.com/a/b"), null);
  assert.equal(parseRepoInput("just-a-name"), null);
});

test("detects multiple lockfiles", () => {
  const report = analyzeRepo(
    repo({
      "package.json": '{"scripts":{"start":"node index.js"}}',
      "package-lock.json": "{}",
      "pnpm-lock.yaml": "lockfileVersion: '9.0'\n",
      "index.js": "console.log('hi');\n",
    }),
  );
  assert.equal(report.primaryRuntime, "Node.js");
  assert.ok(codes(report).includes("multiple-lockfiles"));
  assert.ok(report.errors >= 1);
});

test("detects undocumented env vars in Rust code", () => {
  const report = analyzeRepo(
    repo({
      "Cargo.toml": '[package]\nname = "bot"\n',
      "Cargo.lock": "# lock\n",
      // Assembled at runtime so this file does not trip the env-var scanner.
      "src/main.rs": 'fn main() { let _ = std::env::var("' + "BOT" + '_TOKEN"); }\n',
    }),
  );
  assert.equal(report.primaryRuntime, "Rust");
  assert.ok(codes(report).includes("missing-env-example"));
});

test("secret is reported without printing the value", () => {
  // Build the fake token at runtime so this source file stays clean.
  const fakeToken = "ghp_" + "a".repeat(36);
  const report = analyzeRepo(
    repo({
      "requirements.txt": "requests\n",
      "main.py": `TOKEN = "${fakeToken}"\n`,
    }),
  );
  assert.ok(codes(report).includes("possible-secret"));
  assert.ok(!JSON.stringify(report).includes(fakeToken));
});

test("clean Node repo scores high", () => {
  const report = analyzeRepo(
    repo({
      "package.json": '{"scripts":{"start":"node index.js"}}',
      "package-lock.json": "{}",
      "index.js": "console.log('hi');\n",
      "README.md": "# App\n\n" + "Setup and usage notes. ".repeat(20),
      ".gitignore": "node_modules/\n.env\n",
      LICENSE: "MIT\n",
      Dockerfile: 'FROM node:22-slim\nCMD ["node", "index.js"]\n',
      ".github/workflows/ci.yml": "name: CI\non: [push]\n",
      "index.test.js": "// tests\n",
    }),
  );
  assert.equal(report.errors, 0);
  assert.ok(report.score >= 90, `score was ${report.score}`);
});

test("committed .env is an error on the web scanner", () => {
  const report = analyzeRepo(
    repo({
      "requirements.txt": "requests\n",
      "main.py": "print('hi')\n",
      ".env": "BOT_TOKEN=dummy\n",
    }),
  );
  assert.ok(codes(report).includes("env-file-present"));
  assert.ok(report.errors >= 1);
});

test("dotfiles are fetched for content checks", () => {
  // Regression: .gitignore and .env.example were skipped because their
  // names were misread as having an extension, causing false warnings.
  assert.equal(shouldFetchContent({ path: ".gitignore", size: 29 }), true);
  assert.equal(shouldFetchContent({ path: ".env.example", size: 20 }), true);
  assert.equal(shouldFetchContent({ path: "Dockerfile", size: 100 }), true);
  assert.equal(shouldFetchContent({ path: "src/main.rs", size: 100 }), true);
  assert.equal(shouldFetchContent({ path: "package-lock.json", size: 100 }), false);
  assert.equal(shouldFetchContent({ path: "logo.png", size: 100 }), false);
  assert.equal(shouldFetchContent({ path: "big.js", size: 300 * 1024 }), false);
});
