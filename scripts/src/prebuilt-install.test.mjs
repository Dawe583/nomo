import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { spawnSync } from "node:child_process";
import {
  chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync,
  readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { delimiter } from "node:path";
import { dirname, isAbsolute, join, resolve } from "node:path";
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
  writeFileSync(join(mock, "ldd"), '#!/bin/sh\nif [ "$MOCK_LIBC" = musl ]; then\n  echo "musl libc" >&2\n  exit 1\nfi\necho "ldd (GNU libc) 2.41"\n');
  writeFileSync(join(mock, "sudo"), '#!/bin/sh\necho unexpected sudo >&2\nexit 99\n');
  for (const name of readdirSync(mock)) chmodSync(join(mock, name), 0o755);

  const f = { dir, releases, mock, home, installed: join(home, ".local", "bin", "nomo-tui") };

  f.rehash = (version) => {
    const release = join(releases, "download", "v" + version);
    const names = readdirSync(release).filter((n) => n !== "SHA256SUMS" && n !== "SHA256SUMS.minisig").sort();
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
    for (const key of ["NOMO_VERSION", "NOMO_INSTALL_DIR", "NOMO_RELEASE_BASE_URL", "NOMO_LIBC", "NOMO_MINISIGN_PUBLIC_KEY"]) delete env[key];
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

test("install.sh selects musl automatically or by user choice", { skip: !unix }, (t) => {
  const f = fixture(t);
  for (const arch of ["x86_64", "aarch64"]) {
    f.pack("1.2.0", arch + "-unknown-linux-musl");
  }
  f.rehash("1.2.0");
  const check = (args, extra, target) => {
    ok(f.install(args, extra));
    assert.equal(readFileSync(f.installed, "utf8"), "binary 1.2.0 " + target + "\n");
  };
  check([], { MOCK_LIBC: "musl" }, "x86_64-unknown-linux-musl");
  check([], { MOCK_LIBC: "musl", MOCK_ARCH: "aarch64" }, "aarch64-unknown-linux-musl");
  check([], { MOCK_LIBC: "musl", NOMO_LIBC: "gnu" }, "x86_64-unknown-linux-gnu");
  check([], { NOMO_LIBC: "musl" }, "x86_64-unknown-linux-musl");
  check([], { NOMO_LIBC: "musl", MOCK_ARCH: "aarch64" }, "aarch64-unknown-linux-musl");
  check(["--libc", "gnu"], { NOMO_LIBC: "musl" }, "x86_64-unknown-linux-gnu");
  check([], { MOCK_OS: "Darwin", MOCK_LIBC: "musl" }, "x86_64-apple-darwin");
  fails(f.install([], { NOMO_LIBC: "invalid" }), /invalid NOMO_LIBC/);

  // An explicitly selected variant must not silently fall back to another one.
  fails(f.install(["--version", "1.1.0", "--libc", "musl"]), /missing, duplicate or invalid checksum/);
  assert.equal(readFileSync(f.installed, "utf8"), "binary 1.2.0 x86_64-apple-darwin\n");
});

function signingFixture(f) {
  const pair = generateKeyPairSync("ed25519");
  const id = randomBytes(8);
  const raw = Buffer.from(pair.publicKey.export({ format: "jwk" }).x, "base64url");
  const key = Buffer.concat([Buffer.from("Ed"), id, raw]).toString("base64");
  const keyFile = join(f.dir, "test key.pub");
  writeFileSync(keyFile, "untrusted comment: temporary test key\n" + key + "\n");

  const real = process.env.MINISIGN || "minisign";
  const available = spawnSync(real, ["-v"]).status === 0;
  const executable = join(f.mock, "minisign");
  if (available) {
    let found = real;
    if (!isAbsolute(real)) {
      found = process.env.PATH.split(delimiter).map((d) => join(d, real)).find((p) => existsSync(p));
    }
    writeFileSync(executable, "#!/bin/sh\nexec '" + found.replaceAll("'", "'\\''") + "' \"$@\"\n");
  } else {
    // Verify the same prehashed minisign format when minisign is not installed.
    const verifier = [
      "const fs=require('fs'),c=require('crypto');",
      "const a=process.argv.slice(2),get=k=>a[a.indexOf(k)+1];",
      "try{",
      "const key=a.includes('-p')?fs.readFileSync(get('-p'),'utf8').trim().split(/\\r?\\n/)[1]:get('-P');",
      "const pub=Buffer.from(key,'base64'),lines=fs.readFileSync(get('-x'),'utf8').split(/\\r?\\n/);",
      "const sig=Buffer.from(lines[1],'base64');",
      "if(sig.subarray(0,2).toString()!=='ED'||!sig.subarray(2,10).equals(pub.subarray(2,10)))throw Error('key');",
      "const k=c.createPublicKey({key:{kty:'OKP',crv:'Ed25519',x:pub.subarray(10).toString('base64url')},format:'jwk'});",
      "const h=c.createHash('blake2b512').update(fs.readFileSync(get('-m'))).digest();",
      "if(!c.verify(null,h,k,sig.subarray(10)))throw Error('signature');",
      "const trusted=Buffer.from(lines[2].slice('trusted comment: '.length));",
      "if(!c.verify(null,Buffer.concat([sig.subarray(10),trusted]),k,Buffer.from(lines[3],'base64')))throw Error('comment');",
      "}catch{process.exit(1)}",
    ].join("\n");
    const verifierPath = join(f.dir, "verify-minisign.cjs");
    writeFileSync(verifierPath, verifier);
    const quote = (v) => "'" + v.replaceAll("'", "'\\''") + "'";
    writeFileSync(executable, "#!/bin/sh\nexec " + quote(process.execPath) + " " + quote(verifierPath) + ' "$@"\n');
  }
  chmodSync(executable, 0o755);

  const signature = (version = "1.2.0") => join(dirname(f.sums(version)), "SHA256SUMS.minisig");
  const signRelease = (version = "1.2.0") => {
    const hash = createHash("blake2b512").update(readFileSync(f.sums(version))).digest();
    const sig = sign(null, hash, pair.privateKey);
    const trusted = "temporary test signature";
    const global = sign(null, Buffer.concat([sig, Buffer.from(trusted)]), pair.privateKey);
    writeFileSync(signature(version), [
      "untrusted comment: temporary test signature",
      Buffer.concat([Buffer.from("ED"), id, sig]).toString("base64"),
      "trusted comment: " + trusted,
      global.toString("base64"),
      "",
    ].join("\n"));
  };

  const withoutTool = () => {
    const clean = join(f.dir, "path-without-minisign");
    mkdirSync(clean);
    const seen = new Set(["minisign"]);
    for (const dir of [f.mock, ...process.env.PATH.split(delimiter)]) {
      let names;
      try { names = readdirSync(dir); } catch { continue; }
      for (const name of names) {
        if (seen.has(name)) continue;
        seen.add(name);
        symlinkSync(resolve(dir, name), join(clean, name));
      }
    }
    return clean;
  };
  return { key, keyFile, signature, signRelease, withoutTool };
}

test("install.sh verifies minisign signatures and rejects invalid signed releases", { skip: !unix }, (t) => {
  const f = fixture(t);
  const m = signingFixture(f);
  const sums = f.sums();
  writeFileSync(sums, readFileSync(sums, "utf8").replaceAll("\n", "\r\n"));
  copyFileSync(sums, join(f.releases, "latest", "download", "SHA256SUMS"));
  m.signRelease();
  m.signRelease("1.1.0");

  let result = f.install([], { NOMO_MINISIGN_PUBLIC_KEY: m.key });
  ok(result);
  assert.match(result.stdout, /minisign signature verified/);
  assert.match(result.stdout, /gh attestation verify .* --repo Dawe583\/nomo/);

  result = f.install(["--version", "1.1.0", "--minisign-public-key", m.keyFile]);
  ok(result);
  assert.match(result.stdout, /minisign signature verified/);
  const before = readFileSync(f.installed, "utf8");

  const tampered = readFileSync(sums, "utf8") + "\r\n";
  writeFileSync(join(f.releases, "latest", "download", "SHA256SUMS"), tampered);
  fails(f.install(["--minisign-public-key", m.key]), /signature verification failed/);
  assert.equal(readFileSync(f.installed, "utf8"), before);

  const other = generateKeyPairSync("ed25519").publicKey.export({ format: "jwk" }).x;
  const wrong = Buffer.concat([Buffer.from("Ed"), randomBytes(8), Buffer.from(other, "base64url")]).toString("base64");
  fails(f.install(["--version", "1.1.0", "--minisign-public-key", wrong]), /signature verification failed/);
  assert.equal(readFileSync(f.installed, "utf8"), before);

  rmSync(m.signature());
  copyFileSync(sums, join(f.releases, "latest", "download", "SHA256SUMS"));
  fails(f.install(["--minisign-public-key", m.key]), /could not download.*SHA256SUMS\.minisig/);
  assert.equal(readFileSync(f.installed, "utf8"), before);

  result = f.install([], { NOMO_MINISIGN_PUBLIC_KEY: m.key, PATH: m.withoutTool() });
  ok(result);
  assert.match(result.stderr, /minisign is not installed; skipping signature verification/);
  assert.match(result.stdout, /minisign signature not verified/);

  result = f.install();
  ok(result);
  assert.match(result.stdout, /minisign signature not verified/);
});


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

  const m = signingFixture(f);
  let signed = install(["-Version", "1.1.0"], { NOMO_MINISIGN_PUBLIC_KEY: m.key });
  fails(signed, /SHA256SUMS\.minisig/);
  m.signRelease("1.1.0");
  signed = install([], { NOMO_MINISIGN_PUBLIC_KEY: m.key });
  fails(signed, /SHA256SUMS\.minisig/);
  m.signRelease();
  signed = install([], { NOMO_MINISIGN_PUBLIC_KEY: m.key });
  ok(signed);
  assert.match(signed.stdout, /minisign signature verified/);

  signed = install(["-Version", "1.1.0", "-MinisignPublicKey", m.keyFile]);
  ok(signed);
  assert.match(signed.stdout, /minisign signature verified/);

  const signedSums = f.sums("1.1.0");
  const signedOriginal = readFileSync(signedSums);
  writeFileSync(signedSums, Buffer.concat([signedOriginal, Buffer.from("\n")]));
  fails(install(["-Version", "1.1.0", "-MinisignPublicKey", m.key]), /signature verification failed/);
  writeFileSync(signedSums, signedOriginal);
  assert.equal(readFileSync(dest, "utf8"), "windows 1.1.0\n");

  signed = install([], { NOMO_MINISIGN_PUBLIC_KEY: m.key, PATH: m.withoutTool() });
  ok(signed);
  assert.match(signed.stdout + signed.stderr, /minisign is not installed/);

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
