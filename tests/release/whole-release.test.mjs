// A whole release onto registries that serve nothing of its version yet.
import { wholeRelease } from "./whole-release.mjs";

wholeRelease({
  slug: "whole",
  name: "from nothing published",
  seeded: () => false,
  count: 0,
});
