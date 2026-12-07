import { invoke } from "@tauri-apps/api/core";
import type { ClientId } from "@/config/modeldeckClients";

export type Protocol =
  | "openai-chat"
  | "openai-responses"
  | "anthropic"
  | "gemini";
export const PROTOCOLS: Protocol[] = [
  "openai-chat",
  "openai-responses",
  "anthropic",
  "gemini",
];
export const PROTOCOL_LABELS: Record<Protocol, string> = {
  "openai-chat": "OpenAI Chat Completions",
  "openai-responses": "OpenAI Responses",
  anthropic: "Anthropic Messages",
  gemini: "Gemini",
};
export interface UpstreamProvider {
  id: string;
  name: string;
  baseUrl: string;
  protocol: Protocol;
  providerMeta?: Record<string, unknown> | null;
  apiKey: string;
  keyEnv: string;
  keySource?: "stored" | "env" | null;
}
export interface ModelResource {
  id: string;
  providerId: string;
  upstreamId: string;
  name: string;
  context: number;
  output: number;
  reasoning: string[];
  reasoningSupported?: boolean | null;
  claudeBehavesAs?: string;
  tools: boolean;
  images: boolean;
}

export const REASONING_LEVELS = [
  "none",
  "minimal",
  "low",
  "medium",
  "high",
  "xhigh",
  "max",
  "ultra",
];

export function reasoningLevelOptions(protocol: Protocol): string[] {
  if (protocol === "anthropic")
    return ["low", "medium", "high", "xhigh", "max"];
  if (protocol === "gemini") return ["minimal", "low", "medium", "high"];
  return REASONING_LEVELS;
}

export function presetReasoningLevels(
  modelId: string,
  protocol: Protocol,
  baseUrl: string,
): string[] {
  const model = modelId.toLowerCase().split("/").at(-1) ?? "";
  const common = ["low", "medium", "high"];
  if (
    protocol === "openai-chat" &&
    /^https:\/\/openrouter\.ai(?:\/|$)/i.test(baseUrl)
  ) {
    return common;
  }
  if (model.startsWith("deepseek-v4")) return ["high", "max"];
  if (model.startsWith("gpt-5.6") || model.startsWith("gpt-6")) {
    return [...common, "xhigh", "max"];
  }
  if (/^gpt-[5-9]|^o[134](?:-|$)/.test(model)) return common;
  if (
    /claude-(?:opus|sonnet)-5|claude-(?:fable|mythos)-|claude-haiku-5\.5/.test(
      model,
    )
  ) {
    return [...common, "xhigh", "max"];
  }
  if (/claude-(?:opus-4[.-][5-8]|sonnet-4[.-]6)/.test(model)) return common;
  if (protocol === "gemini" && model.startsWith("gemini-3")) {
    return model.includes("flash") ? ["minimal", ...common] : ["low", "high"];
  }
  // A catalog flag can describe a toggle or a token budget with no effort enum.
  return [];
}

export function defaultReasoningEffort(model?: ModelResource): string {
  if (!model || model.reasoningSupported === false) return "";
  if (model.reasoning.includes("max")) return "max";
  return (
    ["ultra", "xhigh", "high", "medium", "low", "minimal", "none"].find(
      (effort) => model.reasoning.includes(effort),
    ) ?? ""
  );
}

export interface ModelRoute {
  modelId: string;
  effort: string;
}
export interface ExposedEndpoint {
  id: string;
  name: string;
  protocols: Protocol[];
  publicUrl: string;
  token: string;
  routes: Record<string, ModelRoute>;
}
export interface HarnessBinding {
  inputProtocol?: Protocol;
  endpointId: string;
  model: string;
  utilityModel: string;
  executable: string;
}
export interface DeckStore {
  schemaVersion: number;
  revision: number;
  providers: Record<string, UpstreamProvider>;
  models: Record<string, ModelResource>;
  endpoints: Record<string, ExposedEndpoint>;
  bindings: Partial<Record<ClientId, HarnessBinding>>;
  activeBindings: Partial<Record<ClientId, HarnessBinding>>;
  migration: {
    importedProviders: number;
    importedModels: number;
    retained: string[];
  };
}
export interface Compatibility {
  client: ClientId;
  endpointId: string;
  models: string[];
  issue?: string | null;
}
export interface DeckView {
  store: DeckStore;
  compatibility: Compatibility[];
  retiredProviderIds?: string[];
  unavailableClients?: ClientId[];
  unavailableActiveClients?: ClientId[];
  origin: string;
  commands?: Partial<Record<ClientId, string>>;
  restoredWithoutBackup?: boolean;
}

export const deckApi = {
  get: () => invoke<DeckView>("get_deck"),
  save: (store: DeckStore) => invoke<DeckView>("save_deck", { store }),
  apply: (client: ClientId, revision: number) =>
    invoke<{ view: DeckView; restartRequired: boolean; command?: string }>(
      "apply_deck_binding",
      { client, revision },
    ),
  restore: (client: ClientId, revision: number) =>
    invoke<DeckView>("reset_deck_binding", { client, revision }),
};
