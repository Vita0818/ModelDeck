import { useState } from "react";
import { useTranslation } from "react-i18next";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowUpToLine,
  Check,
  ChevronDown,
  Download,
  ExternalLink,
  Loader2,
  Package,
  RefreshCw,
  Search,
  Settings2,
} from "lucide-react";
import { toast } from "sonner";
import { Page, EmptyState } from "@/components/app/Page";
import type { Route } from "@/components/app/routes";
import { ProviderIcon } from "@/components/ProviderIcon";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Group } from "@/components/ui/group";
import { MODELDECK_CLIENTS } from "@/config/modeldeckClients";
import {
  hasHarnessUpdate,
  type HarnessInstallation,
  type HarnessJob,
  type HarnessUpdate,
} from "@/lib/api/harnesses";
import { useHarnessManager } from "@/lib/query/harnesses";
import { cn } from "@/lib/utils";
import { extractErrorMessage } from "@/utils/errorUtils";
import type { VisibleApps } from "@/types";

type Filter = "all" | "installed" | "updates";

export default function HarnessManagerPage({
  onNavigate,
  visibleApps,
}: {
  onNavigate: (route: Route) => void;
  visibleApps?: VisibleApps;
}) {
  const { t } = useTranslation();
  const { installations, updates, jobs, start } = useHarnessManager();
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const data = installations.data ?? [];
  const busy =
    start.isPending ||
    Boolean(jobs.data?.some((job) => job.status === "running"));
  const updateFor = (id: string) =>
    updates.data?.find((entry) => entry.id === id);
  const counts = {
    all: data.length,
    installed: data.filter((entry) => entry.installed).length,
    updates: data.filter((entry) =>
      hasHarnessUpdate(entry.version, updateFor(entry.id)?.latestVersion),
    ).length,
  };
  const entries = MODELDECK_CLIENTS.flatMap((client) => {
    const entry = data.find((entry) => entry.id === client.id);
    if (
      !entry ||
      !`${client.name} ${client.id}`
        .toLowerCase()
        .includes(search.trim().toLowerCase())
    )
      return [];
    if (filter === "installed" && !entry.installed) return [];
    if (
      filter === "updates" &&
      !hasHarnessUpdate(entry.version, updateFor(entry.id)?.latestVersion)
    )
      return [];
    return [{ client, entry }];
  });

  const refresh = () => {
    void installations.refetch();
    void jobs.refetch();
    void updates.refetch();
  };
  const run = async (entry: HarnessInstallation) => {
    try {
      await start.mutateAsync({
        id: entry.id,
        action: entry.installed ? "update" : "install",
      });
    } catch (error) {
      toast.error(extractErrorMessage(error));
    }
  };

  return (
    <Page
      title={t("harnessManager.title")}
      description={t("harnessManager.description")}
      actions={
        <Button
          variant="outline"
          onClick={refresh}
          disabled={installations.isFetching || updates.isFetching || busy}
        >
          <RefreshCw
            className={cn(
              (installations.isFetching || updates.isFetching) &&
                "motion-safe:animate-spin",
            )}
          />
          {t(
            updates.isFetching
              ? "harnessManager.checking"
              : "harnessManager.checkUpdates",
          )}
        </Button>
      }
    >
      <div className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div
            className="flex gap-1"
            role="group"
            aria-label={t("harnessManager.filter")}
          >
            {(["all", "installed", "updates"] as const).map((value) => (
              <Button
                key={value}
                size="sm"
                variant={filter === value ? "secondary" : "ghost"}
                aria-pressed={filter === value}
                onClick={() => setFilter(value)}
              >
                {t(`harnessManager.filters.${value}`)}
                <span className="ml-1 tabular-nums text-muted-foreground">
                  {counts[value]}
                </span>
              </Button>
            ))}
          </div>
          <div className="relative min-w-40 flex-1 sm:max-w-56">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              className="pl-8"
              placeholder={t("harnessManager.search")}
              aria-label={t("harnessManager.search")}
            />
          </div>
        </div>

        {installations.isLoading ? (
          <div
            className="flex items-center justify-center gap-2 py-16 text-muted-foreground"
            role="status"
          >
            <Loader2 className="size-4 motion-safe:animate-spin" />
            {t("harnessManager.detecting")}
          </div>
        ) : installations.error ? (
          <EmptyState
            icon={<Package className="size-5" />}
            title={t("harnessManager.loadFailed")}
            description={extractErrorMessage(installations.error)}
            action={
              <Button onClick={() => void installations.refetch()}>
                {t("harnessManager.retry")}
              </Button>
            }
          />
        ) : (
          <>
            {(updates.error || jobs.error) && (
              <p role="alert" className="text-sm text-destructive">
                {extractErrorMessage(updates.error || jobs.error)}
              </p>
            )}
            {!entries.length ? (
              <EmptyState
                title={t("harnessManager.noResults")}
                description={t(
                  filter === "updates"
                    ? "harnessManager.noUpdatesHint"
                    : "harnessManager.noResultsHint",
                )}
              />
            ) : (
              <Group>
                {entries.map(({ client, entry }) => (
                  <HarnessRow
                    key={entry.id}
                    client={client}
                    entry={entry}
                    update={updateFor(entry.id)}
                    job={jobs.data?.find((job) => job.id === entry.id)}
                    busy={busy || jobs.isLoading || Boolean(jobs.error)}
                    starting={
                      start.isPending && start.variables?.id === entry.id
                    }
                    onRun={() => void run(entry)}
                    onConfigure={
                      visibleApps && !visibleApps[entry.id]
                        ? undefined
                        : () => onNavigate({ kind: "client", client: entry.id })
                    }
                  />
                ))}
              </Group>
            )}
            <p className="px-1 text-sm text-muted-foreground">
              {t("harnessManager.footer")}
            </p>
          </>
        )}
      </div>
    </Page>
  );
}

