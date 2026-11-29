import { execFileSync } from "node:child_process";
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
