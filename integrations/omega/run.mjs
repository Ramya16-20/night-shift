import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import {
  appendTimestampedLog,
  checkpointSaver,
  createRunner,
  nightShiftWorkflow,
  readSavedCheckpoint
} from "./workflow.mjs";

const here = fileURLToPath(new URL(".", import.meta.url));

async function main() {
  const { values } = parseArgs({
    options: {
      fixture: { type: "string" },
      repo: { type: "string" },
      "watch-seconds": { type: "string" },
      "interval-seconds": { type: "string" },
      "run-dir": { type: "string", default: "../../runs/omega" },
      resume: { type: "boolean" },
      codex: { type: "boolean" },
      help: { type: "boolean", short: "h" }
    }
  });
  if (values.help) {
    console.log("Usage: node run.mjs [--fixture PATH | --repo OWNER/NAME] [--run-dir DIR]");
    console.log("                    [--watch-seconds N [--interval-seconds N]] [--codex]");
    console.log("       node run.mjs --run-dir DIR --resume");
    console.log("Paths are relative to integrations/omega or absolute. Resume uses the original options.");
    return;
  }
  const resume = Boolean(values.resume);
  if (resume && (values.fixture !== undefined || values.repo !== undefined || values.codex ||
      values["watch-seconds"] !== undefined || values["interval-seconds"] !== undefined)) {
    throw new Error("--resume accepts only --run-dir; source, watch, and Codex settings come from the checkpoint");
  }
  if (values.fixture !== undefined && values.repo !== undefined) {
    throw new Error("--fixture and --repo are mutually exclusive");
  }
  if (values.fixture === "" || values.repo === "") {
    throw new Error("--fixture and --repo require a nonempty value");
  }
  const watchSeconds = secondsOption(values["watch-seconds"], "--watch-seconds");
  const intervalSeconds = secondsOption(values["interval-seconds"], "--interval-seconds");
  if (intervalSeconds && !watchSeconds) throw new Error("--interval-seconds requires --watch-seconds");

  const runDir = resolve(here, values["run-dir"]);
  const saved = resume ? readSavedCheckpoint(runDir) : undefined;
  if (!resume) {
    mkdirSync(resolve(runDir, ".."), { recursive: true });
    mkdirSync(runDir);
  }

  const saveCheckpoint = checkpointSaver(runDir);
  const runner = createRunner(runDir, {
    async onEvent(event) {
      saveCheckpoint(event);
      if (process.send && event.kind === "workflow.step.started" && event.nodeId === "morning_brief") {
        // The crash demo's parent terminates us at a known checkpoint boundary.
        await new Promise((_, reject) => {
          process.once("disconnect", () => reject(new Error("Crash demo parent disconnected")));
          process.send("morning-brief-started");
        });
      }
    }
  });
  const input = saved?.checkpoint.state.input ?? {
    fixture: values.repo ? "" : resolve(here, values.fixture ?? "../../fixtures/issues.json"),
    repo: values.repo ?? "",
    stateDir: join(runDir, "state"),
    outDir: join(runDir, "out"),
    codex: Boolean(values.codex),
    watchSeconds,
    intervalSeconds: intervalSeconds || 60
  };
  const workflow = nightShiftWorkflow(input);

  try {
    let result;
    if (resume) {
      const { checkpoint, savedAt } = saved;
      appendTimestampedLog(runDir, "omega_resume_requested", { checkpointSavedAt: savedAt });
      result = await runner.resume(workflow, { input: checkpoint.state.input }, { checkpoint });
    } else {
      appendTimestampedLog(runDir, "omega_run_started", {
        source: input.repo || "fixture",
        codex: input.codex,
        watchSeconds: input.watchSeconds,
        intervalSeconds: input.watchSeconds ? input.intervalSeconds : undefined
      });
      result = await runner.run(workflow, { input });
    }
    const summary = {
      status: result.status,
      resumed: resume,
      output: result.output,
      steps: result.steps.map(({ nodeId, superstep }) => ({ nodeId, superstep }))
    };
    writeFileSync(join(runDir, "last-result.json"), JSON.stringify(summary, null, 2));
    appendTimestampedLog(runDir, resume ? "omega_resume_completed" : "omega_run_completed", {
      status: result.status,
      briefSource: result.output?.source
    });
    console.log(JSON.stringify(summary, null, 2));
    if (result.status !== "succeeded") process.exitCode = 1;
  } catch (error) {
    appendTimestampedLog(runDir, "omega_run_error", { message: error.message });
    throw error;
  }
}

function secondsOption(value, flag) {
  if (value === undefined) return 0;
  const seconds = Number(value);
  if (!/^\d+$/.test(value) || seconds < 1 || seconds * 1000 + 120_000 > 2_147_483_647) {
    throw new Error(`${flag} must be a positive whole number of seconds within the timer range`);
  }
  return seconds;
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
