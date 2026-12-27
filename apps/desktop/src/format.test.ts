import assert from "node:assert/strict";
import test from "node:test";

import {
  formatDbfs,
  formatElapsed,
  formatLoss,
  meterPercent,
  parsePort,
  stateLabel,
} from "./format.ts";

test("meters cover -60 to 0 dBFS", () => {
  assert.equal(meterPercent(-12), 80);
  assert.equal(meterPercent(3), 100);
  assert.equal(meterPercent(-90), 0);
  assert.equal(meterPercent(null), 0);
  assert.equal(formatDbfs(-12.4), "-12 dB");
  assert.equal(formatDbfs(null), "silent");
});

test("elapsed time grows from minutes to hours", () => {
  assert.equal(formatElapsed(0), "00:00");
  assert.equal(formatElapsed(65_900), "01:05");
  assert.equal(formatElapsed(3_600_000 + 62_000), "1:01:02");
});

test("loss is relative to all sent packets", () => {
  assert.equal(formatLoss(0, 0), "0.0 %");
  assert.equal(formatLoss(1, 99), "1.0 %");
});

test("ports are validated", () => {
  assert.equal(parsePort(" 47800 "), 47800);
  for (const text of ["", "0", "65536", "80a", "-1", "1.5"]) {
    assert.equal(parsePort(text), null, text);
  }
});

test("every state has a label", () => {
  assert.equal(stateLabel("waiting"), "Waiting for phone");
  assert.equal(stateLabel("streaming"), "Streaming");
});
