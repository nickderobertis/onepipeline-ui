# Linux job on a cold Rust cache

Measured 2026-10-20 for `test-linux` runs cancelled at their 36-minute cap
(PR #395's job 118653295422, main's 118494578589, release-plz's 118477876803 and
118477186037). No CI run was triggered, rerun or cancelled to produce these
measurements; the CI logs below were read with GET only and served as guidance.

## What made the slow jobs slow

Each slow job's two `Swatinem/rust-cache` restores reported `No cache found`;
each fast job restored 1.2–1.5 GB. A cold `target` makes the job compile four
whole dependency graphs (debug, coverage-instrumented, `cargo doc`'s, and the
manylinux release build), each with OpenSSL from source, which a warm run reads
back. Why the caches miss is recorded as a follow-up, not changed here: rust-cache
hashes every installed toolchain, including the runner image's unused stable,
and two image versions were live (1.99.0 and 1.99.1); and the repository's
caches total 10.9 GB, over the 10 GB limit, so main's Linux caches are evicted.

A cold job will therefore keep happening, so what this change removes is what a
cold job spent beyond its compiles. A cold `just ci-test-linux`, traced by
sampling its process tree, showed these on the job's longest chains:

1. **Journeys queued behind the rehearsal.** `onepipeline-ui-release:rehearse`
   ran `publication.test.mjs`, which reads none of the rehearsal's files, after
   `journeys.test.mjs`, and inside that file the recipe's refusals of broken
   staged files and the registry journeys ran one after another behind the
   manylinux build; `release:test` ran six more independent files after it all.
2. **The baseline held `target`'s build lock through the debug graph.**
   `ensure-baseline` builds with `build.build-dir = "target"`, which cargo locks
   for the whole build. Cold, that build compiled the debug graph for 11.7
   minutes while `build-api-server`, `doc` and `install-smoke` waited in Nx
   slots.
3. **The browser tier started last.** Nx starts the ready task with the most
   dependents first, then the one whose project most projects depend on;
   `dag-ui-e2e:test` scores nothing on either, so it waited behind every crate
   task for a slot: 5.5 minutes after its server was built.
4. **`ui::a_build_without_the_bundle…` compiled the debug graph a second time,**
   into `target/no-bundle`, a target directory of its own: 7.8 minutes of the
   e2e tier against 0.9 once it shares `target`.

