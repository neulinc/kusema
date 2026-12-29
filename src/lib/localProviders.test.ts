// Standalone assert check. Run with: bun src/lib/localProviders.test.ts
import assert from "node:assert/strict";
import {
  isExternalLocalProvider,
  isKeyOptional,
  isLocalProvider,
  localFirst,
  providerGroups,
  setUpUrl,
} from "./localProviders";

assert.equal(isLocalProvider("kusema_local"), true);
assert.equal(isExternalLocalProvider("kusema_local"), false);
assert.equal(isExternalLocalProvider("ollama"), true);
assert.equal(isLocalProvider("ollama"), true);
assert.equal(isLocalProvider("lmstudio"), true);
assert.equal(isLocalProvider("custom"), false);
assert.equal(isLocalProvider("openai"), false);
assert.equal(isLocalProvider(undefined), false);

// No key is asked for on this computer, or for Custom.
for (const id of ["kusema_local", "ollama", "lmstudio", "custom"])
  assert.equal(isKeyOptional(id), true, id);
for (const id of ["openai", "anthropic", "groq", undefined])
  assert.equal(isKeyOptional(id), false, String(id));

// Each local provider has a how-to link.
assert.match(setUpUrl("ollama") ?? "", /^https:\/\/ollama\.com\//);
assert.match(setUpUrl("lmstudio") ?? "", /^https:\/\/lmstudio\.ai\//);
assert.equal(setUpUrl("openai"), undefined);

// Local ones first, whatever order a saved list has them in.
const saved = [
  { id: "openai" },
  { id: "anthropic" },
  { id: "custom" },
  { id: "ollama" },
  { id: "lmstudio" },
  { id: "kusema_local" },
];
assert.deepEqual(
  localFirst(saved).map((p) => p.id),
  ["ollama", "lmstudio", "kusema_local", "openai", "anthropic", "custom"],
);

// Groq, Cerebras, Z.AI and Custom go under "More providers", unless chosen
// or given a key.
const all = ["kusema_local", "openai", "groq", "cerebras", "zai", "custom"].map(
  (id) => ({ id }),
);
const ids = (ps: { id: string }[]) => ps.map((p) => p.id);
let groups = providerGroups(all, "openai", {});
assert.deepEqual(ids(groups.main), ["kusema_local", "openai"]);
assert.deepEqual(ids(groups.more), ["groq", "cerebras", "zai", "custom"]);
groups = providerGroups(all, "groq", { zai: "key", cerebras: " " });
assert.deepEqual(ids(groups.main), ["kusema_local", "openai", "groq", "zai"]);
assert.deepEqual(ids(groups.more), ["cerebras", "custom"]);

console.log("local providers: ok");
