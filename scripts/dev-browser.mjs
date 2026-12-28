// Runs the interface in a browser, with a bridge to the engine. Both stop together.

import { spawn } from "node:child_process";

const start = (command, args) => spawn(command, args, { stdio: "inherit" });
const running = [
  start("cargo", ["run", "-p", "altidumb", "--example", "bridge"]),
  start(process.execPath, ["node_modules/vite/bin/vite.js"]),
];
const stop = () => running.forEach((process) => process.kill());
for (const process of running) process.on("exit", stop);
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
