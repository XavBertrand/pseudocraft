import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import api from "@tauri-apps/api/package.json" with { type: "json" };

const rustPackage = execFileSync("cargo", ["pkgid", "--locked", "-p", "tauri"], {
  cwd: fileURLToPath(new URL("../src-tauri/", import.meta.url)),
  encoding: "utf8",
}).trim();
const rustVersion = rustPackage.split("@").at(-1);
const releaseLine = (version) => /^(\d+\.\d+)\.\d+$/.exec(version)?.[1];
const rustLine = releaseLine(rustVersion);
const apiLine = releaseLine(api.version);

if (!rustLine || !apiLine || rustLine !== apiLine) {
  throw new Error(
    `Tauri version mismatch: Rust tauri ${rustVersion}, @tauri-apps/api ${api.version}. Pin both to the same major/minor release and refresh the lockfiles.`,
  );
}

console.log(`Tauri versions match: Rust tauri ${rustVersion}, @tauri-apps/api ${api.version}.`);

// The application capabilities are scoped to one local window. A registered
// handler missing from this allowlist fails before its Rust function runs.
const desktop = new URL("../src-tauri/", import.meta.url);
const read = (path) => readFileSync(new URL(path, desktop), "utf8");
const commandBlock = (path, pattern) => {
  const block = pattern.exec(read(path))?.[1];
  if (!block) throw new Error(`Cannot find Tauri command declarations in ${path}`);
  return block;
};
const handlers = new Set(["src/demo.rs", "src/experimental/mod.rs"].flatMap((path) =>
  commandBlock(path, /generate_handler!\[([\s\S]*?)\]/)
    .split(",").map((command) => command.trim().split("::").at(-1)).filter(Boolean),
));
const manifest = new Set(Array.from(
  commandBlock("build.rs", /\.commands\(&\[([\s\S]*?)\]/)
    .matchAll(/"([a-z0-9_]+)"/g),
  ([, command]) => command,
));
const capability = JSON.parse(read("capabilities/main.json"));
if (capability.windows.length !== 1 || capability.windows[0] !== "main" || capability.remote) {
  throw new Error("Tauri application commands must be scoped to the local main window.");
}
const allowed = new Set(capability.permissions.filter((permission) => permission.startsWith("allow-")));
const expected = new Set([...handlers].map((command) => `allow-${command.replaceAll("_", "-")}`));
const differences = [
  ...[...handlers].filter((command) => !manifest.has(command)).map((command) => `manifest missing ${command}`),
  ...[...manifest].filter((command) => !handlers.has(command)).map((command) => `manifest has no handler for ${command}`),
  ...[...expected].filter((permission) => !allowed.has(permission)).map((permission) => `main capability missing ${permission}`),
  ...[...allowed].filter((permission) => !expected.has(permission)).map((permission) => `main capability has no handler for ${permission}`),
];
if (differences.length) throw new Error(`Tauri command permission drift: ${differences.join("; ")}`);
console.log(`Tauri handlers, app manifest and main capability match for ${handlers.size} application commands.`);