Main's job 118705585520 (run 39445326668) failed rather than overran, on
another cold cache: its step ended at 15:35:55 with `Failed tasks:
dag-ui-e2e:test`, the journey "falls back to the empty state once no run is
left" not seeing the empty state within its 15 s. Its `ENOENT … opendir
target/wheel-smoke/venv/…/colorama/tests/{target,trybuild}` annotations come
two seconds later from rust-cache's post-job "Cleaning … target" pass, which then
saved the cache; successful jobs (118466628123) carry the same annotations, so
they fail nothing. That journey's 15 s wait is recorded as a follow-up.

## What changed

- `tests/release/project.json`: `rehearse` runs the manylinux build and its own
  checks (`journeys.test.mjs`) and declares the staged tree as its output.
  `test-staged` then runs `rehearsal-failures.test.mjs` and
  `registries.test.mjs` at once, both reading that tree and writing only trees of
  their own (the files they share are named once in `rehearsal.mjs`).
  `test-standalone` runs `doubles`, `plan`, `release-plz`, `probe`, `staging`
  and then `publication.test.mjs` beside the rehearsal.
  `test` runs `check.test.mjs` and `npm-upload.test.mjs`, whose waits are timed
  against their budget, and `tools.test.mjs`, which rebuilds the shared venv, after all of them: run
  beside the rehearsal, `check.test.mjs` failed its `>= 14 s` assertion at
  10.5 s. `scripts/release.mjs` names the SBOM's scratch file after its `--out`
  (`sbomScratch`), because two publish builds now run at once.
- `project.json`: `ensure-baseline` depends on `dag-ui:build-api-server`, so the
  server compiles the graph and the baseline then its own crate (0.5–1.0 min).
- `apps/dag-ui-e2e/project.json`: `test-isolation` follows `test`, which gives
  the browser tier a dependent and so a slot as soon as its server is built (it has others now, and `test-isolation` waits on it no longer).
- `tests/e2e/ui.rs`: the packaged build uses `target` as its `build.build-dir`,
  salts its own crate's units with a native `RUSTC_WORKSPACE_WRAPPER` as
  `scripts/ensure-baseline-api.sh` does, and drops the variables cargo sets for
  the test binary (`ring` reruns its build script on `CARGO_MANIFEST_DIR` and
  `OUT_DIR`, which otherwise made it and the server rebuild each other's units).

No assertion was removed. The SBOM assertion now also checks the scratch file
this build wrote; the journeys that moved run unchanged in their new files.

A higher CPU weight for the manylinux container (`--cpu-shares 4096`) was tried
and reverted. It shortened the job by 0–2 minutes, but it runs the container
from the job's first minute at three times a service's weight, beside
`dag-ui:test`: that tier's 5 s and 60 s test timeouts failed in 3 of the 4
weighted cold runs, all three made on 10-20 between runs #2 and #4 below, and in
none of the 7 runs below, which ran at the default weight. The tree no longer
depends on how a runner divides CPU between the job and its containers. The
weighted runs, each on CPUs 0-3 beside the same commit at the default weight
(load was not sampled during the three later ones; the default-weight runs
interleaved with them saw 4.8–18.9):

| When | Commit | Weighted | Default weight | Outcome of the weighted run |
| --- | --- | ---: | ---: | --- |
| 10-20 morning, load 3.7-6.6 | an earlier form of the change (row 1) | 20m15s | 22m21s | passed but for row 1's EXDEV case |
| 10-20 evening | a6c5efe | 21m21s | 23m23s | `dag-ui:test` timed out at 5 s |
| 10-20 evening | 24087db | 23m11s | 23m12s | `dag-ui:test` timed out at 5 s |
| 10-20 night | b8782a8 | 21m29s | 23m59s | `dag-ui:test` timed out at 5 s and 60 s; `release:test` and `test-standalone` did not run, so the duration is short of a full run |

## Measurement

`just measure-cold-linux` (`scripts/measure-cold-linux.sh`) clones one commit
into `/tmp`, applies a fixture change on top, provisions it untimed, removes
`target`, `.nx` and the baseline server, and runs `just ci-test-linux` pinned to
`--cpus` with Docker pinned to the same CPUs and every compiler cache off. The
journeys' scratch directory sits beside the clone, on the same filesystem. The
fixture is PR #395's change, which selects that job's 20 tasks (22 on the
finished tree, with `test-staged` and `test-standalone`):

```sh
git fetch origin pull/395/head:refs/remotes/origin/pr-395
just measure-cold-linux --commit 1c71ecd --fixture 1c71ecd...origin/pr-395 \
  --label before --cpus 0-3 --workdir /tmp/onepipeline-ui-cold
just measure-cold-linux --commit HEAD --fixture 1c71ecd...origin/pr-395 \
  --label final --cpus 0-3 --workdir /tmp/onepipeline-ui-cold
