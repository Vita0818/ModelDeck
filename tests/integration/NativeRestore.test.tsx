import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "sonner";
import { CLIENT_IDS, type ClientId } from "@/config/modeldeckClients";
import HarnessPage from "@/components/deck/HarnessPage";
import { deckFixture } from "../fixtures/deck";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

function activeFixture(client: ClientId) {
  const fixture = deckFixture();
  fixture.store.activeBindings[client] = fixture.store.bindings[client];
  fixture.commands = { [client]: "'/tmp/modeldeck-launcher'" };
  return fixture;
}

function renderClient(client: ClientId) {
  const query = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={query}>
      <HarnessPage client={client} onNavigate={() => {}} />
    </QueryClientProvider>,
  );
}

describe("restore original native configuration", () => {
  beforeEach(() => invokeMock.mockReset());

  it.each(CLIENT_IDS)(
    "restores %s without saving or applying another connection",
    async (client) => {
      const fixture = activeFixture(client);
      invokeMock.mockImplementation(async (action: string) => {
        if (action === "get_deck") return fixture;
        if (action === "reset_deck_binding") {
          return {
            ...fixture,
            commands: {},
            store: { ...fixture.store, revision: 1, activeBindings: {} },
          };
        }
        return null;
      });
      renderClient(client);
      fireEvent.click(
        await screen.findByRole("button", { name: "deck.restoreNative" }),
      );
      await waitFor(() =>
        expect(invokeMock).toHaveBeenCalledWith("reset_deck_binding", {
          client,
          revision: 0,
        }),
      );
      expect(
        await screen.findByText("deck.nativeSelection"),
      ).toBeInTheDocument();
      expect(
        screen.queryByText("'/tmp/modeldeck-launcher'"),
      ).not.toBeInTheDocument();
      expect(
        screen.queryByRole("button", { name: "deck.restoreNative" }),
      ).not.toBeInTheDocument();
      expect(toast.success).toHaveBeenCalledWith(
        ["cursor", "claude-desktop"].includes(client)
          ? "deck.restoredRestart"
          : "deck.restored",
      );
      expect(
        invokeMock.mock.calls.some(
          ([action]) =>
            action === "save_deck" || action === "apply_deck_binding",
        ),
      ).toBe(false);
    },
  );

  it("keeps restore accessible when the endpoint list is empty", async () => {
    const fixture = activeFixture("codex");
    fixture.store.endpoints = {};
    fixture.compatibility = [];
    invokeMock.mockImplementation(async (action: string) => {
      if (action === "get_deck") return fixture;
      if (action === "reset_deck_binding")
        return {
          ...fixture,
          store: { ...fixture.store, revision: 1, activeBindings: {} },
        };
      return null;
    });
    renderClient("codex");
    fireEvent.click(
      await screen.findByRole("button", { name: "deck.restoreNative" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reset_deck_binding", {
        client: "codex",
        revision: 0,
      }),
    );
    expect(
      screen.queryByRole("button", { name: "deck.restoreNative" }),
    ).not.toBeInTheDocument();
  });

  it("explains recovery without an original backup instead of claiming an exact restore", async () => {
    const fixture = activeFixture("codex");
    invokeMock.mockImplementation(async (action: string) => {
      if (action === "get_deck") return fixture;
      if (action === "reset_deck_binding")
        return {
          ...fixture,
          restoredWithoutBackup: true,
          store: { ...fixture.store, activeBindings: {}, revision: 1 },
        };
      return null;
    });
    renderClient("codex");
    fireEvent.click(
      await screen.findByRole("button", { name: "deck.restoreNative" }),
    );
    await waitFor(() =>
      expect(toast.success).toHaveBeenCalledWith("deck.restoredWithoutBackup"),
    );
    expect(await screen.findByText("deck.nativeSelection")).toBeInTheDocument();
  });

  it("retains the active connection and reports a restore conflict", async () => {
    const fixture = activeFixture("muse");
    invokeMock.mockImplementation(async (action: string) => {
      if (action === "get_deck") return fixture;
      if (action === "reset_deck_binding")
        throw new Error("model setting changed after apply");
      return null;
    });
    renderClient("muse");
    fireEvent.click(
      await screen.findByRole("button", { name: "deck.restoreNative" }),
    );
    await waitFor(() =>
      expect(toast.error).toHaveBeenCalledWith(
        "model setting changed after apply",
      ),
    );
    expect(
      screen.getByRole("button", { name: "deck.restoreNative" }),
    ).toBeEnabled();
    expect(screen.getByText("'/tmp/modeldeck-launcher'")).toBeInTheDocument();
    expect(screen.queryByText("deck.nativeSelection")).not.toBeInTheDocument();
  });

  it("blocks applying an unavailable client and keeps restore accessible", async () => {
    const fixture = activeFixture("muse");
    fixture.unavailableClients = ["muse"];
    fixture.unavailableActiveClients = ["muse"];
    invokeMock.mockResolvedValue(fixture);

    renderClient("muse");
    expect(
      await screen.findByText("deck.activeBindingUnavailable"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "deck.saveAndApply" }),
    ).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "deck.restoreNative" }),
    ).toBeEnabled();
    expect(screen.getByText("deck.installBeforeApply")).toBeInTheDocument();
    expect(
      screen.queryByText("'/tmp/modeldeck-launcher'"),
    ).not.toBeInTheDocument();
  });
});
