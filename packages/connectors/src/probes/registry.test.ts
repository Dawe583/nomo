import test, { describe } from "node:test";
import assert from "node:assert/strict";

import { pickProbes } from "./registry.ts";

describe("probe registry", () => {
  test("picks probes by connector", () => {
    assert.deepEqual(pickProbes("postgres").map((probe) => probe.id), ["postgres.count", "postgres.cascade"]);
    assert.deepEqual(pickProbes("s3").map((probe) => probe.id), ["s3.object_count", "s3.versioning"]);
  });

  test("unknown connector has no probes", () => {
    assert.deepEqual(pickProbes("stripe"), []);
  });
});
