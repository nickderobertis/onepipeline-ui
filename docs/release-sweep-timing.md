# Release pull request sweep timing

Measured 2026-10-19, against release PR #368. These are estimates of complete
jobs, including provisioning and cache saves, not a promise about arbitrary
registry outages. The next release-PR CI run is the validation; no CI run was
triggered, rerun or cancelled to produce these measurements.

## Evidence and work removed

The source logs can be fetched with GET only:

```sh
gh api repos/nickderobertis/onepipeline-ui/actions/jobs/118043738773/logs
gh api repos/nickderobertis/onepipeline-ui/actions/jobs/117862781028/logs
gh api repos/nickderobertis/onepipeline-ui/actions/jobs/118043738531/logs
gh api repos/nickderobertis/onepipeline-ui/actions/jobs/117862781006/logs
```

The first two are Linux in runs 39247750671 and 39190752893; the last two
are Windows in those runs. Nx static-output groups are emitted at task completion,
not task start. Start times below were recovered using the pinned Nx scheduler's
six slots, dependency edges, reverse-dependency priority and project priority;
adding the listed task durations reproduces the completion order. A cancelled
job's elapsed time is a lower bound, not its completed sweep duration.

| Observation | Earlier release PR | Later release PR |
| --- | ---: | ---: |
| Linux instrumented unit tier | 546 s | 129 s |
| Linux instrumented repo-tooling tier | 648 s | 257 s |
| Linux instrumented e2e tier | 612 s | 541 s |
| Linux baseline provisioning | 536 s | 722 s |
| Linux linked-report tier | 615 s | 407 s |
| Linux browser e2e | 555 s | 527 s |
| Linux release tests | at least 974 s (cancelled) | 1093 s |
| Windows test tiers all finished, from Nx start | 438 s | 690 s |
| Windows install-smoke | 1146 s | unfinished at cancellation |

In the later Linux log, the release target started about 534 s after Nx started.
Its dry-run build suite took 852.062 s, publication suite 165.583 s, and all
release tests 1092.894 s. The command inside the first suite took 794 s. These
are nested intervals: they must not be added to each other. The remaining
release tests account for about 75 s. The release rehearsal now has its own
target, with two dependents, so its tools run at the head of the queue and the
rehearsal follows them rather than trailing the test tiers. Tools tests follow
the rehearsal because they recreate its Python environment. (Since split
further: the journeys over the rehearsal's files run after it in `test-staged`,
those that read none of them beside it in `test-standalone`, and the check,
npm-upload and tools tests after all three;
[linux-cold-cache-timing.md](linux-cold-cache-timing.md).)

Changes preserve all assertions in the release journeys:

- Install-smoke uses `cargo install --debug`, sharing the dev build used by the
  browser server. It still tests the installed executable through
  `smoke-published.sh`. Its former release-profile compile is covered by the
  rehearsal's manylinux build on Linux and the actual release builds on every
  platform. This is a profile change, not a claim to test a release-profile
  local install on Windows anymore.
- The broader Linux selection drops wheel-smoke: the rehearsal calls the same
  `wheel-linux` recipe and installs and runs its wheel through the staged-release
  verifier. The removed invocation's version, help, health and exit-code smoke
  assertions remain in that verifier's call to `smoke-published.sh`. The affected
  selection still runs wheel-smoke. Two containers previously built into one
  wheel target directory, contending on Cargo's lock.
- Bootstrap no longer compiles the browser's API server. Its browser test
  dependency still builds that server; compilation overlaps the tiers instead
  of delaying every tier. No browser journey or assertion was removed.
- Baseline provisioning shares intermediate debug units with the current tree,
  while keeping the base binary in its separate scratch target. A fresh native
  compiler forwarder gives each archived workspace a distinct Cargo artifact
  namespace without changing dependency units or compiler options. It still
  builds the base manifest under its own lock and verifies the stamped commit.
  This uses Cargo's documented [workspace-wrapper filename hashing](https://doc.rust-lang.org/cargo/reference/environment-variables.html#environment-variables-cargo-reads).
- The auditable build likewise shares intermediate dependency units, keeps its
  own executable, and clears Cargo's test-process package environment. The same
  linked-report requests and dependency-report assertions still run.

