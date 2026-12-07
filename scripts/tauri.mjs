import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { constants, tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = dirname(dirname(fileURLToPath(import.meta.url)));
const args = process.argv.slice(2);
const command = args.find((arg) => !arg.startsWith("-"));
const informational = args.some((arg) =>
  ["--help", "-h", "--version", "-V"].includes(arg),
);
const checkRust = command === "check-rust";
const desktopCommand = ["build", "dev", "bundle", "check-rust"].includes(
  command,
);
const needsRust = !informational && (desktopCommand || command === "info");

async function runBuildStep(program, args, cwd, env) {
  // Own the subprocess group so cancellation also reaches Cargo and rustc.
  const child = spawn(program, args, {
    cwd,
    env,
    stdio: "inherit",
    detached: true,
  });
  let interrupted;
  const signalHandlers = ["SIGINT", "SIGTERM", "SIGHUP"].map((signal) => {
    const handler = () => {
      interrupted = signal;
      if (child.pid === undefined) return;
      try {
        process.kill(-child.pid, signal);
      } catch (error) {
        if (error.code !== "ESRCH") console.error(error.message);
      }
    };
    process.on(signal, handler);
    return [signal, handler];
  });
  try {
    const [code, signal] = await new Promise((resolve, reject) => {
      child.once("error", reject);
      child.once("close", (code, signal) => resolve([code, signal]));
    });
    const exitSignal = interrupted ?? signal;
    return exitSignal ? 128 + constants.signals[exitSignal] : (code ?? 1);
  } finally {
    for (const [signal, handler] of signalHandlers) {
      process.off(signal, handler);
    }
  }
}

try {
  if (
    !informational &&
    (["android", "ios"].includes(command) ||
      (desktopCommand && process.platform !== "darwin"))
  ) {
    throw new Error("ModelDeck is a macOS desktop app.");
  }

  if (needsRust) {
    const env = { ...process.env };
    const probeRust = () =>
      spawnSync("rustc", ["-vV"], { env, encoding: "utf8" });
    let rust = probeRust();

    if (process.platform === "darwin") {
      const localCargoHome = join(root, ".build", "cargo-home");
      if (!env.CARGO_HOME && existsSync(join(localCargoHome, "registry"))) {
        env.CARGO_HOME = localCargoHome;
      }

      if (rust.status !== 0) {
        const brewPath = (flag) => {
          const result = spawnSync("brew", [flag, "z3"], {
            encoding: "utf8",
          });
          return result.status === 0 ? result.stdout.trim() : "";
        };
        const prefix = brewPath("--prefix");
        const cellar = brewPath("--cellar");
        const candidates = prefix ? [join(prefix, "lib")] : [];
        if (cellar && existsSync(cellar)) {
          for (const entry of readdirSync(cellar, { withFileTypes: true })) {
            if (entry.isDirectory()) {
              candidates.push(join(cellar, entry.name, "lib"));
            }
          }
        }
        const originalLibraryPath = env.DYLD_FALLBACK_LIBRARY_PATH;
        for (const libraryPath of new Set(candidates)) {
          if (!existsSync(libraryPath)) continue;
          env.DYLD_FALLBACK_LIBRARY_PATH = [libraryPath, originalLibraryPath]
            .filter(Boolean)
            .join(":");
          rust = probeRust();
          if (rust.status === 0) {
            console.info(`Using ${libraryPath} for the Rust toolchain.`);
            break;
          }
        }
      }

      if (rust.stdout?.includes("(Homebrew)")) {
        // Homebrew strip removes proc-macro metadata needed by this toolchain.
        env.CARGO_PROFILE_RELEASE_STRIP ??= "none";
      }
    }

    if (rust.status !== 0 || !/^host: /m.test(rust.stdout ?? "")) {
      throw new Error(
        `Rust toolchain could not start.\n${rust.error?.message || rust.stderr?.trim() || "rustc -vV did not report a host target."}`,
      );
    }

    // Apply after pnpm's shell starts. Run the CLI without a shell shim so
    // macOS retains the toolchain's DYLD_* variables.
    Object.assign(process.env, env);
  }

  const require = createRequire(import.meta.url);
  const cli = require.resolve("@tauri-apps/cli/tauri.js");
  const compactBuild =
    command === "build" && needsRust && !process.env.CARGO_BUILD_BUILD_DIR;
  if ((checkRust && !informational) || compactBuild) {
    const scratch = mkdtempSync(join(tmpdir(), "modeldeck-build-"));
    try {
      const env = {
        ...process.env,
        CARGO_BUILD_BUILD_DIR: join(scratch, "intermediates"),
      };
      if (checkRust) {
        env.CARGO_TARGET_DIR = join(scratch, "target");
        const rustRoot = join(root, "src-tauri");
        for (const flags of [
          ["fmt", "--check"],
          [
            "clippy",
            "--locked",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
          ],
          ["test", "--locked"],
        ]) {
          process.exitCode = await runBuildStep("cargo", flags, rustRoot, env);
          if (process.exitCode !== 0) break;
        }
      } else {
        process.exitCode = await runBuildStep(
          process.execPath,
          [cli, ...args],
          root,
          env,
        );
      }
    } finally {
      rmSync(scratch, { recursive: true, force: true });
    }
  } else {
    process.argv = [process.execPath, cli, ...args];
    require(cli);
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
