import { expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { patchConfig } from "./patch";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

// PatchOp 和 call 的请求体由 Core 生成的类型检查。这里验证实际发给原生端的操作和版本。
it("同一次补丁保持操作顺序，并带上编辑时的版本", async () => {
  await patchConfig([
    { op: "remove", path: "providers[0]" },
    { op: "clear", path: "routes" },
  ], "v7");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("call", {
    endpoint: "PatchConfig",
    params: [],
    req: {
      base_version: "v7",
      ops: [
        { op: "remove", path: "providers[0]" },
        { op: "clear", path: "routes" },
      ],
    },
  });
});