Local four-job cold compiles into `/tmp` measured release 527.37 s versus debug
144.07 s (`RUSTC_WRAPPER=`); with the host's compiler cache, 685.24 s versus
174.81 s. A release-profile experiment took 434.50 s without the wrapper but
was not adopted. These are compile comparisons, not full sweep measurements.
The former attempt's local sweeps exited nonzero and are not successful timing
proofs. Shared-host load and build locks make their wall times unsuitable for
scaling hosted runner times directly.

## Finished-tree forecast and cap

The Linux schedule uses both observed tier envelopes, retaining the full
407–615 s linked-report duration even though its duplicate compile was cut.
It budgets 120–180 s for baseline provisioning, 47–240 s for the browser server
now inside the sweep, 60 s for dev install, and 1018 s for the unchanged rehearsal
plus 75 s for its other release tests. Six workers overlap these intervals;
adding every tier would double-count most of the job. Budget another 30 s in
repo-tooling for native-forwarder setup in its guard journeys, plus 60 s for
the separate baseline-reuse target (its measured test times were 34.9–58.7 s).
The resulting Nx critical path is 1146 s for the warmer envelope and 1234 s
for the colder one.
Conservatively add 5 s to both critical paths for a cold frontend build, without
crediting its overlap: 1151 s and 1239 s.

For the complete Linux job, the warm case adds 90 s provisioning and 60 s
post steps: 1301 s, or 21.7 min. The cold case reserves 180 s provisioning and
120 s post steps: 1539 s, or 25.7 min. Provisioning was 125 s in the later log;
the earlier log included a serial 178 s API compile now moved into Nx. Reserve
another 16% over the cold envelope for runner speed, earlier rehearsal CPU
contention, Docker setup and overlap uncertainty: 1785.3 s, rounded up to
**29.8 min**. The resulting forecast is **21.7–29.8 min**. The large observed instrumented-tier
variance is included by using both envelopes before this residual margin.

Windows keeps the affected cross-platform selection even on a release PR.
With the duplicate release install compile removed, the observed non-install
critical path is 438–690 s. The later run had already completed every other tier
at 12:12:04, 19.8 min after job setup began, despite its old serial bootstrap
compile. Budgeting a dev install without credit for bootstrap overlap, another
120 s for cache saves, and 14% residual runner/build-lock variance gives
(19.8 + 2) × 1.14 = **24.9 min**. The forecast is **16–25 min**; it conservatively
credits no saving from moving bootstrap's compile and assumes no Nx test-cache
hits. Reserve 30 s of extra native-forwarder work in repo-tooling. Its observed
106–200 s lead over the last Windows test tier also accommodates the separate
60 s reuse journey when baseline-specific inputs select it; the 14% residual
covers overlap and CPU-contention uncertainty. That new edge is not selected
for a version-only release diff (Cargo.toml, Cargo.lock and CHANGELOG.md), as
`/tmp/sweepcap/scoped-release-version-graph.json` verifies through real Nx.
Local debug/release measurements support eliminating the release install tail,
but do not measure Windows compilation speed.

Linux's upper end exceeds 25.5 min (85% of 30), so only its cap changes:
`ceil(29.8 / 0.85) = 36` minutes. Its upper estimate leaves 17.2% of that cap.
Windows stays at 30 minutes; 25 min leaves 16.7%. Lint and macOS stay at 30.
The workflow, cancelled-cache verdict, CI job tests and AGENTS.md agree on these
caps. This is a timeout allowance for the measured remaining work, not a new
performance threshold or permission to skip checks.

A later complete Linux job over 29.8 min or Windows job over 25 min falsifies
this forecast. Inspect per-target durations and queue delay first; include setup
and cache-save time, and distinguish cache hits from compilation. Registry
unavailability has no finite completion-time estimate.

## Local verification on the finished tree

