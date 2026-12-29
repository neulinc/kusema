// Compiles the Rust code with the release build's profile and features
// (what `tauri build` adds), so debug-only code mistakes fail before a tag.
// custom-protocol embeds the built frontend: if there's no dist/ yet, a
// placeholder page stands in (a real build is never overwritten).
import { existsSync, mkdirSync, writeFileSync } from "node:fs";

if (!existsSync("dist")) {
  mkdirSync("dist");
  writeFileSync("dist/index.html", "<!doctype html>\n");
}
const proc = Bun.spawnSync(
  [
    "cargo",
    "check",
    "--release",
    "--locked",
    "--features",
    "tauri/custom-protocol",
  ],
  { cwd: "src-tauri", stdout: "inherit", stderr: "inherit" },
);
process.exit(proc.exitCode ?? 1);
