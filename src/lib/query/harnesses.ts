import { useEffect } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import type { ClientId } from "@/config/modeldeckClients";
import { deckKeys } from "@/lib/query/deck";
import {
  harnessesApi,
  type HarnessAction,
  type HarnessJob,
} from "@/lib/api/harnesses";

export const harnessKeys = {
  list: ["harnesses", "installations"] as const,
  updates: ["harnesses", "updates"] as const,
  jobs: ["harnesses", "jobs"] as const,
};

export function useHarnessManager() {
  const queryClient = useQueryClient();
  const installations = useQuery({
    queryKey: harnessKeys.list,
    queryFn: harnessesApi.list,
    staleTime: 30_000,
  });
  const updates = useQuery({
    queryKey: harnessKeys.updates,
    queryFn: harnessesApi.checkUpdates,
    enabled: false,
    retry: false,
  });
  const jobs = useQuery({
    queryKey: harnessKeys.jobs,
    queryFn: harnessesApi.jobs,
    refetchInterval: (query) =>
      query.state.data?.some((job) => job.status === "running") ? 1000 : false,
    refetchIntervalInBackground: true,
  });
  const completed = jobs.data
    ?.filter((job) => job.finishedAt)
    .map((job) => `${job.id}:${job.finishedAt}`)
    .join(",");
  useEffect(() => {
    if (completed) {
      void queryClient.invalidateQueries({ queryKey: harnessKeys.list });
      void queryClient.invalidateQueries({ queryKey: deckKeys.view });
    }
  }, [completed, queryClient]);

  const start = useMutation({
    mutationFn: ({ id, action }: { id: ClientId; action: HarnessAction }) =>
      harnessesApi.start(id, action),
    onSuccess: (job) => {
      queryClient.setQueryData<HarnessJob[]>(harnessKeys.jobs, (previous) => [
        ...(previous ?? []).filter((existing) => existing.id !== job.id),
        job,
      ]);
    },
  });
  return { installations, updates, jobs, start };
}
