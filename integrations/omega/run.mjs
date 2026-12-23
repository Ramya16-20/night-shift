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
      fixture: { type: "string", default: "../../fixtures/issues.json" },
      "run-dir": { type: "string", default: "../../runs/omega" },
      resume: { type: "boolean" },
      codex: { type: "boolean" },
      help: { type: "boolean", short: "h" }
    }
  });
  if (values.help) {
    console.log("Usage: node run.mjs [--fixture PATH] [--run-dir DIR] [--codex | --resume]");
    console.log("Paths are relative to integrations/omega or absolute. Resume uses the original options.");
    console.log("--resume cannot be combined with explicit --fixture or --codex.");
    return;
  }
  const resume = Boolean(values.resume);
  const explicitFixture = process.argv.slice(2).some((arg) => arg === "--fixture" || arg.startsWith("--fixture="));
  if (resume && (explicitFixture || values.codex)) {
    throw new Error("--resume cannot be combined with explicit --fixture or --codex");
  }
  const runDir = resolve(here, values["run-dir"]);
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
  const workflow = nightShiftWorkflow();

  try {
    let result;
    if (resume) {
      const { checkpoint, savedAt } = readSavedCheckpoint(runDir);
      appendTimestampedLog(runDir, "omega_resume_requested", { checkpointSavedAt: savedAt });
      result = await runner.resume(workflow, { input: checkpoint.state.input }, { checkpoint });
    } else {
      const input = {
        fixture: resolve(here, values.fixture),
        stateDir: join(runDir, "state"),
        outDir: join(runDir, "out"),
        codex: Boolean(values.codex)
      };
      appendTimestampedLog(runDir, "omega_run_started", { codex: input.codex });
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

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
