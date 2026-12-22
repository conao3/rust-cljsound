#!/usr/bin/env node
import { spawn } from "node:child_process";

const command = process.env.CLJSOUND_CLI || "cljsound";
const child = spawn(command, ["content-mapper"], { stdio: "inherit" });

child.on("error", (error) => {
  console.error(`cljsound-content-mapper: cannot run ${command}: ${error.message}`);
  process.exitCode = 1;
});
child.on("exit", (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
  } else {
    process.exitCode = code ?? 1;
  }
});
