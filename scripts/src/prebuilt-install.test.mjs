import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import {
  chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync,
  readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import test from "node:test";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const unix = process.platform !== "win32";
const targets = [
  ["Linux", "x86_64", "x86_64-unknown-linux-gnu"],
  ["Linux", "aarch64", "aarch64-unknown-linux-gnu"],
  ["Darwin", "x86_64", "x86_64-apple-darwin"],
  ["Darwin", "arm64", "aarch64-apple-darwin"],
];
const winTarget = "x86_64-pc-windows-msvc";

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { encoding: "utf8", ...options });
  if (result.error) throw result.error;
  return result;
}

function fixture(t) {
  const dir = mkdtempSync(join(tmpdir(), "nomo-prebuilt-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const releases = join(dir, "releases");
  const mock = join(dir, "mock");
  const home = join(dir, "home with spaces");
  mkdirSync(mock);
  mkdirSync(home);
  writeFileSync(join(mock, "uname"), '#!/bin/sh\ncase "$1" in\n-s) echo "$MOCK_OS" ;;\n-m) echo "$MOCK_ARCH" ;;\nesac\n');
  writeFileSync(join(mock, "sysctl"), '#!/bin/sh\necho 0\n');
  writeFileSync(join(mock, "sudo"), '#!/bin/sh\necho unexpected sudo >&2\nexit 99\n');
  for (const name of readdirSync(mock)) chmodSync(join(mock, name), 0o755);

  const f = { dir, releases, mock, home, installed: join(home, ".local", "bin", "nomo-tui") };

  f.rehash = (version) => {
    const release = join(releases, "download", "v" + version);
    const names = readdirSync(release).filter((n) => n !== "SHA256SUMS").sort();
    const sums = names.map((n) =>
      createHash("sha256").update(readFileSync(join(release, n))).digest("hex") + "  " + n + "\n"
    ).join("");
    writeFileSync(join(release, "SHA256SUMS"), sums);
    mkdirSync(join(releases, "latest", "download"), { recursive: true });
    if (version === "1.2.0") copyFileSync(join(release, "SHA256SUMS"), join(releases, "latest", "download", "SHA256SUMS"));
  };

  f.archive = (version, target) =>
    join(releases, "download", "v" + version, "nomo-" + version + "-" + target + (target === winTarget ? ".zip" : ".tar.gz"));

  f.pack = (version, target, layout = "flat") => {
    const release = dirname(f.archive(version, target));
    mkdirSync(release, { recursive: true });
    const stage = mkdtempSync(join(dir, "stage-"));
    const top = "nomo-" + version + "-" + target;
    const folder = layout === "nested" ? join(stage, top) : stage;
    if (layout === "nested") mkdirSync(folder);
    if (layout === "symlink") symlinkSync("/etc/passwd", join(folder, "nomo-tui"));
    else if (layout !== "missing") writeFileSync(join(folder, "nomo-tui"), "binary " + version + " " + target + "\n");
    writeFileSync(join(folder, "LICENSE"), "Apache-2.0\n");
    rmSync(f.archive(version, target), { force: true });
    const args = ["-czf", f.archive(version, target), "-C", stage];
    if (layout === "dot") args.push(".");
    else args.push(...readdirSync(stage));
    const result = run("tar", args);
    assert.equal(result.status, 0, result.stderr);
  };

  f.packZip = (version, layout = "flat") => {
    const release = dirname(f.archive(version, winTarget));
    mkdirSync(release, { recursive: true });
    const stage = mkdtempSync(join(dir, "zip-"));
    const top = "nomo-" + version + "-" + winTarget;
    const folder = layout === "nested" ? join(stage, top) : stage;
    if (layout === "nested") mkdirSync(folder);
    if (layout !== "missing") writeFileSync(join(folder, "nomo-tui.exe"), "windows " + version + "\n");
    writeFileSync(join(folder, "LICENSE"), "Apache-2.0\n");
    const code = [
      "import os,sys,zipfile",
      "with zipfile.ZipFile(sys.argv[1],'w') as z:",
      "  for base, dirs, files in os.walk(sys.argv[2]):",
      "    for name in files:",
      "      p=os.path.join(base,name)",
      "      z.write(p,os.path.relpath(p,sys.argv[2]))",
    ].join("\n");
    const result = run("python3", ["-c", code, f.archive(version, winTarget), stage]);
    assert.equal(result.status, 0, result.stderr);
  };

  f.sums = (version = "1.2.0") => join(releases, "download", "v" + version, "SHA256SUMS");
  f.env = (extra = {}) => {
    const env = { ...process.env };
    for (const key of ["NOMO_VERSION", "NOMO_INSTALL_DIR", "NOMO_RELEASE_BASE_URL"]) delete env[key];
    return {
      ...env,
      HOME: home,
      PATH: mock + ":" + process.env.PATH,
      MOCK_OS: "Linux",
      MOCK_ARCH: "x86_64",
      NOMO_RELEASE_BASE_URL: pathToFileURL(releases).href,
      ...extra,
    };
  };
  f.install = (args = [], extra = {}) =>
    run("sh", [join(root, "install.sh"), ...args], { env: f.env(extra) });
  for (const version of ["1.1.0", "1.2.0"]) {
    for (const [, , target] of targets) f.pack(version, target);
    const py = run("python3", ["--version"]);
    if (py.status === 0) f.packZip(version);
    f.rehash(version);
  }
  f.rehash("1.2.0");
  return f;
}

function ok(result) {
  assert.equal(result.status, 0, result.stdout + result.stderr);
}
function fails(result, pattern) {
  assert.notEqual(result.status, 0, result.stdout + result.stderr);
  if (pattern) assert.match(result.stdout + result.stderr, pattern);
}

test("install.sh installs the latest release for every supported platform", { skip: !unix }, (t) => {
  const f = fixture(t);
  const original = join(f.home, ".local", "bin");
  mkdirSync(original, { recursive: true });
  writeFileSync(join(original, "nomo"), "existing CLI");
  for (const [os, arch, target] of targets) {
    ok(f.install([], { MOCK_OS: os, MOCK_ARCH: arch }));
    assert.equal(readFileSync(f.installed, "utf8"), "binary 1.2.0 " + target + "\n");
    assert.equal(statSync(f.installed).mode & 0o777, 0o755);
  }
  assert.equal(readFileSync(join(original, "nomo"), "utf8"), "existing CLI");
  assert.deepEqual(readdirSync(original).sort(), ["nomo", "nomo-tui"]);
});

test("install.sh supports pinned versions, custom directories and nested archives", { skip: !unix }, (t) => {
  const f = fixture(t);
  const custom = join(f.dir, "custom bin");
  ok(f.install([], { NOMO_VERSION: "1.1.0", NOMO_INSTALL_DIR: custom }));
  assert.match(readFileSync(join(custom, "nomo-tui"), "utf8"), /1\.1\.0/);
  assert.equal(existsSync(f.installed), false);

  const target = targets[0][2];
  for (const layout of ["nested", "dot"]) {
    f.pack("1.1.0", target, layout);
    f.rehash("1.1.0");
    ok(f.install(["--version", "v1.1.0", "--install-dir", custom]));
    assert.match(readFileSync(join(custom, "nomo-tui"), "utf8"), /1\.1\.0/);
  }
  const sums = f.sums("1.1.0");
  writeFileSync(sums, readFileSync(sums, "utf8").trimEnd().split("\n").map((line) => {
    const [hash, name] = line.split("  ");
    return hash.toUpperCase() + " *" + name + "\r\n";
  }).join(""));
  ok(f.install(["--version", "1.1.0"]));
});

test("install.sh rejects invalid downloads and preserves an existing installation", { skip: !unix }, (t) => {
  const f = fixture(t);
  ok(f.install(["--version", "1.1.0"]));
  const before = readFileSync(f.installed, "utf8");
  const target = targets[0][2];
  const archive = f.archive("1.2.0", target);
  const sumsPath = join(f.releases, "latest", "download", "SHA256SUMS");
  const originalSums = readFileSync(sumsPath, "utf8");
  const unchanged = () => assert.equal(readFileSync(f.installed, "utf8"), before);

  writeFileSync(archive, "tampered");
  fails(f.install(), /SHA-256 mismatch/);
  unchanged();
  f.pack("1.2.0", target);

  const line = originalSums.split("\n").find((l) => l.includes(target));
  writeFileSync(sumsPath, originalSums + line + "\n");
  fails(f.install(), /duplicate/);
  unchanged();

  writeFileSync(sumsPath, originalSums.replace(line, "invalid  " + line.split("  ")[1]));
  fails(f.install(), /checksum/);
  unchanged();

  writeFileSync(sumsPath, "");
  fails(f.install(), /no archive/);
  writeFileSync(sumsPath, originalSums);

  for (const layout of ["symlink", "missing"]) {
    f.pack("1.2.0", target, layout);
    f.rehash("1.2.0");
    fails(f.install(), /not a regular file|exactly one/);
    unchanged();
  }
  rmSync(archive);
  fails(f.install(), /could not download/);
  unchanged();

  fails(f.install([], { MOCK_OS: "FreeBSD" }), /unsupported operating system/);
  fails(f.install([], { MOCK_ARCH: "riscv64" }), /unsupported architecture/);
  fails(f.install(["--version", "../../bad"]), /invalid version/);
  fails(f.install([], { NOMO_RELEASE_BASE_URL: "http://example.invalid" }), /must use https/);
  unchanged();
});

const pwsh = (() => {
  if (!unix) return null;
  const command = process.env.PWSH || "pwsh";
  const result = spawnSync(command, ["-NoProfile", "-Command", "exit 0"]);
  return result.status === 0 ? command : null;
})();
const python = unix && spawnSync("python3", ["--version"]).status === 0;

test("install.ps1 installs verified Windows archives and rejects failures", {
  skip: !unix ? "fixture uses Unix tools" : !pwsh ? "pwsh is not installed" : !python ? "python3 is not installed" : false,
}, (t) => {
  const f = fixture(t);
  const install = (args = [], extra = {}) => {
    const script = join(root, "install.ps1").replaceAll("'", "''");
    const params = [];
    for (let i = 0; i < args.length; i += 2) {
      params.push(args[i], "'" + args[i + 1].replaceAll("'", "''") + "'");
    }
    return run(pwsh, ["-NoProfile", "-NonInteractive", "-Command",
      "$ErrorActionPreference='Stop'; & '" + script + "' " + params.join(" ")],
      { env: f.env({ PROCESSOR_ARCHITECTURE: "AMD64", PROCESSOR_ARCHITEW6432: "", ...extra }) });
  };

  const dest = join(f.home, ".local", "bin", "nomo-tui.exe");
  ok(install());
  assert.equal(readFileSync(dest, "utf8"), "windows 1.2.0\n");

  const custom = join(f.dir, "windows custom");
  ok(install([], { NOMO_VERSION: "v1.1.0", NOMO_INSTALL_DIR: custom }));
  assert.equal(readFileSync(join(custom, "nomo-tui.exe"), "utf8"), "windows 1.1.0\n");

  f.packZip("1.1.0", "nested");
  f.rehash("1.1.0");
  ok(install(["-Version", "1.1.0", "-InstallDir", custom]));

  const sums = f.sums("1.1.0");
  const saved = readFileSync(sums, "utf8");
  writeFileSync(sums, saved + saved.split("\n").find((l) => l.includes(winTarget)) + "\n");
  fails(install(["-Version", "1.1.0"]), /duplicate/);
  writeFileSync(sums, saved);

  writeFileSync(f.archive("1.2.0", winTarget), "tampered");
  fails(install(), /SHA-256 mismatch/);
  assert.equal(readFileSync(dest, "utf8"), "windows 1.2.0\n");

  f.packZip("1.2.0", "missing");
  f.rehash("1.2.0");
  fails(install(), /exactly one/);

  fails(install([], { PROCESSOR_ARCHITECTURE: "ARM64" }), /Unsupported Windows architecture/);
  fails(install(["-Version", "../../bad"]), /Invalid version/);
  assert.equal(readFileSync(dest, "utf8"), "windows 1.2.0\n");
  assert.deepEqual(readdirSync(dirname(dest)), ["nomo-tui.exe"]);
});
