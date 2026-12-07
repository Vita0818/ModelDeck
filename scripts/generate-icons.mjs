import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
if (process.platform !== "darwin") {
  throw new Error("ModelDeck icon generation requires macOS.");
}
const temp = mkdtempSync(join(tmpdir(), "modeldeck-icons-"));
const desktop = join(temp, "desktop");
const tray = join(temp, "tray");
const macosArtwork = join(temp, "macos-artwork");
const macosIcon = join(temp, "AppIcon.icon");
const macosCatalog = join(temp, "macos-catalog");
const iconDirectory = join(root, "src-tauri", "icons");

function generate(...args) {
  const result = spawnSync(
    process.execPath,
    [join(root, "scripts", "tauri.mjs"), "icon", ...args],
    { cwd: root, stdio: "inherit" },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(`Icon generation failed with status ${result.status}`);
  }
}

// Tauri emits the ICNS chunks in a random order, even when the images match.
function normalizeIcns(path) {
  const bytes = readFileSync(path);
  if (
    bytes.length < 8 ||
    bytes.toString("ascii", 0, 4) !== "icns" ||
    bytes.readUInt32BE(4) !== bytes.length
  ) {
    throw new Error("Invalid generated ICNS header");
  }
  const chunks = [];
  for (let offset = 8; offset < bytes.length; ) {
    if (offset + 8 > bytes.length) throw new Error("Invalid ICNS chunk");
    const length = bytes.readUInt32BE(offset + 4);
    if (length < 8 || offset + length > bytes.length) {
      throw new Error("Invalid ICNS chunk length");
    }
    chunks.push(bytes.subarray(offset, offset + length));
    offset += length;
  }
  chunks.sort(Buffer.compare);
  writeFileSync(path, Buffer.concat([bytes.subarray(0, 8), ...chunks]));
}

try {
  generate("--output", desktop, join(root, "assets", "modeldeck.svg"));
  normalizeIcns(join(desktop, "icon.icns"));
  generate(
    "--output",
    tray,
    "--png",
    "18",
    "--png",
    "36",
    "--png",
    "54",
    join(root, "assets", "modeldeck-tray.svg"),
  );
  generate(
    "--output",
    macosArtwork,
    "--png",
    "1024",
    join(root, "assets", "modeldeck-macos.svg"),
  );
  mkdirSync(join(macosIcon, "Assets"), { recursive: true });
  mkdirSync(macosCatalog, { recursive: true });
  copyFileSync(
    join(root, "assets", "AppIcon.icon", "icon.json"),
    join(macosIcon, "icon.json"),
  );
  copyFileSync(
    join(macosArtwork, "1024x1024.png"),
    join(macosIcon, "Assets", "Artwork.png"),
  );
  const result = spawnSync(
    "xcrun",
    [
      "actool",
      macosIcon,
      "--compile",
      macosCatalog,
      "--platform",
      "macosx",
      "--minimum-deployment-target",
      "12.0",
      "--target-device",
      "mac",
      "--app-icon",
      "AppIcon",
      "--output-partial-info-plist",
      join(macosCatalog, "partial.plist"),
      "--warnings",
      "--errors",
    ],
    { cwd: root, stdio: "inherit" },
  );
  if (result.error) throw result.error;
  if (result.status !== 0) {
    throw new Error(
      "macOS icon catalog generation requires Xcode 26 or newer",
    );
  }

  const desktopFiles = [
    "32x32.png",
    "64x64.png",
    "128x128.png",
    "128x128@2x.png",
    "icon.png",
    "icon.icns",
  ];
  for (const file of desktopFiles) {
    copyFileSync(join(desktop, file), join(iconDirectory, file));
  }
  copyFileSync(
    join(desktop, "128x128.png"),
    join(root, "src", "assets", "icons", "app-icon.png"),
  );
  for (const [source, destination] of [
    ["18x18.png", "statusTemplate.png"],
    ["36x36.png", "statusTemplate@2x.png"],
    ["54x54.png", "statusbar_template_3x.png"],
  ]) {
    copyFileSync(
      join(tray, source),
      join(iconDirectory, "tray", "macos", destination),
    );
  }
  copyFileSync(
    join(macosIcon, "Assets", "Artwork.png"),
    join(root, "assets", "AppIcon.icon", "Assets", "Artwork.png"),
  );
  copyFileSync(
    join(macosCatalog, "Assets.car"),
    join(root, "src-tauri", "Assets.car"),
  );
} finally {
  rmSync(temp, { recursive: true, force: true });
}
