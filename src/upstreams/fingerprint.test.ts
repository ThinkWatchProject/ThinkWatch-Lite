import { expect, it, vi } from "vitest";
import { runFingerprintSuite } from "./fingerprint";

const request = vi.hoisted(() => vi.fn());
vi.mock("@/control", () => ({ call: request }));

it("uses identical questions per route and discards partial replies without retrying", async () => {
  const completed = vi.fn();
  const seen: Record<string, number[]> = { a: [], b: [], c: [] };
  const reports: string[][] = [];
  request.mockImplementation(async (endpoint, args) => {
    if (endpoint === "Fingerprint") {
      reports.push(args.map((sample: { text: string }) => sample.text));
      return { status: "ranked" };
    }
    const { provider, expected } = args;
    const index = seen[provider]!.push(expected);
    if (provider === "b" && index === 2) return { measurement: { ok: false } };
    return { measurement: { ok: true }, sample: { expected, text: provider } };
  });
  await runFingerprintSuite("model", ["a", "b", "c"], new AbortController().signal, vi.fn(), completed, "failed");
  expect(new Set(seen.a).size).toBe(3);
  expect(seen.b).toEqual(seen.a!.slice(0, 2));
  expect(seen.c).toEqual(seen.a);
  expect(reports).toEqual([["a", "a", "a"], ["c", "c", "c"]]);
  expect(completed).toHaveBeenNthCalledWith(2, { provider: "b", error: "failed" });
});

it("stops after the in-flight request when the user cancels", async () => {
  const controller = new AbortController();
  const completed = vi.fn();
  request.mockReset().mockImplementation(async () => {
    controller.abort();
    return { measurement: { ok: true }, sample: { text: "42" } };
  });
  await runFingerprintSuite("model", ["a", "b"], controller.signal, vi.fn(), completed, "failed");
  expect(request).toHaveBeenCalledTimes(1);
  expect(completed).not.toHaveBeenCalled();
});
