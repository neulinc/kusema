// Kusema: keeps latest-beta.json pointing at the newest release, beta or stable.
//
//   bun scripts/ci/beta-manifest.ts <this release's latest.json> <current latest-beta.json or "-"> <output>
//
// Exits 0 and writes <output> when the beta manifest should be replaced; exits
// 0 without writing it when the current one is already as new. The release
// workflow uploads <output> to the fixed `updater-beta` release. See
// docs/releasing.md ("The beta channel").
import { readFileSync, writeFileSync } from "node:fs";
import { compareVersions, parseVersion } from "../../src/lib/semver";

export interface Manifest {
  version: string;
  platforms: Record<string, { url: string; signature: string }>;
  [key: string]: unknown;
}

const NSIS = "windows-x86_64-nsis";
const PLAIN = "windows-x86_64";

/**
 * The beta manifest to publish after a release, or null to keep the current
 * one. A release replaces it only when it's newer, so a stable patch for an
 * older line never moves beta users backwards.
 */
export const nextBetaManifest = (
  current: Manifest | null,
  release: Manifest,
): Manifest | null => {
  if (!parseVersion(release.version)) {
    throw new Error(`Not a version: ${release.version}`);
  }
  if (
    current &&
    parseVersion(current.version) &&
    compareVersions(release.version, current.version) <= 0
  ) {
    return null;
  }
  // Beta users are on NSIS installs (MSI installs can't opt in). A stable
  // manifest's plain Windows entry points at the MSI, so point it at the NSIS
  // installer too, for any copy that doesn't report how it was installed.
  const platforms = { ...release.platforms };
  if (platforms[NSIS]) platforms[PLAIN] = platforms[NSIS];
  delete platforms["windows-x86_64-msi"];
  if (!platforms[PLAIN]) {
    throw new Error(`${release.version} has no Windows NSIS installer`);
  }
  return { ...release, platforms };
};

if (import.meta.main) {
  const [releasePath, currentPath, outPath] = process.argv.slice(2);
  if (!releasePath || !currentPath || !outPath) {
    console.error(
      "usage: beta-manifest.ts <release latest.json> <current latest-beta.json | -> <output>",
    );
    process.exit(2);
  }
  const release = JSON.parse(readFileSync(releasePath, "utf8")) as Manifest;
  const current =
    currentPath === "-"
      ? null
      : (JSON.parse(readFileSync(currentPath, "utf8")) as Manifest);
  const next = nextBetaManifest(current, release);
  if (next) {
    writeFileSync(outPath, JSON.stringify(next, null, 2) + "\n");
    console.log(
      `latest-beta.json: ${current?.version ?? "(none)"} -> ${next.version}`,
    );
  } else {
    console.log(
      `latest-beta.json stays at ${current?.version}: ${release.version} isn't newer`,
    );
  }
}
