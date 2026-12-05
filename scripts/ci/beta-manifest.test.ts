// Standalone assert check. Run with: bun scripts/ci/beta-manifest.test.ts
import assert from "node:assert/strict";
import { nextBetaManifest, type Manifest } from "./beta-manifest";

const entry = (file: string) => ({ url: `https://x/${file}`, signature: "s" });

const stable = (version: string): Manifest => ({
  version,
  notes: "",
  platforms: {
    "windows-x86_64": entry(`Kusema_${version}_x64_en-US.msi`),
    "windows-x86_64-msi": entry(`Kusema_${version}_x64_en-US.msi`),
    "windows-x86_64-nsis": entry(`Kusema_${version}_x64-setup.exe`),
  },
});

const beta = (version: string): Manifest => ({
  version,
  platforms: {
    "windows-x86_64": entry(`Kusema_${version}_x64-setup.exe`),
    "windows-x86_64-nsis": entry(`Kusema_${version}_x64-setup.exe`),
  },
});

// The first release creates it.
assert.equal(nextBetaManifest(null, stable("0.5.7"))?.version, "0.5.7");
// A beta replaces an older stable; a newer beta replaces it.
assert.equal(
  nextBetaManifest(stable("0.5.7"), beta("0.6.0-beta.1"))?.version,
  "0.6.0-beta.1",
);
assert.equal(
  nextBetaManifest(beta("0.6.0-beta.1"), beta("0.6.0-beta.2"))?.version,
  "0.6.0-beta.2",
);
assert.equal(
  nextBetaManifest(beta("0.6.0-beta.2"), beta("0.6.0-beta.10"))?.version,
  "0.6.0-beta.10",
);
// The stable release replaces its betas, so beta users are never stranded.
assert.equal(
  nextBetaManifest(beta("0.6.0-beta.3"), stable("0.6.0"))?.version,
  "0.6.0",
);
// A stable patch on the old line doesn't move beta users backwards.
assert.equal(nextBetaManifest(beta("0.6.0-beta.2"), stable("0.5.8")), null);
// Re-running the same release changes nothing.
assert.equal(
  nextBetaManifest(beta("0.6.0-beta.2"), beta("0.6.0-beta.2")),
  null,
);

// Stable manifests point beta users at the NSIS installer, never the MSI.
const fromStable = nextBetaManifest(beta("0.6.0-beta.3"), stable("0.6.0"))!;
assert.match(fromStable.platforms["windows-x86_64"].url, /-setup\.exe$/);
assert.equal(fromStable.platforms["windows-x86_64-msi"], undefined);
assert.equal(fromStable.notes, "");

// Broken inputs fail the step rather than publishing a bad manifest.
assert.throws(() => nextBetaManifest(null, { ...beta("x"), version: "x" }));
assert.throws(() =>
  nextBetaManifest(null, { version: "0.6.0", platforms: {} }),
);
