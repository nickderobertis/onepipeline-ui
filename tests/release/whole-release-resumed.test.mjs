// A whole release onto what v0.40.0's failed run left on each registry, by the
// bytes this release built.
import { wholeRelease } from "./whole-release.mjs";

wholeRelease({
  slug: "resumed",
  name: "over v0.40.0's wheels and npm platform package",
  seeded: (a) =>
    (a.kind === "wheel" &&
      ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"].includes(
        a.target,
      )) ||
    (a.kind === "npm" && a.target === "x86_64-unknown-linux-gnu"),
  count: 3,
});
