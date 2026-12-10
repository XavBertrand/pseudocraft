// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { AssistanceUpdate, ReviewAssistance } from "../types/workspace";
import { useReviewAssistance } from "./useReviewAssistance";

it("cancels the owned native job, discarding a result in flight", async () => {
  let finish!: (value: AssistanceUpdate) => void;
  const held = new Promise<AssistanceUpdate>(resolve => { finish = resolve; });
  const backend = {
    start: vi.fn<ReviewAssistance["start"]>().mockResolvedValue(1),
    poll: vi.fn<ReviewAssistance["poll"]>().mockImplementation(() => held),
    cancel: vi.fn<ReviewAssistance["cancel"]>().mockResolvedValue(undefined),
  };
  const selection = { caseId: "a", generation: 1 };
  const { result } = renderHook(() => useReviewAssistance(backend, selection, "draft-a", "augmentation", true, true));
  await waitFor(() => expect(backend.poll).toHaveBeenCalledOnce());
  await act(async () => result.current.cancel());
  expect(backend.cancel).toHaveBeenCalledWith(selection, "draft-a", "augmentation", 1);
  await act(async () => finish({ status: "complete", augmentation: {
    suggestions: [{ span: { start: 5, end: 9 }, category: "person" }],
    windowLimitReached: false, unavailable: false, withheldConflicts: 0,
  } }));
  expect(result.current.status).toBe("cancelled");
  expect(result.current.augmentation).toBeUndefined();
});

it("uses the current scope only, cancelling a late start in the previous review", async () => {
  let firstStart!: (id: number) => void;
  const held = new Promise<number>(resolve => { firstStart = resolve; });
  const backend = {
    start: vi.fn<ReviewAssistance["start"]>().mockImplementationOnce(() => held).mockResolvedValue(2),
    poll: vi.fn<ReviewAssistance["poll"]>().mockResolvedValue({ status: "complete" }),
    cancel: vi.fn<ReviewAssistance["cancel"]>().mockResolvedValue(undefined),
  };
  const { result, rerender } = renderHook(({ token, generation }) =>
    useReviewAssistance(backend, { caseId: "a", generation }, token, "augmentation", true, true),
  { initialProps: { token: "draft-a", generation: 1 } });
  await waitFor(() => expect(backend.start).toHaveBeenCalledOnce());
  rerender({ token: "draft-b", generation: 2 });
  await waitFor(() => expect(result.current.status).toBe("complete"));
  await act(async () => firstStart(1));
  expect(backend.cancel).toHaveBeenCalledWith({ caseId: "a", generation: 1 }, "draft-a", "augmentation", 1);
  expect(backend.poll).toHaveBeenCalledExactlyOnceWith({ caseId: "a", generation: 2 }, "draft-b", "augmentation", 2);
  expect(result.current.status).toBe("complete");
});
