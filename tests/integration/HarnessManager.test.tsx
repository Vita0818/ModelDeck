import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import HarnessManagerPage from "@/components/harnesses/HarnessManagerPage";
import { MODELDECK_CLIENTS } from "@/config/modeldeckClients";
import type { HarnessInstallation, HarnessJob } from "@/lib/api/harnesses";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
vi.mock("sonner", () => ({ toast: { error: vi.fn() } }));

function catalog(): HarnessInstallation[] {
  return MODELDECK_CLIENTS.map((client) => {
    const desktop = ["claude-desktop", "cursor"].includes(client.id);
    return {
      id: client.id,
      installed: client.id === "codex",
      version: client.id === "codex" ? "1.2.0" : null,
      path: client.id === "codex" ? "/usr/local/bin/codex" : null,
      website: `https://example.com/${client.id}`,
      kind: desktop ? "desktop" : "cli",
      method: desktop ? "manual" : "official",
      canInstall: !desktop && client.id !== "codex",
      canUpdate: client.id === "codex",
      command: null,
      issue: desktop ? "desktopDownload" : null,
      versionError: null,
    };
  });
}

function job(status: HarnessJob["status"] = "running"): HarnessJob {
  return {
    id: "claude",
    action: "install",
    status,
    command: "official installer",
    log: "Downloading package…",
    error: status === "failed" ? "Permission denied" : null,
    beforeVersion: null,
    afterVersion: status === "succeeded" ? "2.5.0" : null,
    startedAt: 1,
    finishedAt: status === "running" ? null : 2,
  };
}

function setup(
  queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  }),
) {
  const navigate = vi.fn();
  return {
    ...render(
      <QueryClientProvider client={queryClient}>
        <HarnessManagerPage onNavigate={navigate} />
      </QueryClientProvider>,
    ),
    navigate,
    queryClient,
  };
}