| Real interface | Result |
| --- | --- |
| `onepipeline-ui-release:test`, including its dependencies | All 15 rehearsal and 30 smaller tests passed; 13m36s, zero Nx cache hits |
| `dag-ui-e2e:test` | All 139 passed; 8m52s including prerequisites |
| `dag-ui-e2e:test-isolation` | Both passed; 51.6 s of tests |
| `dag-ui-e2e:bootstrap` and `dag-ui:build-api-server` | Passed |
| `onepipeline-ui-repo-tooling:test` | All 184 guard, graph and packaging tests passed |
| `onepipeline-ui-baseline-reuse:test` and `test-quick` | The real Cargo reuse/source-identity/failure/recovery journey passed through both targets |
| `onepipeline-ui-linked-report:test` and `onepipeline-ui-baseline:test-baseline` | Real server journeys and base/head API comparisons passed after the cache correction |
| `onepipeline-ui-ci-jobs:test` | All ten recipe-selection journeys passed |
| `github-workflows:test`, `test-ci-jobs` and `budgets` | Passed; full workflow suite has 56 tests |
| `onepipeline-ui:ensure-baseline` | Forced real SDK-backed rebuild, stamp removed first: passed in 68.3 s including Nx startup |
| `onepipeline-ui:install-smoke` | Passed in 50.4 s including its smoke journey |
| `just lint`, `just fmt-check`, static and judged diff lint | Passed |

The final release run used warm Cargo artifacts, not replayed Nx results.
Its dry-run command took 470 s, build/install suite 563.270 s, and rehearsal
about 12m53s. A preceding build/install suite passed in 799.736 s (dry-run
712 s); that entire invocation failed later and is not a passing full-target
proof. These measurements retain the CI-based forecast above rather than
scaling hosted-runner times from the warm local run. Raising the dev install
model allowance from 30 to 60 s leaves both predicted critical paths unchanged.

The first browser attempt passed 137 tests and timed out in two. The separate
full-target rerun passed all 139, including both previously failing journeys.
No browser implementation or assertion was changed to obtain that pass. That
rerun overlapped some release compilation, so it is not an isolated host timing.
The initial repo-tooling run failed on Node's conflicting `NO_COLOR` and
`FORCE_COLOR` warning; unsetting the worker's `NO_COLOR` returned all 185 tests
to green. Judged lint ran with `LLMLINT_ONEHARNESS_BIN` unset against the installed
oneharness: the inherited value named an absent orchestrator wrapper. Neither
worker environment override changed repository enforcement.

The baseline test now compiles a real local dependency and this crate's
library-plus-binary shape, runs both executables, and breaks and repairs the
dependency. This replaces the internal Cargo-argument assertion with observed
reuse, source identity and recovery. It lives behind its own narrowly keyed
`onepipeline-ui-baseline-reuse:test` / `test-quick` edge, not in repo-tooling's
broad input set. The nextest partition moved this one journey into its own
profile; every existing assertion and the default test collection remain.
Linux `check` and the cross-platform `test-quick` selection reach that edge.
Actual Nx graphs select it for the provisioning script but not for Cargo.toml
(`/tmp/sweepcap/scoped-provisioning-graph.json` and `scoped-version-graph.json`).
Removing the shared build directory made
its dependency compile twice (`/tmp/sweepcap/real-baseline-dependency-reuse-mutation.log`).
Reverting the namespace correction installed the branch executable as the base
(`/tmp/sweepcap/real-reuse-original.log`). Restoring both returned the suite
to green, including the subsequent tier extraction: 184 repo-tooling tests and
ten CI-selection journeys in `/tmp/sweepcap/scoped-partition.log`, and the new
tier's real journey through both targets in `/tmp/sweepcap/scoped-reuse2.log`.
Real SDK-backed baseline and linked-report journeys also passed
(`/tmp/sweepcap/final-baseline-api.log`).
The corrected real baseline rebuilds measured 45.2–68.3 s, within the forecast's
120–180 s allowance. The earlier 20.1 s measurement is not used as proof of
correct cache isolation.
No hosted Windows execution is claimed; the next release-PR CI run validates
that platform's forecast.

### Temporary mirror setup for the real release run

CentOS vault returned HTTP 403 for yum metadata on this host. The manager
approved an untracked helper, `/tmp/sweepcap/mirror-forwarder/docker`, for this
run only. It executed `/usr/bin/docker` with every original argument intact
except inserting the following setup immediately before the existing
`yum install -y -q perl-IPC-Cmd perl-Time-Piece` in the manylinux shell command:

```sh
sed -i \
  -e 's|https://vault.centos.org/centos/\$releasever/|https://archive.kernel.org/centos-vault/7.9.2009/|g' \
  -e 's|https://vault.centos.org/centos/7/|https://archive.kernel.org/centos-vault/7.9.2009/|g' \
  /etc/yum.repos.d/*.repo
```

