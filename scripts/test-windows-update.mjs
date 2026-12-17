// Only for disposable GitHub-hosted Windows runners, with a fresh WebView2 profile.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";
import { once } from "node:events";

assert(process.platform === "win32" && process.env.RUNNER_ENVIRONMENT === "github-hosted");
const dir = mkdtempSync(join(process.env.RUNNER_TEMP, "Bumble Test "));
const file = "bumble-shield-launcher.exe";
const exe = join(dir, file);
const hashes = v => readFileSync(`releases/${v}/SHA256SUMS`, "utf8")
  .split(/\r?\n/).find(line => line.endsWith("  " + file)).slice(0,64);
const versions = readdirSync("releases").filter(v => /^v\d+\.\d+\.\d+$/.test(v))
  .sort((a,b) => a.localeCompare(b,"en",{numeric:true}));
const [from,to] = versions.slice(-2);
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const url = `https://github.com/${process.env.GITHUB_REPOSITORY}/releases/download/${from}/${file}`;
const response = await fetch(url);
assert(response.ok);
const bytes = Buffer.from(await response.arrayBuffer());
assert.equal(sha(bytes), hashes(from));
writeFileSync(exe,bytes);
console.log("Checking",from,"->",to);
const start = Date.now();
const app = spawn(exe, [], {cwd:dir,env:{
  ...process.env, WEBVIEW2_USER_DATA_FOLDER:join(dir,"webview"),
  WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS:"--remote-debugging-port=9274 --remote-debugging-address=127.0.0.1"
}});
async function until(fn,timeout=60000) {
  const end=Date.now()+timeout;
  let reason;
  while(Date.now()<end) {
    try { const result=await fn(); if(result) return result; }
    catch(error){reason=error.message;}
    await wait(400);
  }
  throw new Error("Timeout: "+(reason || fn.toString()));
}
async function connect(){
  const targets=await (await fetch("http://127.0.0.1:9274/json/list")).json();
  const page=targets.find(t=>t.type==="page" && /^https?:\/\/tauri\.localhost\//.test(t.url));
  if(!page)return;
  const socket=new WebSocket(page.webSocketDebuggerUrl);
  await once(socket,"open");
  let id=0;
  return async expression=>{
    socket.send(JSON.stringify({id:++id,method:"Runtime.evaluate",params:{expression,returnByValue:true}}));
    const [event]=await once(socket,"message",{signal:AbortSignal.timeout(5000)});
    return JSON.parse(event.data).result.result.value;
  };
}
const evaluate=await until(connect);
const version='document.querySelector(".edition")?.textContent';
await until(async()=> (await evaluate(version))?.endsWith(from.slice(1)));
console.log("First UI ready in ms",Date.now()-start);
await evaluate('document.querySelector(".nav button[title=Настройки]").click()');
const action='document.querySelector(".launcher-update .play")';
await until(async()=> {
  const message=await evaluate('document.querySelector(".launcher-update")?.textContent');
  if(message && !message.includes("Проверяем"))console.log(message.slice(0,90));
  return message?.includes(to.slice(1)) && await evaluate(`!!${action} && !${action}.disabled`);
});
await evaluate(`${action}.click()`);
await until(()=>app.exitCode!==null,120000);
assert.equal(app.exitCode,0);
const updated=await until(connect);
await until(async()=> (await updated(version))?.endsWith(to.slice(1)));
assert.equal(sha(readFileSync(exe)),hashes(to));
await until(()=>!readdirSync(dir).some(name=>name.startsWith(".bumble-update-")));
console.log("Restart confirmed, hash verified, backup cleaned.");
process.exit(0);