```

The host is shared with other work, which moved the before tree alone between
27m14s and 38m00s, so each ratio below compares a before-tree run with a
finished-tree run made under conditions as close as the host allowed. Host load
is the 1-minute load average on the host's 8 CPUs (start and end of each run,
or its mean over the run where it was sampled); the job's own work is part of it.

| # | When, layout | Before (1c71ecd) | Finished tree | Ratio |
| --- | --- | ---: | ---: | ---: |
| 1 | 10-20 morning, within the hour, CPUs 0-3, load 3.7-6.6 | 28m51s ⁷ | 22m21s ¹ ⁷ | 0.775 |
| 2 | 10-20 evening, back to back, CPUs 0-3, load 4.8-13.7 | 30m46s | 23m23s ² | 0.760 |
| 3 | 10-20 evening, 1.5 h after #2's before run, CPUs 0-3, load 6-17 | 30m46s | 23m12s ² | 0.754 |
| 4 | 10-20 night, back to back, CPUs 0-3, load 6.3-18.9 | 35m04s | 23m59s ³ | 0.684 |
| 5 | 10-20 night, back to back, finished first, CPUs 0-3, mean load 21.4 finished, 24.6 before | 38m00s | 26m19s ⁴ | 0.693 |
| 6 | 10-21, back to back, CPUs 0-3, mean load 16.0 before, 20.5 finished | 27m14s | 22m42s ⁵ | 0.834 |
| 7 | 10-21, at the same time, before on CPUs 0-3 and finished on 4-7, load 8-24 | 34m56s ⁶ | 30m56s ⁵ | 0.886 |

¹ An earlier form of the change: the rehearsal split and the baseline and
`ui.rs` fixes, without `test-staged` or the browser tier's ordering.
² Earlier commits of this branch (a6c5efe, 24087db), with their CPU weight
removed at `docker run` by an earlier revision of the measurement.
³ b8782a8 with its CPU weight removed the same way, which is e7d2622's tree.
⁴ e7d2622, the weight's revert. ⁵ 9fa9b23, the finished tree but for the lock
bump, a formatting fix and the measurement's own hardening.
⁶ A Playwright journey timed out in this run, as in main's job 118705585520;
Nx ran every other task, so its duration stands.
⁷ Made with the ad-hoc harness this script was written from, under the same
conditions; in both runs `tools.test.mjs`'s copy-from-PATH case failed with
EXDEV, its scratch directory being on another filesystem than the clone, which
the script's scratch placement fixed.

Every other test passed in every run listed. Left out: the weighted runs,
listed above, whose variant the tree no longer carries; a run on 10-20 that
stopped when `check.test.mjs` failed beside the rehearsal, which is why it runs
after it; and the second simultaneous pair (10-21, before on CPUs 0-3 and
finished on 4-7, right after #7, load not sampled), neither of which ran every
task: the finished-tree run (9fa9b23, 29m13s) stopped on the registry double's
port race (fixed in 93a5e97) with a Playwright timeout beside it, and the
before-tree run (33m53s, its `dag-ui-e2e:test-isolation` failing on a port
already in use) had its `release:test` stopped 44 s in when measuring ended.

## Estimate under the finished tree, cold

The median of the seven ratios is 0.760, and the worst is 0.886 (#7, where two
cold jobs and the host's other work saturated all 8 CPUs). A hosted cold job is a
hosted before-tree job scaled by the ratio, plus the 1.4-1.8 minutes before Nx
and the 0.3-0.5 after it. PR #395's cold job ran the fixture's 20 tasks for 34.7
minutes of Nx; the longest hosted cold job, 118494578589 (main, 29 tasks), was
cancelled with its rehearsal done 35.0 minutes in and `release:test`'s ~2.1
minutes still to run, about 37.1.

| Ratio | PR #395's job (34.7) | Longest job (37.1) |
| --- | ---: | ---: |
| median, 0.760 | **28.7 min**, 20% under the cap | 30.5 min, 15% under |
| worst, 0.886 | 33.1 min, 8% under | 35.2 min, 2% under |

The estimate is the median's 28.7 minutes for the job this change was made for,
at least 15% under the 36-minute cap; the worst measured case, 35.2 minutes,
stays under it. The cap is unchanged. A hosted cold job over 30.5 minutes is
outside every median figure above.

## Later: the tail behind the timed journey (2026-11-08)

On the action-items branch, test-linux was cancelled at its cap four times on
fab12a3d (run 42458563223) and again on c5797b8c (run 42473859179, job
128710690806) with every finished task green. Nx's own record of the last
passing run (42451639631, `nx-cache-entries-test-linux`'s `executions.json`)
gives each task's start and end. The job ends on `dag-ui-read-latency:test`,
which has `parallelism: false` and so starts only once every other task is done.
The last of those was `github-workflows-nx-cache:test`. It reads the whole
workspace, so it runs on every pull request, for about 950 s. Having no dependent,
it started 635 s into that run and about 800 s into the cancelled one. Two
changes, held to Nx 23.1.3's own `TasksSchedule` driven over the branch's task
graph with that run's task durations:

- `.github/tests/nx-cache/project.json`: a no-op `prioritize` follows `test`,
  test-linux's affected targets (`scripts/ci-job.sh`) and the project's `check`
  name it, so the suite has a dependent and a slot with the tiers
  (it starts at 302 s rather than 692 s). On its own that moves the end only
  41 s: with `dag-ui-e2e:test` uncached, the browser tier then ends last.
- `apps/dag-ui-e2e`: each action-items world is built once per run and copied
  for later journeys (`fixtures/human-items-world.mjs`). That spec's 54 world
  starts took 177 s and now take 60 s on this host.

With the edge in place and the browser tier 112–212 s shorter, the modelled end
moves from 1899 s to 1746–1714 s. The same model puts the passing run's end at
1820 s; it actually ended at 1843 s.

`dag-ui-read-latency:compile-release-server` builds through `just wheel-linux`
for the same reason. A host `cargo build --release` beside `wheel-smoke` and
the rehearsal compiled a second release dependency graph that no warm cache
held: 1420–1450 s on every recent branch, test-linux's longest task.

Run 42508499783 (a1d8ba2) was cancelled at the cap with the browser tier still
running. Three tasks in a row have no slack around them: `dag-ui:build-api-server`
(8.4 minutes into Nx there), `dag-ui-e2e:test` (24.3 minutes on one worker, run
42458563223 attempt 3) and `dag-ui-read-latency:test` (255 s, alone). With the
3.3 minutes before Nx that is about 40 minutes whatever else is reordered.
`dag-ui-e2e:test` now runs two single-worker lanes: the journeys against the shared
server in one, and `dag-ui-human-items` and `dag-ui-update-settings`, whose every
journey starts its own server, in the other. Those two were 695 of the tier's
1851 s of journey time, so the tier's wall time falls by up to that share, about
9 minutes on the runner; the same 284 journeys run.

The conversation-focus journeys (52, one server for the file) first joined the
own-servers lane, and PR #876's test-linux was then killed at the step's limit in
three attempts with the browser tier unfinished. Locally, on a shared host at load
45, the tier took 17.9 minutes: shared-server 775 s of journeys, own-servers
1050 s, of which conversation-focus was 391 s. They are a third lane now, so the
own-servers lane is back to its 660 s and the tier ends on the shared-server lane.

Run 42515808360 (080242f, job 128838449483) had both lanes and was still cancelled
at the cap, with `dag-ui-e2e:test`, `:test-isolation`, `dag-ui-read-latency:test`
and `:budgets` and `onepipeline-ui-release:test` unfinished and every finished task
green. `dag-ui:build-api-server` ended 12.7 minutes into Nx, against 260 s on the
last passing run (fda7038), which predates this branch's move of the linked
`onepipeline` and replayed the browser tier. A pin move misses main's warm Rust
cache for that crate in every target directory the job compiles, and a change to
the app runs the browser tier.

That was then profiled with `cargo build --timings` at four jobs, cold, on a loaded
shared host, so the durations are a profile and not a comparison:

| Build | `onepipeline` | this crate's library | binary | Serial total |
| --- | --- | --- | --- | --- |
| debug (`build-api-server`) | 81 s | 13 s | 4 s | about 100 s |
| release (the wheel) | 473 s | 97 s | 240 s | about 810 s |

The release rows are serial because `codegen-units = 1` and thin LTO keep each on
one rustc. The debug figure is far under the 12.7 minutes `build-api-server` took
to finish, so the build's own compile does not explain that time. A cancelled run
records no task start times, so the time it waited for a slot is not measured.

The release build is not compiled three times. `compile-release-server`,
`wheel-smoke` and `rehearse` share `target/wheel-x86_64-unknown-linux-gnu` behind
the lock in `scripts/build-linux-wheel.sh`, and in that run two of the three report
cargo finishing in about a second. So two of the job's six Nx slots slept on the
lock for the compile. `wheel-smoke` and `rehearse` now depend on
`compile-release-server`, so they start once it is done and the slots go to tasks
that can run; the same three commands run. A list-scheduling model of six slots,
with durations from the fda7038 and 080242f runs and no account of CPU limits,
moves the job's end from about 2425 s to 1900 s into Nx. CI has not measured it.
Sharing `target`'s build directory with `build-api-server` was not done: it would
save about 100 s of compile and queue that build behind the tiers' compiles there.

Run 42534302010 (5c036bb, job 128895188222) was cancelled at the cap with only
`dag-ui-read-latency:test` and `:budgets` left, 92 s after `github-workflows-nx-cache:test`
ended. That suite took 1862 s of Nx there, run one test at a time. Two of its tests held
776 s of it:

| Test | Where the time went | CI | This host, before | This host, after |
| --- | --- | ---: | ---: | ---: |
| `cache-use under onebudgetspec…` | The pinned sidecar's and promotion CLI's backoff on the double's HTTP 500: 94 s and 61 s, sleeping | 412 s | 240–255 s | 90 s |
| `each declared file input rule…` | Starting Node and Nx afresh for each of 146 probes | 364 s | 278 s | 82–104 s |

The double now answers a store fault with 501, which the pinned client does not retry and
which ends in the same failed store call. The probes share one process, whose hashes are
held to an isolated read of `nx.json` and `README.md` and to the restored tree. Run alone
on this host the whole suite went from 767 s to 482 s, the later run at the higher load
(21 against about 10); the host is shared, so these durations are a profile and not a
comparison.

That removes the suite from the end of the job. CI has not measured it. The browser chain
ended 31 s before the suite did, and `dag-ui-read-latency:test` then runs alone for about
255 s, so the chain headed by `dag-ui:build-api-server` may still run past the cap. That
task finished 12.9 minutes into Nx there, against about 100 s of compile alone. A cancelled
run records no task start times, so when it started and what it waited on are not known.
CPU contention is an unverified hypothesis: Nx's ordering should start it soon after
`dag-ui:build`, and no shared build lock was found, but neither was observed in that run.
`NODE_COMPILE_CACHE` was tried on the suite's slowest
nested-Nx test, and it did not move (64–66 s against 62–65 s).

## The browser tier's shared-server lane (run 46612177402)

Run 46612177402 (d7f2cde, job 142519959802) was cancelled at the cap. Its gate step
ran from 09:02:03 to 09:36:28, and `dag-ui-e2e:test` was the one task still running.
The branch moved the linked engine (`onepipeline` 0.122.0 to 0.123.1, with
`oneharness-core`, `onejudge` and `oneagentgraph`), so the Rust cache restored
`main`'s build inexactly (`full match: false`). It also changed the app, so the four
vitest suites ran rather than replayed. These completion times come from the job's
own log. Nx's static output gives none for starts.

| Task | This run | Run 46431157073 (the 0.122 move, 29.6 min) | Warm runs |
| --- | ---: | ---: | ---: |
| `onepipeline-ui:test` done, into Nx | 13.5 min | 13.0 min | 1.6–6 min |
| Release build (`compile-release-server`) | 9 m 14 s | 8 m 09 s | 4–7 min |
| `onepipeline-ui-release:test-staged` | 1078 s | 726 s | 175–270 s |
| `onepipeline-ui-repo-tooling:test` journeys | 447 s | 290 s | 339–525 s |
| `onepipeline-ui-e2e:test` journeys | 490 s | 329 s | 358–359 s |
| `dag-ui-e2e:test` | over 31.5 min, unfinished | 22.4 min | 16.9–23.4 min |

Nx's scheduler (`tasks-schedule.js`: most direct dependents first) puts
`dag-ui-e2e:test` (two dependents) ahead of every ready task but the release chain.
The completion order fits it starting when `dag-ui:build-api-server` ended, at
09:04:56. So it started on time and ran slowly. It shared the four cores with the
cold compile for its first ten minutes and with the rest of the pool after. Run
46533225009 shows the same pool on a warm cache, with the app changed, at 32.8
minutes for the tier and 35.5 for the job.

The tier ends on its longest lane, and that is the shared-server lane. In every
recent CI log the last fixture servers to start belong to it (`target-space`,
`port-held`, `port-kept`, `restamped-world`), after the own-servers lane's last
file. Each of the 17 specs from `dag-ui-header` to `dag-ui-preserve` in
`playwright.config.ts`'s `OWN_SERVERS_SECOND` reads only servers it starts itself,
so those specs now run in the third lane beside conversation-focus. The same 488
journeys run. Both runs below are the whole tier, back to back on this shared host.
They are a profile, not a CI measurement:

| Lane | Before: journeys | After: journeys |
| --- | ---: | ---: |
| shared-server | 702 s | 502 s |
| own-servers | 558 s | 584 s |
| conversation-focus, then own-servers-second | 245 s | 492 s |
| The tier, wall | 728 s | 595 s |

The release chain is the job's other long one. In this run it is projected to end
about when the cap did: `test-staged` ended at 09:34:12, and `onepipeline-ui-release:test`
takes 123–148 s after it. This change leaves the chain as it is, so the next run on
this branch measures both chains.

## Builds queued on one another (run 52018761456, 2026-12-26)

PR #985's run 52018761456 (job 160837901785) had no Rust cache to restore and passed
in 45m52s under a cap raised for it, so for once a cold job left Nx's own record of
every start and end (`nx-cache-entries-test-linux`'s `executions.json`). Minutes are
into Nx, which ran for 43m28s:

| Task | Start | End | What it did in that time |
| --- | ---: | ---: | --- |
| `onepipeline-ui:test` | 1.5 | 24.4 | 5.4 s of tests; the rest its instrumented compile |
| `dag-ui:build-api-server` | 1.2 | 24.6 | ended 13 s after the compile above |
| `dag-ui-read-latency:compile-release-server` | 1.3 | 24.6 | the release compile was 15.0 of these minutes |
| `onepipeline-ui-release:rehearse` | 24.6 | 30.3 | waited for the task above |
| `onepipeline-ui-release:test-staged`, then `:test` | 30.3 | 44.0 | followed the rehearsal |
| `dag-ui-e2e:test` | 24.6 | 44.2 | waited for `build-api-server` |

Cargo locks a build directory for a whole build, and the server and every tier that
compiles the crate's tests share `target`. Both of the job's long chains stood behind
that lock:

1. The debug server, a build of a few minutes, queued behind the instrumented tiers'
   compile, and the browser tier queued behind the server.
2. `compile-release-server` built the release wheel and then, in the same target, the
   debug `budget-corpus` example on the contended lock. The rehearsal reads the wheel
   and not that program, and waited for both.
3. On the release pull request `test-linux` also ran the formatting, lints, type checks
   and docs over every project. `lint` runs the same 32 tasks there (release run job
   153189465406 lists them), so the check-mode graph was compiled in both jobs.

What changed:

- Every Linux tier that compiles the crate's tests depends on `dag-ui:build-api-server`,
  so the server takes the lock first and the tiers after it. `github-workflows-nx-cache:test`
  has no such edge: it calls cargo in one of its last files only.
- `compile-release-server` is the wheel alone. `dag-ui-read-latency:stage-corpus-writer`
  copies the `budget-corpus` that `build-api-server` already compiled beside it, for the
  `budgets` job.
- `lint` takes `scripts/ci-tier.sh`'s answer as `test-linux` does, and the broader tier is
  split between them with no task in both but the two builds each needs.
- The check of the manylinux images' yum files, which reads no build, left the rehearsal
  for a target of its own, `onepipeline-ui-release:compare-images`.
- `test-staged` ran three files and was as long as its longest, `registries.test.mjs` at
  592 s. The same journeys are six files now, four at once.

`tests/e2e/ci_jobs.rs` holds the order and the split to the Nx graph.

## A cold run back under 36 minutes (2026-12-28)

Every run below is `test-linux` on GitHub Actions over the release pull request's
whole selection, from a throwaway pull request that restored no Rust build and turned
the remote Nx cache off. Times are the job's own, runner setup included.

| Run | Tree | Runner CPU | Job | Nx |
| --- | --- | --- | ---: | ---: |
| [52120270346](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52120270346/job/161163275657) | base, 9bcda24f | not recorded | 51m33s | 49m02s, 0 of 101 replayed |
| [52176097902](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52176097902/job/161342374050) | 635a71ce | Xeon 6975P-C | 36m02s | 33m52s, 0 of 58 replayed |
| [52181238154](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52181238154/job/161361496731) | 635a71ce | EPYC 9V74 | 40m19s | |
| [52187287491](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52187287491/job/161378526609) | fc84b294 | not recorded | **34m00s** | 32m15s, 0 of 61 replayed |
| [52198029984](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52198029984/job/161413535240) | 04db6cea | 1.53 times slower than 52187287491 | cancelled at 36m | |
| [52202940211](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52202940211/job/161428720061) | e3a674b6 | 1.50 times slower | cancelled at 36m | |
| [52207510510](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52207510510/job/161443342404) | 5dfe8bd4 | 0.96 | cancelled at 36m on a hung `npm pack` | |
| [52214572174](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52214572174/job/161466053551) | f764c9eb | 0.91 | **33m45s** | 31m57s, 0 of 61 replayed |
| [52238530945](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52238530945/job/161542420280) | 7b58cc31, with #993 merged | 1.05 | cancelled at 36m | |
| [52251384263](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52251384263/job/161583231188) | 54648c86 | 1.00 | cancelled at 36m, every task ended, one journey red | 34m42s |
| [52261273847](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52261273847/job/161615465394) | a9a77115 | 1.01 | **33m38s** | 32m21s, 0 of 64 replayed |
| [52269478944](https://github.com/nickderobertis/onepipeline-ui/actions/runs/52269478944/job/161642600419) | 33db69e8 | 1.87 | cancelled at 36m | |
#993 added llmlint's history writers and its journeys, which put the cold job back over
its cap; the section after this list says what took it under again. The two at 635a71ce had a CPU sampler and a 60-minute cap, and
failed only the two tasks that refuse that cap. The base run ended with three tasks failed
(`ensure-baseline`, whose checkout Playwright had made shallow, `github-workflows:test`
and one browser journey of 571), so it is, if anything, short of a whole one. A speed is
the median ratio, over the 150 to 220 node tests both logs time, to 52187287491's.

**The runner decides whether a cold job fits.** The job is CPU-bound: about 7,660
CPU-seconds on four cores at 635a71ce. GitHub hands out several CPU types, and three of the
last nine cold runs drew one about half as slow again, a Xeon 8573C where it was
recorded. A cold job still does not fit 36 minutes there: at the cap those runs had the
crate's tiers and the browser tier still to finish. Only less work helps, and what is left
is mostly the engine family's compiles and 571 journeys of about 1.8 CPU-seconds each.

Minutes into Nx, start to end, for the tasks that carried the difference:

| Task | Base | 52187287491 | 52214572174 |
| --- | ---: | ---: | ---: |
| `dag-ui:build-api-server` | 1.0–25.9 | 0.8–17.8 | 0.7–12.9 |
| `dag-ui-read-latency:compile-release-server` | 1.0–25.2 | 1.0–17.0 | 0.9–17.2 |
| `dag-ui-e2e:test` | 25.9–48.0 | 17.8–31.4 | 12.9–31.2 |
| `onepipeline-ui-release:rehearse` | 25.2–29.7 | 17.0–17.9 | 17.2–19.9 |
| `onepipeline-ui-release:test-staged` | 29.7–46.0 | 17.9–26.3 | 19.9–28.1 |
| `onepipeline-ui:doc` and `:lint` | 27.7–38.9 | in `lint` | in `lint` |
| `onepipeline-ui-e2e:test` | 24.9–33.7 | 23.6–30.1 | 25.2–30.5 |
| `dag-ui-build-cache:test` | 34.8–39.6 | 27.2–28.9 | 28.0–29.5 |
| `onepipeline-ui-ci-jobs:test` | 40.0–44.8 | 28.1–30.1 | 29.2–30.8 |

What changed, beside the section above. Figures marked local compare one change on a
shared host; they are not measurements of the job.

- **The two compile chains share the cores.** The wheel compiles in a container, whose
  CPU weight is set against the runner's one cgroup. At three times that weight the
  server's compile got one core for 20 minutes, and on a warm cache a page's read took
  10.3 s rather than 0.3. At an even weight both chains finished within a minute of each
  other (`scripts/ci-job.sh`); the later cuts end the server's four minutes sooner. The documented install runs at the tiers' priority, since
  at a lower one it held the lock they wait on.
- **The browser tier's lanes.** Only `dag-ui.spec.ts` changes what the shared server
  serves, so it has a second server, and readers and own-server specs run beside it: 594 s
  to 443 s of wall for the same 571 journeys (local). This replaces the lanes described in
  the sections above.
- **The release journeys** copy the rehearsal's packages instead of compressing them
  again: 697 to 420 CPU-seconds (local). A failing `test-install` is handed the
  rehearsal's wheel rather than a third container's.
- **`onepipeline-ui-release:test`** overlaps the availability check's waits, which are most
  of what it does.
- **The cache suite** asks Nx once where it asked per probe or project, and its hash reader
  stops at the first matching file: 490 to 432 CPU-seconds for the latter (local). It runs
  at nice 5; at 10 a journey gave up on a sidecar the compiles had kept from starting.
- **`ci-jobs`** runs one frontend test in its scratch copy rather than the whole suite.
  Copies asked only for a selection drop the cache's runtime inputs, which cannot change
  one, and Nx loads its plugins in its own process: 1.74 to 0.63 CPU-seconds a graph (local).
- **`dag-ui:test`** shares one module graph per worker. Importing the app again for each
  of 34 files was half its CPU.
- **`onebudgetspec-core`** compiles unoptimized in dev builds; it was on the server's
  chain twice at `opt-level = 3`.
- **The crate's end-to-end tier** keeps one fixture writer per test process rather than
  starting node per append: 235 to 162 CPU-seconds (local). It landed after 52187287491.
- **The tests link the crates the server compiled.** Cargo unifies features over what it
  builds together. `assert_cmd` (`bstr`), `auditable-info` (`semver`, `miniz_oxide`) and
  `oneharness-core`'s `sdk-schema` had it compile the engine, both `onevcs` copies and the
  plan store again for the tests: 283 CPU-seconds after the server's own 936 (local, cold),
  on the chain the browser tier waits for. Only the budget generator's feature differs now,
  and `tests/packaging.rs` holds that. It landed after 52187287491.
- **jemalloc is not compiled.** `onebudgetspec-ui` depends on it for its own binary, and
  this repository links only its library: about 115 CPU-seconds in the debug graph and as
  much in the wheel (local). `scripts/ci-compile-env.sh` hands its build script an empty
  archive until a release of that library leaves it out. It landed after 52187287491.
- **The uninstrumented tiers build the two test binaries they run.** A bare nextest run
  also linked the crate's own tests, the contract and plan suites and the example: about
  50 CPU-seconds (local).
- **A hung `npm pack` no longer holds the job.** Reading a tarball, `npm pack` can print
  its whole answer and deadlock in Node's own exit: 12 of 2,701 runs, and 39 of 2,500 on a
  busier host (local; `npm view` and packing a directory never did, in 2,500 and 1,500).
  It ran two cold jobs into their cap. `scripts/publish-npm.sh` ends one after a minute and
  asks again.

### After #993 (2026-12-28)

Process accounting over one cold run (52261281290, a diagnostic copy of 52261273847) put
7,391 CPU-seconds on the job: 2,453 in the wheel's container, about 1,530 in the browser
tier, 636 in the debug server's compile, 382 in `test-staged`, 352 in the cache suite, 309
in llmlint's writers, 268 in the baseline server. Of the baseline's, about 200 go once this
branch is the base: it compiles the engine again only because the base commit's manifest
turns on other features of it.

- **Dependencies carry no debug assertions in dev builds, and the crates every read runs
  through are optimized** (`.cargo/config.toml`). The shared-server journeys' server took 43
  CPU-seconds rather than 63, and its cold build 777 rather than 836 (local).
- **llmlint's writers** are built in debug, share one build directory, and start after the
  server's compile. At `nice -n 10` beside it they never got a core and held a task slot
  past the cap. `cargo install --git` reads no `.cargo/config.toml` of the directory it runs
  in, so they had also been built with full debug info: 414 CPU-seconds against 340, and
  547 MB handed to the `budgets` job against 24 MB (local). Two release builds took 1,141.
- **Nothing is left to run alone but the timed pass.** `pool-maintenance:budgets-host` and
  `dag-ui-e2e:test-isolation` were the job's last 1.4 minutes, one after the other. The
  first's builds are `prepare-budgets-host`, which copies `target/debug` under cargo's own
  lock on it, and the second no longer waits for the tier.
- **The bootstrap step** leaves the pruner's compile and the browser's download to the gate,
  which overlaps them: 40 s of serial work to 13 s. The pruner's dependencies are
  unoptimized, 42 CPU-seconds against 111 (local).

Tried on the wheel and left out, each a cold build against the same tree's (local):
`opt-level = 2` 4% less CPU, `opt-level = 1` for forty crates no read runs through 5%,
`lto = "off"` 14% with reads 15 to 20% dearer, and size-optimized dependencies 17% with a
run's read about 40% dearer. Nearly half of that build is one thin-LTO pass over the binary.

A slow runner also failed three journeys on this change's own run 52269468601, each a race
the load exposed: a run directory deleted while the server wrote back into it, a key pressed
on the first screen as the app replaced it, and `check-deadline.test.mjs` judging a wait by
subtracting two timings. The last now reads the waits `retry-install.sh` reports, so it runs
beside the other waiting journeys rather than after them, 20 s of `onepipeline-ui-release:test`.