Both the base repositories and SCLo therefore fetched the same signed CentOS
packages through kernel.org. The helper forwarded both real Linux builds;
it synthesized no output or exit status. The repository stayed clean for
Cargo packaging, and no `--allow-dirty` flag or test assertion was changed.
The helper and its duplicate were removed after success. The committed
`scripts/build-linux-wheel.sh` remains identical to the merge base; another
dispatch owns the permanent fetch repair.

The first real Docker client's exact PATH was captured from its process
environment (the Nx invocation itself began with the helper directory):

```text
PATH=/home/nick/projects/ai-orchestrator/runs/Share-one-Codex-app-server-across-dispatches-and-budget-network-data-per-launch/scratch/739294-34/release-journey-rehearsal-xIYp1S/gh-bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/pool/1/worktree/.tools/release-venv/bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/pool/1/worktree/.tools/bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/pool/1/worktree/node_modules/.bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/pool/1/node_modules/.bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/pool/node_modules/.bin:/home/nick/.onevcs/workspaces/github.com-nickderobertis-onepipeline-ui-95f7516c419c/node_modules/.bin:/home/nick/.onevcs/workspaces/node_modules/.bin:/home/nick/.onevcs/node_modules/.bin:/home/nick/node_modules/.bin:/home/node_modules/.bin:/node_modules/.bin:/home/nick/.asdf/installs/nodejs/26.5.0/bin:/tmp/sweepcap/mirror-forwarder:/home/nick/.asdf/installs/nodejs/26.5.0/lib/node_modules/@openai/codex/node_modules/@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl/codex-path:/home/nick/.local/bin:/home/nick/.codex/tmp/arg0/codex-arg0AP4B4T:/home/nick/.asdf/installs/nodejs/26.5.0/lib/node_modules/@openai/codex/node_modules/@openai/codex-linux-x64/vendor/x86_64-unknown-linux-musl/codex-path:.venv/bin:/home/nick/projects/ai-orchestrator/.venv/bin:/home/nick/projects/ai-orchestrator/.venv/bin:/home/nick/.local/bin:/home/nick/.cargo/bin:/home/nick/.local/node/bin:/home/nick/.asdf/plugins/nodejs/shims:/home/nick/.asdf/installs/nodejs/26.5.0/bin:/home/nick/.asdf/shims:/home/nick/.asdf/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/snap/bin
```

The negative install journey additionally prepended `/home/nick/projects/ai-orchestrator/runs/Share-one-Codex-app-server-across-dispatches-and-budget-network-data-per-launch/scratch/739294-34/release-journey-rehearsal-xIYp1S/broken-venv`, as its
unchanged fixture specifies. The forwarding audit records two builds in
`/tmp/sweepcap/mirror-forwarder-used.log`. The successful full-target log is
`/tmp/sweepcap/release-forwarded.log`; the successful browser rerun is
`/tmp/sweepcap/browser-alone.log`. These are local verification records, not
claims that a complete local sweep or a hosted CI job was run successfully.

## The pool-maintenance measurement runs alone (2026-11-03)

`pool-maintenance:budgets-host` now declares `parallelism: false`, because its
prune pass deleted an rlib the release rehearsal's wheel build had already
judged fresh (job 125894529262, run 41581023931). Nx therefore starts it only
when no other task is running, which in the sweep puts it last. The sweep's Nx
run in that job took 22m14s, and this task already completed 67 s before the
run ended. So the time it can add is at most its own duration: 40.8 s for
`nx run pool-maintenance:budgets-host --skip-nx-cache` alone on an 8-core host
with a warm `target/debug`. Twice that for the hosted runner's four cores still
leaves the job well inside its 36-minute cap. The next release pull request's
Linux job validates this.

## The pool-maintenance measurement runs alone again (2026-12-01)

#623 gave the measurement a private target directory and dropped
`parallelism: false`; #746 then seeded that directory by copying `target/debug`.
In release #910's sweep (run 46650550802, job 142653245423) that copy ran while
another task compiled the `e2e` test binary into `target/debug`, met a codegen
unit rustc had already removed, and the budget reported an error. The copy
reads a tree no concurrent task may write, so `budgets-host` is
`parallelism: false` again (`tests/e2e/ci_jobs.rs` holds it). The cost is the
one the 2026-11-03 entry above measured: Nx starts it once nothing else runs,
which in the sweep puts it last, adding at most its own duration.