function HarnessRow({
  client,
  entry,
  update,
  job,
  busy,
  starting,
  onRun,
  onConfigure,
}: {
  client: (typeof MODELDECK_CLIENTS)[number];
  entry: HarnessInstallation;
  update?: HarnessUpdate;
  job?: HarnessJob;
  busy: boolean;
  starting: boolean;
  onRun: () => void;
  onConfigure?: () => void;
}) {
  const { t } = useTranslation();
  const running = starting || job?.status === "running";
  const available = hasHarnessUpdate(entry.version, update?.latestVersion);
  const automatic = entry.installed ? entry.canUpdate : entry.canInstall;
  const openWebsite = async () => {
    try {
      await invoke("open_external", { url: entry.website });
    } catch (error) {
      toast.error(extractErrorMessage(error));
    }
  };
  const status = running
    ? entry.installed
      ? "updating"
      : "installing"
    : available
      ? "updateAvailable"
      : entry.installed
        ? "installed"
        : "notInstalled";
  const actionLabel = running
    ? t(`harnessManager.${status}`)
    : automatic
      ? t(entry.installed ? "harnessManager.update" : "harnessManager.install")
      : t(
          entry.kind === "desktop"
            ? "harnessManager.download"
            : "harnessManager.instructions",
        );

  return (
    <article aria-label={client.name} className="px-4 py-4">
      <div className="flex flex-wrap items-center gap-3">
        <div className="grid size-10 shrink-0 place-items-center rounded-lg bg-muted/60">
          <ProviderIcon icon={client.icon} name={client.name} size={25} />
        </div>
        <div className="min-w-36 flex-1">
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <h2 className="text-base font-medium">{client.name}</h2>
            <span className="text-2xs text-muted-foreground">
              {t(`harnessManager.kind.${entry.kind}`)}
            </span>
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm">
            <span
              className={cn(
                "inline-flex items-center gap-1",
                available ? "text-primary" : "text-muted-foreground",
              )}
            >
              {running ? (
                <Loader2 className="size-3 motion-safe:animate-spin" />
              ) : (
                entry.installed && <Check className="size-3" />
              )}
              {t(`harnessManager.${status}`)}
            </span>
            {entry.version && (
              <span className="font-mono text-xs tabular-nums text-muted-foreground">
                {entry.version}
                {available && ` → ${update?.latestVersion}`}
              </span>
            )}
            {entry.installed && !entry.version && (
              <span className="text-warning">
                {t("harnessManager.versionUnknown")}
              </span>
            )}
          </div>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-1.5">
          {onConfigure && (
            <Button
              variant="ghost"
              size="icon"
              aria-label={t("harnessManager.configure", { name: client.name })}
              title={t("harnessManager.configure", { name: client.name })}
              onClick={onConfigure}
            >
              <Settings2 className="size-4" />
            </Button>
          )}
          <Button
            variant={entry.installed ? "outline" : "default"}
            size="sm"
            className="min-w-24"
            disabled={automatic && (busy || running)}
            onClick={automatic ? onRun : () => void openWebsite()}
          >
            {running ? (
              <Loader2 className="motion-safe:animate-spin" />
            ) : automatic ? (
              entry.installed ? (
                <ArrowUpToLine />
              ) : (
                <Download />
              )
            ) : (
              <ExternalLink />
            )}
            {actionLabel}
          </Button>
        </div>
      </div>
      {entry.id === "cursor-agent" && (
        <p className="mt-2 text-sm text-muted-foreground">
          {t("harnessManager.cursorCompatibility")}
        </p>
      )}
      {entry.issue && entry.issue !== "desktopDownload" && (
        <p className="mt-2 text-sm text-muted-foreground">
          {t(`harnessManager.issues.${entry.issue}`)}
        </p>
      )}
      {update?.error && (
        <p className="mt-2 text-sm text-warning">
          {t("harnessManager.checkFailed")}: {update.error}
        </p>
      )}
      {job && (
        <div
          className={cn(
            "mt-3 rounded-md px-3 py-2 text-sm",
            job.status === "failed"
              ? "bg-destructive/5 text-destructive"
              : "bg-muted/60 text-muted-foreground",
          )}
          role="status"
          aria-live="polite"
        >
          {t(`harnessManager.job.${job.status}`)}
          {job.afterVersion && (
            <span className="ml-2 font-mono text-xs">{job.afterVersion}</span>
          )}
          {job.error && (
            <p className="mt-1 whitespace-pre-wrap break-words">{job.error}</p>
          )}
        </div>
      )}
      <details className="group mt-2 text-sm text-muted-foreground">
        <summary className="inline-flex cursor-pointer list-none items-center gap-1 rounded py-1 hover:text-foreground [&::-webkit-details-marker]:hidden">
          <ChevronDown className="size-3.5 transition-transform group-open:rotate-180" />
          {t(job ? "harnessManager.detailsAndLog" : "harnessManager.details")}
        </summary>
        <dl className="mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 rounded-md bg-muted/50 p-3 text-xs">
          <dt>{t("harnessManager.source")}</dt>
          <dd>{t(`harnessManager.methods.${entry.method}`)}</dd>
          <dt>{t("harnessManager.latestVersion")}</dt>
          <dd>
            {update?.latestVersion ??
              t(
                update
                  ? "harnessManager.updaterChecks"
                  : "harnessManager.notChecked",
              )}
          </dd>
          {entry.path && (
            <>
              <dt>{t("harnessManager.path")}</dt>
              <dd className="break-all font-mono">{entry.path}</dd>
            </>
          )}
          <dt>{t("harnessManager.website")}</dt>
          <dd>
            <button
              className="break-all text-left text-primary hover:underline"
              onClick={() => void openWebsite()}
            >
              {entry.website}
            </button>
          </dd>
          {(job?.command || entry.command) && (
            <>
              <dt>{t("harnessManager.command")}</dt>
              <dd className="break-all font-mono">
                {job?.command ?? entry.command}
              </dd>
            </>
          )}
        </dl>
        {entry.versionError && (
          <p className="mt-2 whitespace-pre-wrap break-words">
            {entry.versionError}
          </p>
        )}
        {job && (
          <pre
            className="mt-2 max-h-52 overflow-auto whitespace-pre-wrap break-all rounded-md bg-muted p-3 font-mono text-xs"
            aria-label={t("harnessManager.log", { name: client.name })}
          >
            {job.log || t("harnessManager.waitingLog")}
          </pre>
        )}
      </details>
    </article>
  );
}
