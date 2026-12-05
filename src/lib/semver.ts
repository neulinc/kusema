// Kusema: semantic version comparison, pre-releases included
// (0.6.0-beta.1 < 0.6.0-beta.2 < 0.6.0-beta.10 < 0.6.0 < 0.6.1).
// Used by What's New and by the release workflow's beta manifest step
// (scripts/ci/beta-manifest.ts), so both agree with the app's updater.

export interface Version {
  major: number;
  minor: number;
  patch: number;
  pre: string[];
}

const PATTERN =
  /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/;

export const parseVersion = (text: string): Version | null => {
  const match = text.trim().match(PATTERN);
  if (!match) return null;
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    pre: match[4] ? match[4].split(".") : [],
  };
};

export const isPrerelease = (text: string): boolean =>
  (parseVersion(text)?.pre.length ?? 0) > 0;

const NUMERIC = /^\d+$/;

const compareIdentifiers = (a: string, b: string): number => {
  const aNum = NUMERIC.test(a);
  const bNum = NUMERIC.test(b);
  if (aNum && bNum) return Number(a) - Number(b);
  // Numeric identifiers sort before alphanumeric ones.
  if (aNum) return -1;
  if (bNum) return 1;
  return a < b ? -1 : a > b ? 1 : 0;
};

/** Negative if a < b, 0 if equal, positive if a > b. Unparseable: 0. */
export const compareVersions = (a: string, b: string): number => {
  const va = parseVersion(a);
  const vb = parseVersion(b);
  if (!va || !vb) return 0;
  for (const key of ["major", "minor", "patch"] as const) {
    if (va[key] !== vb[key]) return va[key] - vb[key];
  }
  // A release sorts after its pre-releases.
  if (!va.pre.length || !vb.pre.length) {
    return (va.pre.length ? -1 : 0) + (vb.pre.length ? 1 : 0);
  }
  for (let i = 0; i < Math.max(va.pre.length, vb.pre.length); i += 1) {
    if (va.pre[i] === undefined) return -1;
    if (vb.pre[i] === undefined) return 1;
    const order = compareIdentifiers(va.pre[i], vb.pre[i]);
    if (order) return order;
  }
  return 0;
};
