// Standalone assert check. Run with: bun src/lib/semver.test.ts
import assert from "node:assert/strict";
import { compareVersions, isPrerelease, parseVersion } from "./semver";

const lt = (a: string, b: string) => {
  assert.ok(compareVersions(a, b) < 0, `${a} < ${b}`);
  assert.ok(compareVersions(b, a) > 0, `${b} > ${a}`);
};

lt("0.5.6", "0.5.7");
lt("0.5.7", "0.6.0-beta.1");
lt("0.6.0-beta.1", "0.6.0-beta.2");
lt("0.6.0-beta.2", "0.6.0-beta.10");
lt("0.6.0-beta.10", "0.6.0");
lt("0.6.0", "0.6.1-beta.1");
lt("0.6.0-alpha.1", "0.6.0-beta.1");
lt("0.6.0-beta", "0.6.0-beta.1");
lt("1.0.0-1", "1.0.0-alpha");
lt("0.9.9", "0.10.0");

assert.equal(compareVersions("0.6.0-beta.1", "v0.6.0-beta.1"), 0);
assert.equal(compareVersions("0.6.0", "0.6.0+build.5"), 0);
assert.equal(compareVersions("garbage", "0.6.0"), 0);

assert.equal(isPrerelease("0.6.0-beta.1"), true);
assert.equal(isPrerelease("0.5.7"), false);
assert.equal(isPrerelease("nonsense"), false);
assert.deepEqual(parseVersion("v1.2.3-rc.1"), {
  major: 1,
  minor: 2,
  patch: 3,
  pre: ["rc", "1"],
});
