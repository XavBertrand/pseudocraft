import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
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
  // A `#[cfg(..)]` inside the list would otherwise end it at its bracket.
  const block = pattern.exec(read(path).replace(/#\[cfg\([^\]]*\)\]/g, ""))?.[1];
  if (!block) throw new Error(`Cannot find Tauri command declarations in ${path}`);
  return block;
};
const handlers = new Set(["src/demo.rs", "src/experimental/mod.rs"].flatMap((path) =>
  commandBlock(path, /generate_handler!\[([\s\S]*?)\]/)
    .split(",").map((command) => command.trim().split("::").at(-1)).filter(Boolean),
));
// The recording commands are declared and allowed only with the audio feature.
const manifest = new Set([
  commandBlock("build.rs", /\.commands\(commands\(&\[([\s\S]*?)\]/),
  commandBlock("build.rs", /all\.extend\(\[([\s\S]*?)\]/),
].flatMap((block) => Array.from(block.matchAll(/"([a-z0-9_]+)"/g), ([, command]) => command)));
const capabilities = ["capabilities/main.json", "capabilities-audio/audio.json"].map((path) => JSON.parse(read(path)));
if (capabilities.some(({ windows, remote }) => windows.length !== 1 || windows[0] !== "main" || remote)) {
  throw new Error("Tauri application commands must be scoped to the local main window.");
}
// A capability the configuration does not list is silently ignored: the window
// would be refused every one of its commands. Any explicit list must be held by
// the one used with the audio feature, which must name the audio capability.
const listed = (path) => JSON.parse(read(path)).app?.security?.capabilities;
const audioList = listed("tauri.audio.conf.json");
const needed = new Set([
  ...capabilities.map(({ identifier }) => identifier),
  ...readdirSync(desktop).filter((name) => /^tauri.*\.conf\.json$/.test(name)).flatMap((name) => listed(name) ?? []),
]);
const forgotten = [...needed].filter((identifier) => !audioList?.includes(identifier));
if (forgotten.length) throw new Error(`tauri.audio.conf.json forgets capabilities: ${forgotten.join(", ")}`);
if (!read("build.rs").includes('"tauri.audio.conf.json"')) {
  throw new Error("build.rs no longer applies tauri.audio.conf.json with the audio feature.");
}
const allowed = new Set(capabilities.flatMap(({ permissions }) => permissions)
  .filter((permission) => permission.startsWith("allow-")));
const expected = new Set([...handlers].map((command) => `allow-${command.replaceAll("_", "-")}`));
const differences = [
  ...[...handlers].filter((command) => !manifest.has(command)).map((command) => `manifest missing ${command}`),
  ...[...manifest].filter((command) => !handlers.has(command)).map((command) => `manifest has no handler for ${command}`),
  ...[...expected].filter((permission) => !allowed.has(permission)).map((permission) => `main capability missing ${permission}`),
  ...[...allowed].filter((permission) => !expected.has(permission)).map((permission) => `main capability has no handler for ${permission}`),
];
if (differences.length) throw new Error(`Tauri command permission drift: ${differences.join("; ")}`);
console.log(`Tauri handlers, app manifest and main capability match for ${handlers.size} application commands.`);