describe("Harness manager", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "list_harnesses") return catalog();
      if (command === "get_harness_jobs") return [];
      if (command === "check_harness_updates")
        return [{ id: "codex", latestVersion: "1.3.0", error: null }];
      if (command === "start_harness_action") return job();
      return true;
    });
  });

  it("shows the 10 supported clients and filters installed clients and search", async () => {
    setup();
    expect(await screen.findAllByRole("article")).toHaveLength(10);
    expect(
      screen.queryByRole("article", {
        name: /DeepSeek Harness|OpenClaw|GitHub Copilot/,
      }),
    ).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith("check_harness_updates");
    fireEvent.click(
      screen.getByRole("button", { name: /harnessManager.filters.installed/ }),
    );
    expect(screen.getAllByRole("article")).toHaveLength(1);
    expect(
      screen.getByRole("article", { name: "Codex CLI" }),
    ).toHaveTextContent("1.2.0");
    fireEvent.click(
      screen.getByRole("button", { name: /harnessManager.filters.all/ }),
    );
    fireEvent.change(
      screen.getByRole("textbox", { name: "harnessManager.search" }),
      { target: { value: "hermes" } },
    );
    expect(screen.getAllByRole("article")).toHaveLength(1);
    expect(screen.getByRole("article", { name: "Hermes" })).toBeInTheDocument();
  });

  it("checks updates and navigates from a harness to its model connection", async () => {
    const { navigate } = setup();
    await screen.findAllByRole("article");
    fireEvent.click(
      screen.getByRole("button", { name: "harnessManager.checkUpdates" }),
    );
    await screen.findByText("1.2.0 → 1.3.0");
    fireEvent.click(
      screen.getByRole("button", { name: /harnessManager.filters.updates/ }),
    );
    const row = screen.getByRole("article", { name: "Codex CLI" });
    expect(screen.getAllByRole("article")).toHaveLength(1);
    fireEvent.click(
      within(row).getByRole("button", { name: "harnessManager.configure" }),
    );
    expect(navigate).toHaveBeenCalledWith({ kind: "client", client: "codex" });
  });

  it("starts only the selected install, prevents duplicate tasks and retains progress across navigation", async () => {
    const first = setup();
    const row = await screen.findByRole("article", { name: "Claude Code" });
    await waitFor(() =>
      expect(
        within(row).getByRole("button", { name: "harnessManager.install" }),
      ).toBeEnabled(),
    );
    fireEvent.click(
      within(row).getByRole("button", { name: "harnessManager.install" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("start_harness_action", {
        id: "claude",
        action: "install",
      }),
    );
    await screen.findByText("harnessManager.job.running");
    expect(
      within(screen.getByRole("article", { name: "Codex CLI" })).getByRole(
        "button",
        { name: "harnessManager.update" },
      ),
    ).toBeDisabled();
    first.unmount();
    invokeMock.mockImplementation(async (command: string) =>
      command === "get_harness_jobs" ? [job()] : catalog(),
    );
    setup(first.queryClient);
    expect(
      await screen.findByText("harnessManager.job.running"),
    ).toBeInTheDocument();
    expect(
      invokeMock.mock.calls.filter(
        ([command]) => command === "start_harness_action",
      ),
    ).toHaveLength(1);
  });

  it("uses an update action for an installed harness", async () => {
    setup();
    const row = await screen.findByRole("article", { name: "Codex CLI" });
    await waitFor(() =>
      expect(
        within(row).getByRole("button", { name: "harnessManager.update" }),
      ).toBeEnabled(),
    );
    fireEvent.click(
      within(row).getByRole("button", { name: "harnessManager.update" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("start_harness_action", {
        id: "codex",
        action: "update",
      }),
    );
  });

  it("polls a running task to completion and refreshes the installed version", async () => {
    let started = false;
    let completed = false;
    invokeMock.mockImplementation(async (command: string) => {
      if (command === "start_harness_action") {
        started = true;
        return job();
      }
      if (command === "get_harness_jobs") {
        if (!started) return [];
        completed = true;
        return [job("succeeded")];
      }
      if (command === "list_harnesses")
        return catalog().map((entry) =>
          entry.id === "claude" && completed
            ? {
                ...entry,
                installed: true,
                version: "2.5.0",
                canInstall: false,
                canUpdate: true,
              }
            : entry,
        );
    });
    setup();
    const row = await screen.findByRole("article", { name: "Claude Code" });
    await waitFor(() =>
      expect(
        within(row).getByRole("button", { name: "harnessManager.install" }),
      ).toBeEnabled(),
    );
    fireEvent.click(
      within(row).getByRole("button", { name: "harnessManager.install" }),
    );
    expect(
      await screen.findByText(
        "harnessManager.job.succeeded",
        {},
        { timeout: 4000 },
      ),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(
        within(row).getByRole("button", { name: "harnessManager.update" }),
      ).toBeEnabled(),
    );
    expect(within(row).getAllByText("2.5.0").length).toBeGreaterThan(0);
  });

  it("opens desktop downloads explicitly without reporting installation success", async () => {
    setup();
    const row = await screen.findByRole("article", { name: "Claude Desktop" });
    fireEvent.click(
      within(row).getByRole("button", { name: "harnessManager.download" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("open_external", {
        url: "https://example.com/claude-desktop",
      }),
    );
    expect(
      invokeMock.mock.calls.some(
        ([command]) => command === "start_harness_action",
      ),
    ).toBe(false);
    expect(
      screen.queryByText("harnessManager.job.succeeded"),
    ).not.toBeInTheDocument();
  });

  it("shows actionable install failures and enables retry", async () => {
    invokeMock.mockImplementation(async (command: string) =>
      command === "get_harness_jobs" ? [job("failed")] : catalog(),
    );
    setup();
    const row = await screen.findByRole("article", { name: "Claude Code" });
    expect(await screen.findByText("Permission denied")).toBeInTheDocument();
    expect(within(row).getByText("Downloading package…")).toBeInTheDocument();
    expect(
      within(row).getByRole("button", { name: "harnessManager.install" }),
    ).toBeEnabled();
    expect(
      screen.queryByText("harnessManager.job.succeeded"),
    ).not.toBeInTheDocument();
  });

  it("does not claim an unchanged version was upgraded", async () => {
    invokeMock.mockImplementation(async (command: string) =>
      command === "get_harness_jobs" ? [job("unchanged")] : catalog(),
    );
    setup();
    expect(
      await screen.findByText("harnessManager.job.unchanged"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText("harnessManager.job.succeeded"),
    ).not.toBeInTheDocument();
  });

  it("recovers from failed detection with a retry", async () => {
    invokeMock.mockRejectedValueOnce(new Error("Detection failed"));
    setup();
    fireEvent.click(
      await screen.findByRole("button", { name: "harnessManager.retry" }),
    );
    expect(await screen.findAllByRole("article")).toHaveLength(
      MODELDECK_CLIENTS.length,
    );
  });
});
