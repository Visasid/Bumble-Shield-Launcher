// Run locally from the repository root with a private, trusted staging directory.
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync, lstatSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";

const [directory, notes] = process.argv.slice(2);
assert(directory && notes, "node scripts/sign-updates.mjs DIRECTORY NOTES.md");
const checking = notes === "--verify";
if (!checking) assert(process.env.TAURI_SIGNING_PRIVATE_KEY_PATH && process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
  "Missing Tauri signing key path or password");
const read = path => readFileSync(path, "utf8").trim();
const { version } = JSON.parse(read("package.json"));
const config = JSON.parse(read("src-tauri/tauri.conf.json"));
assert.match(version, /^\d+\.\d+\.\d+$/);
assert.equal(config.version, version);
const targets = JSON.parse(read("crates/updater/targets.json"));
const pubkey = read("crates/updater/launcher.pub");
assert.equal(config.plugins.updater.pubkey, pubkey);
const decode = text => Buffer.from(text, "base64");
const rawKey = decode(decode(pubkey).toString().split("\n")[1]);
const key = createPublicKey({
  key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), rawKey.subarray(10)]),
  format: "der", type: "spki",
});

function sign(path, bytes) {
  if (!checking) {
  assert(!existsSync(path + ".sig"), "Signature already exists");
  execFileSync(process.execPath, ["node_modules/@tauri-apps/cli/tauri.js",
    "signer", "sign", "--app-version", version, resolve(path)], { stdio: "ignore" });
  }
  const signature = read(path + ".sig");
  const [, encoded, comment, global] = decode(signature).toString().split(/\r?\n/);
  const packet = decode(encoded);
  assert.equal(packet.subarray(0, 2).toString(), "ED");
  assert(packet.subarray(2, 10).equals(rawKey.subarray(2, 10)));
  const sig = packet.subarray(10);
  assert(verify(null, createHash("blake2b512").update(bytes).digest(), key, sig));
  assert(comment.startsWith("trusted comment: "));
  const trusted = comment.slice("trusted comment: ".length);
  assert(trusted.split("\t").includes("version:" + version));
  assert(verify(null, Buffer.concat([sig, Buffer.from(trusted)]), key, decode(global)));
  return signature;
}

const manifest = { version, notes: checking ? "" : read(notes), pub_date: new Date().toISOString(), platforms: {} };
const base = "https://github.com/Visasid/Bumble-Shield-Launcher/releases/download/v" + version + "/";
for (const name of Object.values(targets)) {
  const stat = lstatSync(join(directory, name));
  assert(stat.isFile() && stat.size > 0 && stat.size <= 512 * 1024 * 1024, name);
}
for (const [target, name] of Object.entries(targets)) {
  const path = join(directory, name);
  const bytes = readFileSync(path);
  manifest.platforms[target] = {
    url: base + name, size: bytes.length,
    sha256: createHash("sha256").update(bytes).digest("hex"),
    signature: sign(path, bytes),
  };
}
const path = join(directory, "latest.json");
if (checking) {
  const bytes = readFileSync(path);
  const published = JSON.parse(bytes);
  assert.equal(published.version, version);
  assert.deepEqual(published.platforms, manifest.platforms);
  sign(path, bytes);
  console.log("Verified release", version);
  process.exit(0);
}
const bytes = Buffer.from(JSON.stringify(manifest, null, 2) + "\n");
assert(bytes.length <= 131072);
writeFileSync(path, bytes, { flag: "wx" });
sign(path, bytes);
console.log("Verified", Object.keys(targets).length, "packages and latest.json for", version);
