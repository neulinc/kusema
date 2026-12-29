// Standalone assert check. Run with: bun src/lib/setupChanges.test.ts
import assert from "node:assert/strict";
import {
  cleanupAfterSwitch,
  formatSize,
  hasChosenWorkingAi,
} from "./setupChanges";

assert.equal(formatSize(697), "697 MB");
assert.equal(formatSize(2922), "2.9 GB");

// A cloud AI with a model and a key: working, so never pre-ticked away.
const anthropic = {
  post_process_provider_id: "anthropic",
  post_process_models: { anthropic: "claude-haiku-5-5" },
  post_process_api_keys: { anthropic: "set" },
};
assert.equal(hasChosenWorkingAi(anthropic), true);
// Without a key, or a model, it doesn't work yet.
assert.equal(
  hasChosenWorkingAi({ ...anthropic, post_process_api_keys: {} }),
  false,
);
assert.equal(
  hasChosenWorkingAi({ ...anthropic, post_process_models: { anthropic: "" } }),
  false,
);
// Ollama needs no key.
assert.equal(
  hasChosenWorkingAi({
    post_process_provider_id: "ollama",
    post_process_models: { ollama: "qwen3:8b" },
  }),
  true,
);
// The built-in AI isn't "another AI".
assert.equal(
  hasChosenWorkingAi({
    post_process_provider_id: "kusema_local",
    post_process_models: { kusema_local: "qwen3.5-4b" },
  }),
  false,
);

// Cleanup off: switching changes nothing about its speed.
assert.deepEqual(
  cleanupAfterSwitch({ post_process_enabled: false }, "qwen3.5-4b"),
  { kind: "same" },
);
// On, not measured yet: Kusema times it after the download.
assert.deepEqual(
  cleanupAfterSwitch({ post_process_enabled: true }, "qwen3.5-4b"),
  { kind: "unknown" },
);
// On, measured quick (a graphics card) or slow (the processor).
assert.deepEqual(
  cleanupAfterSwitch(
    { post_process_enabled: true, local_ai_cleanup_ms: { "qwen3.5-4b": 1805 } },
    "qwen3.5-4b",
  ),
  { kind: "same" },
);
assert.deepEqual(
  cleanupAfterSwitch(
    { post_process_enabled: true, local_ai_cleanup_ms: { "qwen3.5-4b": 7450 } },
    "qwen3.5-4b",
  ),
  { kind: "slow", seconds: 7.5 },
);

console.log("setupChanges: ok");