## The release PR's first attempt restored the previous lock's build (2026-11-12)

Four release-PR `test-linux` attempts were cancelled at the 36-minute cap
between 2026-11-11 and 11-12, each the first attempt after an engine bump. Read
with GET only from jobs 130533256712, 130551816996, 130707192842, 130730179700,
130896145886, 130910835240, 131048958385 and 131155232787 (Nx's static-output
groups are emitted at task completion), and from the `ci-cache.yml` runs for the
same pushes. Two causes stacked.

**The read-latency tail, removed by #746.** Before #746 the
`dag-ui-read-latency` tasks ran last in test-linux's pool. In the one complete
pre-#746 sweep (job 130730179700, 29 min of gate) they took 18:50→19:12, 22 of
the gate's 29 minutes: `compile-release-server`, then `test` (4.5 min),
`test-large` (1.3 min) and `test-journeys` (12 min). At every cancellation
`test-journeys` was the task still running, 2.5–10.5 minutes in; no task hung.
After #746 the release PRs' gates (jobs 131048958385 and 131155232787, the
broader tier with every project) took 18.3 and 18.4 minutes and the jobs 20.2
and 20.7.

**A cold Rust build, removed here.** release-plz updates the release PR seconds
after a push to `main`, and `ci-cache.yml`'s `warm-linux` for that push builds cold
after a lock move: 17–25 minutes. Every cancelled first attempt restored the
previous lock's key (`full match: false`) and every rerun the exact key:

| Push | Warm build saved | Release PR's test-linux started | Restore |
| --- | --- | --- | --- |
| eb8673a, 12:44:54 | 13:10:19 | 12:50:19 | partial; cancelled |
| ac26eb5, 17:54:45 | 18:19:29 | 17:59:53 | partial; cancelled |
| 17b9c42, 00:56:02 | 01:21:26 | 01:00:20 | partial; cancelled |

On the post-#746 tree the same cold restore still overran: job 131127140894 (an
engine bump's own pull request, which nothing can warm first) spent 13.5 minutes
in `dag-ui:build-api-server` alone and was cancelled at 36 minutes with the
release chain unfinished. The Nx remote cache was trusted and read on every
release-PR attempt (46–54 replayed tasks); it does not hold Cargo's build.

So release-plz now waits, before it updates the release PR, for that push's
`warm-linux` when the warm job is building cold, until 27 of release-plz's 30
minutes are gone (`.github/scripts/await-warm-build.mjs`). Cold is the warm job's
own decision: its step that drops an inexact restore runs, rather than reporting
`skipped`. The measured release-plz runs reached the update 4.3–4.8 minutes in, so
the longest measured warm build (25.4 minutes after the push) fits. An exact
restore returns as soon as that step is decided. The release PR's first attempt
therefore restores the exact build, as the two post-#746 release PRs above did,
and those finished in 20.2 and 20.7 minutes of the 36-minute cap.

## A cold build past the cap, raised for a time (2026-12-26)

A Rust toolchain move left no cache for `test-linux` to restore, and both attempts
of run 51905111191 (PR #985, head b0a1db7a) were cancelled at the 36-minute cap with
every finished task green. Read with GET only from the two jobs' logs; times are
minutes into the job, and Nx prints a task when it completes:

| Completed | Attempt 1 (160477305120) | Attempt 2 (160494457577) |
| --- | ---: | ---: |
| Gate step starts | 1.6 | 2.0 |
| `dag-ui:build-api-server` | 20.3 | 28.5 |
| Its release compile alone | 12.8 | 17.8 |
| `onepipeline-ui-release:rehearse` | 25.0 | 32.3 |
| `onepipeline-ui:ensure-baseline` | 26.5 | 33.8 |
| `onepipeline-ui-release:test` | 36.1 | unfinished |
| `dag-ui-e2e:test` | unfinished | unfinished |

The browser tier waits for the server build and took 16.7 minutes for 535 journeys
in its last completed run (job 151191057528); it now has 571. Allowing it 18 to 21
minutes puts the finish at 39–42 minutes on attempt 1's pace and 47–51 on attempt
2's. The cap was therefore 60 for a time, and only for this job. It is 36 again: the
server build was waiting on a lock rather than compiling, and
[linux-cold-cache-timing.md](linux-cold-cache-timing.md) records what held it and what
changed.
