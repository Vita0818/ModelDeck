import { invoke } from "@tauri-apps/api/core";
import type { ClientId } from "@/config/modeldeckClients";

export interface HarnessInstallation {
  id: ClientId;
  installed: boolean;
  version: string | null;
  path: string | null;
  website: string;
  kind: "cli" | "desktop";
  method: "npm" | "homebrew" | "native" | "official" | "manual";
  canInstall: boolean;
  canUpdate: boolean;
  command: string | null;
  issue: string | null;
  versionError: string | null;
}

export interface HarnessUpdate {
  id: ClientId;
  latestVersion: string | null;
  error: string | null;
}

export type HarnessAction = "install" | "update";
export interface HarnessJob {
  id: ClientId;
  action: HarnessAction;
  status: "running" | "succeeded" | "failed" | "unchanged";
  command: string;
  log: string;
  error: string | null;
  beforeVersion: string | null;
  afterVersion: string | null;
  startedAt: number;
  finishedAt: number | null;
}

export const harnessesApi = {
  list: () => invoke<HarnessInstallation[]>("list_harnesses"),
  checkUpdates: () => invoke<HarnessUpdate[]>("check_harness_updates"),
  jobs: () => invoke<HarnessJob[]>("get_harness_jobs"),
  start: (id: ClientId, action: HarnessAction) =>
    invoke<HarnessJob>("start_harness_action", { id, action }),
};

/** Compare release versions, including prereleases, without offering downgrades.
 * Non-semver vendor builds are left to the official updater. */
export function hasHarnessUpdate(
  current?: string | null,
  latest?: string | null,
) {
  const parse = (value?: string | null) =>
    value?.match(
      /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/,
    );
  const a = parse(current);
  const b = parse(latest);
  if (!a || !b) return false;
  for (let i = 1; i <= 3; i++) {
    if (Number(a[i]) !== Number(b[i])) return Number(b[i]) > Number(a[i]);
  }
  if (!a[4] || !b[4]) return Boolean(a[4] && !b[4]);
  const preA = a[4].split(".");
  const preB = b[4].split(".");
  for (let i = 0; i < Math.max(preA.length, preB.length); i++) {
    if (preA[i] === preB[i]) continue;
    if (preA[i] === undefined) return true;
    if (preB[i] === undefined) return false;
    const numericA = /^\d+$/.test(preA[i]);
    const numericB = /^\d+$/.test(preB[i]);
    if (numericA && numericB) return Number(preB[i]) > Number(preA[i]);
    if (numericA !== numericB) return numericA;
    return preB[i] > preA[i];
  }
  return false;
}
