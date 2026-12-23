import { fork, spawnSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { readSavedCheckpoint } from "./workflow.mjs";

const runner = fileURLToPath(new URL("./run.mjs", import.meta.url));
const runDir = fileURLToPath(new URL(
  `../../runs/omega-demo-${Date.now()}-${process.pid}`, import.meta.url
));
const args = [runner, "--run-dir", runDir];
const codex = process.argv.includes("--codex") ? ["--codex"] : [];

function note(message) {
  const line = `[${new Date().toISOString()}] ${message}`;
  console.log(line);
  appendFileSync(join(runDir, "crash-demo.log"), `${line}\n`);
}

const child = fork(runner, [...args.slice(1), ...codex], { stdio: ["ignore", "ignore", "inherit", "ipc"] });
const exit = await new Promise((resolve, reject) => {
  let interrupted = false;
  const timeout = setTimeout(() => child.kill("SIGKILL"), 90_000);
  child.once("error", (error) => {
    clearTimeout(timeout);
    reject(error);
  });
  child.once("message", (message) => {
    if (message !== "morning-brief-started") return;
    try {
      const { checkpoint } = readSavedCheckpoint(runDir);
      note(`Checkpoint before termination: next=[${checkpoint.nextNodeIds}], completed=[${checkpoint.completedNodeIds}]`);
      interrupted = checkpoint.nextNodeIds.includes("morning_brief");
    } finally {
      child.kill("SIGKILL");
    }
  });
  child.once("exit", (code, signal) => {
    clearTimeout(timeout);
    resolve({ code, signal, interrupted });
  });
});
if (!exit.interrupted || exit.signal !== "SIGKILL") {
  throw new Error(`Worker exited before the intended checkpoint: ${JSON.stringify(exit)}`);
}
note(`Worker exited: signal=${exit.signal}`);

const resumed = spawnSync(process.execPath, [...args, "--resume"], {
  encoding: "utf8",
  timeout: 240_000
});
if (resumed.error) throw resumed.error;
if (resumed.status !== 0) throw new Error(`Resume failed: ${resumed.stdout}\n${resumed.stderr}`);
const summary = JSON.parse(resumed.stdout);

function readEvents(path) {
  return readFileSync(path, "utf8").trim().split(/\r?\n/).map((line) => JSON.parse(line));
}

const events = readEvents(join(runDir, "run.log"));
const resumeIndex = events.findIndex(({ event }) => event === "omega_resume_requested");
const resumedNodes = events.slice(resumeIndex + 1)
  .filter(({ event }) => event === "workflow.step.started")
  .map(({ nodeId }) => nodeId);
const processed = readEvents(join(runDir, "state", "log.jsonl"))
  .filter(({ event }) => event === "issue_processed").length;
const briefSource = summary.output?.source;
note(`Resume: status=${summary.status}; started=[${resumedNodes}]; brief=${briefSource}; issue_processed=${processed}`);
const ok = summary.status === "succeeded" && resumeIndex >= 0 &&
  resumedNodes.join(",") === "morning_brief,final" && processed === 6 &&
  (!codex.length || briefSource === "omega-command-subagent:codex");
note(`Pull-the-plug verification=${ok ? "PASS" : "FAIL"}`);
console.log(`Evidence: ${runDir}`);
if (!ok) process.exitCode = 1;
