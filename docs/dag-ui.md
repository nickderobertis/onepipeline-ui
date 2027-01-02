# DAG Observatory web UI

`apps/dag-ui` is the live and historical view of orchestrated DAG execution, and
the place a manager supervises one from once its plan has started. It visualizes
the run's graph with React Flow, using the exact coordinates from
`@onepipeline-ui/dag-layout`, and builds its surface out of the published
`@oneharness/ui` components. Every payload it reads and every verb it calls is
validated by `@onepipeline-ui/dag-model` through `@onepipeline-ui/telemetry-client`;
the app declares no schema, event name, or API path of its own.

**What this app does not do.** It is not only a read — it supervises runs, and it
can shut them down — but launching a plan and authoring one are outside this app,
as they are outside the API it reads: `start`, `plan check` and the planning
conversation are what make a run, and the browser is what a run is reached with
afterwards. A planner's conversation is read here and never continued here. What
the browser *can* do is everything the CLI does once a plan is running — the
[supervising surface](#supervising-a-run) below — each verb wired to its one
route under `/api/v2` and no other.

## Design system

`@oneharness/ui` is the app's design system, not just its transcript renderer.
The view switcher is its `Tabs`; panels, metric tiles and transcript cards are its
`Card`; the navigation, item detail and overall view scroll inside
its `ScrollArea`; the node's task and context are its `Accordion`; the telemetry banner is its
`Alert`; the loading view is its `Skeleton`; and every secondary action is its
`Button`, with `Badge`, `Separator`, `Tooltip` and the `cn` helper where they fit.
`ConversationView` is not adopted: the component is a whole page for continuing one
*harness session* with a free-text follow-up (its form is labelled "Continue this
session", and the `Conversation` it renders is a harness session with `harnesses`, a
`project` and `user`/`assistant` turns), and this app continues no session. The
planner's own conversations are shown under `ConversationTimeline` and `TurnCard`.

Status is the one place the package's components are not used unchanged.
`StatusBadge` is the right component for a conversation, whose state really is one
of the four it knows, and the opened session's header uses it. A run or a node is
not: the
ledger settles a node as `done` and a run as `complete`, holds a human action at
`waiting`, and abandons work as `cancelled`. `StatusBadge` gives an unrecognized
state no tone, so passing these through would leave a finished run and an
abandoned one looking alike, and relabelling them to fit its vocabulary would
replace the word the ledger recorded. `src/features/runs/StateBadge.tsx` keeps
both, mapping the orchestrator's own states onto the package's `Badge` and its
semantic utilities: settled work (`done` for a node, `complete` for a run) reads
`success`, lost work (`failed`, `cancelled`) reads `destructive`, and `running`
reads `info`. Every other state it can report — `pending`, `waiting`, `stopped`,
`parked`, `blocked`, `unknown` — stays neutral on purpose, because work with no
outcome yet has none to report. `e2e/dag-ui.spec.ts` asserts each of those tones
against the token it claims, on the node view, the run list, and the graph
canvas, whose node surfaces carry the same meanings.

One palette governs the whole surface. `src/styles.css` imports the package
stylesheet **through this app's Tailwind build** rather than injecting it as raw
text, which is what makes the package's tokens, its `dark` variant, its `@theme`
and its `@layer` rules real here — a raw `<style>` element would deliver the token
values and silently drop every `@apply` rule and every utility its components are
written in. The import carries `source(none)` because the package bakes
`source(…)` modifiers into its own `@import "tailwindcss"` that name directories
existing only in its source tree; the `@source` lines beside it name the trees
this app scans instead, including the package's `dist`, which Tailwind never scans
on its own. The dark palette is selected by `class="dark"` on the document element
in `index.html`, and the app's own chrome is written in the package's tokens
(`--card`, `--sidebar`, `--border`, `--success`, `--destructive`, `--info`,
`--warning`) rather than a palette of its own. React Flow scopes its variables to
its own root, so the canvas takes `colorMode="dark"` for the same reason.

The package's Radix, markdown and Tailwind peer dependencies are declared in
`apps/dag-ui/package.json`: the app imports the package's root entry, whose module
graph statically pulls all of them, and a locked install has to reproduce that
tree rather than rely on the installer filling peers in implicitly.

## Run locally

Start the read API, then start Vite in a second shell:

```sh
just bootstrap
just run serve --runs-root ./runs   # the read API; --bind moves it
just nx run dag-ui:serve
```

Open `http://127.0.0.1:4173`. Vite proxies `/api` and `/healthz` to
`http://127.0.0.1:8787` — the loopback address and port `onepipeline-api serve`
binds by default. Set `DAG_UI_API_URL` to proxy somewhere else. In a production
deployment, serve the built files from `apps/dag-ui/dist` on the same origin as
the API, or route those paths to it.

## Use

**The sidebar is one list: the launching sessions, then the projects.** It starts
with one row per **launching session** — the person's own harness session a run was
launched from, which a sidebar row names in `session` (schema 32) only where the
server's oneharness history holds that session's file, so no session without recorded
history is ever drawn. Sessions are ordered by their runs' latest activity, newest
first; a session's row reads its launcher word alone, with the first four characters
of its session key after it where another listed session shares the word, and its
tooltip names its key and its **newest run**'s launch time — the run the sidebar orders
first among the session's, by newest launch, undated launches after dated ones by
activity. Under each session are its projects, one row per project its root runs are
in, and under each project its root runs. Then, with no heading or separator, come
the project groups of every run with no recorded session, from the same rows, most
recent activity first, and **Other runs** at the end for runs without a resolved group.

**A run launched for another run is drawn under it.** A row's `parent` — the run its
`labels.parent` names, else the run the engine recorded as having launched it — names
the run it belongs to: a planning run's spikes run, a run's follow-ups run. The child
is drawn there to any depth, newest launch first, whatever its own project or session,
and nowhere else. A run that is not drawn under its `parent`, because that run is gone,
of a hidden kind, or its own descendant where two runs name each other, is drawn
without it and says **child of** that run on a line under its name.

**A step says which runs it launched.** A row's `parent_node` names the step of
`parent` that launched it; a run whose `parent` is a label alone is claimed by no step.
The step's graph card carries its newest launch — its name, which opens it, the
navigation's state word and steps done — and each earlier one under it, newest first, and
the step's own view leads with the same. The launched run leads back on a line of its
own under the run bar: **Launched by** the run and step, or **Launched for** the run
where no step is known, unlinked where that run is no longer listed. All of it is read
off the rows the tab already holds, held or taken with the main area's updates, and
opening a run of a hidden kind this way shows its kind again.

**Every row is one line of names**, but for a child drawn apart from its parent. A
session row is its chevron and its label; a project row its chevron, its name and its
count; a run row its state dot, a chevron where runs were launched for it, and its name,
cut short rather than wrapped. A run's kind, state and node counts are its tooltip, the
selected run's included, and no row carries a project prefix, an id beside its name, a
time, a kind tag or a count of children. Each level of nesting is one 8px step
(`--nav-indent`). A project row's count is the runs drawn directly under it: its root
runs after the Run kinds filter, a hidden run's shown children counted in its place, its
runs' children not at all.

**What starts open.** Sessions start expanded; every project row starts collapsed,
under a session or not, and so does every run with children. A chevron opens or
closes its row and chooses nothing. Choosing a project row expands it and opens the
run it draws first, its newest launch. The selected run's session, project row and
the runs it is nested under open once when it is selected — by a choice or by an
address naming it — so its row is in view; a reader may close them after. Rows that
change order travel to their new places, unless the reader prefers reduced motion.

**Run kinds.** Effective `labels.kind` values populate the one **Run kinds** dropdown
from data, including unfamiliar kinds; all are shown by default and hidden kinds are
kept in repeated `hide-kind` URL parameters. A hidden kind's runs are drawn nowhere,
and each one's shown children are drawn in its place. Copy-origin and overlay groups
are resolved by the engine.

**A session's conversation.** Choosing a session row opens its conversation in the
view a dispatch's conversation opens in — the same panel and transcript card
(`ConversationDetail` in `features/timeline/TimelineItemDetail.tsx`) — read from
`GET /api/v2/runs/{run}/conversations/{id}` with the reserved id `launching-session`, on the
session's newest run,
and the address names it as `?session=<key>`. Its turns are the session's own, the
person's words byte for byte; the shared conversation component shows no per-turn time
and no action item's identity, and this view adds none. Choosing a run leaves it. An
address naming a session the sidebar does not list lands where an address naming
nothing does. The run page's header is unchanged by any of this.

There is no project landing or separate project page. The run id stays in `?run=`;
its launching session is in the **Run details** card on Overall. **Host** opens the host's
resources, provider health, dispatches, and runs. Its unwatched count is read on entry
and **Refresh host**, never on a cadence. Host shutdown lives there alone, with a
confirmation naming each owner and the number of runs it affects.

At phone width (`max-width: 640px`) the navigation is a drawer over a scrim, closed
until the top bar's menu button opens it, and the main area has the whole width.
Choosing a run, a session, Host or Action items closes it, as do Escape and the scrim; a
project row leaves it open so its runs can be chosen.

**Two update settings, each remembered per browser.** **Navigation updates**, under
Run kinds, defaults to every 30 seconds, so rows do not jump while being read. **Main
area updates**, beside Refresh, defaults to Live, so action items appear at once; it
governs the run view, Action items and the Host page. Each offers Live, an interval
or Off, and shows how many changes it is holding. These are the page's own: the tab's
one subscription stream is applied as it arrives and each area shows its copy as its
setting says, so what is held does not grow, and no read runs on a timer. A person's
own act shows at once whatever the settings: a choice of view answers its snapshot,
Refresh shows everything, and an accepted write shows its own receipt (an Action item
completed, answered or dismissed leaves the list at once) without releasing anything
either area holds. With both Off the stream is closed, and a write leaves it closed;
turning either on resumes it from the last applied event under `docs/contract.md`'s
rules, and Refresh takes its one read and leaves it closed.

Select a run, then:

- **Overall** is where an address that names no view lands, and it is the run read
  as a whole: its telemetry tiles over the **graph timeline** (below).
- use **Graph** to inspect status and progress; green nodes succeeded, red nodes
  failed or were cancelled, and an animated acid highlight marks active work. The
  canvas arrives **fitted whole** — every card of the graph inside it — at every
  width in the viewport matrix, and its own controls zoom in from there. That is a
  floor on `fitView`'s zoom rather than a fixed scale: at the previous floor a
  working area narrower than the graph divided by it could not hold the graph, and a
  phone's column showed about a third of one with the rest off both sides of a canvas
  that says nothing about having more beside it.
- select a node in the graph or keyboard-accessible node list to open its
  **timeline view** (below).
- every agent the run launched is a session on these timelines, whatever the
  repository's agent structure, described in
  [The agents a run launched](#the-agents-a-run-launched), and one that llmlint
  started opens on [what llmlint decided](#what-llmlint-decided).

**One reading, at three scopes.** The same plot, the same lane words and the same
clock are used for the whole run, for one node, and for one conversation, and each
is one click into the last: the [graph timeline](#the-graph-timeline) on the overall
view opens a node's [timeline view](#the-node-timeline-view), whose transcript opens
a session in the right panel, where the package's `ConversationTimeline` plots that
session's own turns above them. Nothing about the vocabulary changes on the way down
— a segment labelled `worker · judge` at the graph scope sits in the `worker` lane
of its node and heads the judge conversation opened from it with the same words.

Every stamp is read in the browser's own zone — as a clock time for work recorded
today and with the date it happened on for anything older — with the whole instant,
zone included, on hover. Durations are read in the units they ran in (`420ms`,
`42s`, `12m 4s`, `2h 5m 10s`), never as a raw second count.

The selected run, node, view, and opened timeline item are encoded in the URL
query string, so a specific moment of a node's execution can be bookmarked or
shared. SSE events invalidate cached records; the UI always refetches validated
data through the telemetry client instead of treating the event stream as a
second state model.

**A lost server is said once, and its return once.** Each is a toast, on every page,
with the lifecycle the action toasts have (`src/lib/toast/`): it leaves by itself,
stays while hovered or focused, and closes by hand; a later one takes the earlier
one's place. The return says whether the view was loaded again whole, and why, or
picked up from where it was. For as long as the server is away, `Offline · last
update <time>` stands beside the update setting. Neither is ever drawn in the page's
body (`src/features/runs/useConnection.ts`).

**An open conversation is readable while the run it belongs to is working.** A
transcript is re-read only when the served timeline says *that* session recorded
something — the span it opened carries the session's state, its end, and one event
per turn — so a run whose other nodes are busy costs the open transcript nothing,
and a session that has stopped recording is never read again. The re-read a live
session does earn happens underneath the reader: the turns already on the page stay
exactly where they are, new ones are appended to them, and the loading skeleton is
only ever the first read of a transcript, never a refresh of one. The panel follows
that growth only while the reader is at the end of it — scroll up and it holds the
position you chose while the session keeps being written below.

## Supervising a run

**One run bar** sits above every run view: the run id (truncated to two lines, the
whole id its tooltip and accessible name), the run's state, Stop, the last activity,
the **Graph** and **Overall** tabs, and the update setting with **Refresh**. Short of
room, the last-activity line gives way first; on a phone the bar wraps within itself.
Inside a node, **one node bar** holds the way back, the node, its status, its change
link and the node's tabs.

- **The run's state** is one word, icon and colour, derived by `runState` in
  `src/lib/run-model.ts` from the run detail's `run.state`, the status route's
  `liveness` and the node statuses: `settled` is **Complete**; `ended-failed`,
  `ended-stopped` and `ended-unfinished` are **Failed**, **Stopped** and
  **Unfinished**; `paused`, or an `ACTIVE` run with a node waiting on a person, is
  **Waiting on you**; `DRIVER DEAD` or `UNDRIVEN` is **Driver dead**; `PARKED` is
  **Idle**; any other `ACTIVE` run is **Running**. It is shown once on Overall, in the
  Whole DAG card, and as the run bar's badge. A run that has not ended counts its
  failed nodes beside the word (`2 failed`) in the failure colour.
- **Stop** is `POST .../stop` as the acting session, behind one confirm. A run
  another session owns comes back `409 not_owner` naming the owner as the engine
  names it — `[codex:160c290a]`, never the raw session — and that refusal is shown
  verbatim; only then is a **forced stop** offered, behind a second confirm that
  names the owner it would override. It is never the default and never the first
  dialog. The body sent is `{force}` exactly as the route takes it. Every receipt and
  refusal is shown **as the API returned it**.
- **Run details** is a card on Overall of the launching session, the unread surfaces
  `GET .../status` counted (read when the run opens and on **Refresh**, never on a
  clock) and the run's last progress, a dash where it recorded none. The Nodes tile
  beside it shows the done count beside the total (`3 of 5 done`).
- The former Reads information is structured in the remaining views: per-node
  outcomes in **Task**, publication and checks in **Remote**, and transcript turns in
  the conversation. Host resources and provider health are on **Host**.

The Channel view, its reply composer and the Decisions/Detailed activity switch are
gone from the app, and every view reads the run unfiltered: no request the app makes
carries the read API's `filter`. What the channel carried is in the event lists —
each surface, reply, edit and command with its outcome, note and human-item
resolution is a row under a type of its own, with its waiting, read, answered,
held or applied status — and a `kind: human` step is attested from **Action items**.
`e2e/dag-ui-controls.spec.ts` drives Stop and the run details against the real API
over runs the fixture writes for them alone, and `e2e/dag-ui-readability.spec.ts`
holds the run bar, the node bar, the state words and the graph's cards against a
corpus of its own.

### Shutting down the host

**Shut down the entire host** stays at the top of the run listing until navigation moves it to the Host page. It calls `POST /api/v2/shutdown` with `scope: "host"`. The dialog names every listed run and its recorded launcher, reading the listing to its end before enabling confirmation. It states that shutdown acts over owners. No watcher or acting-session report is read by the run page.

The grace defaults to ten minutes and is sent as whole seconds. Force defaults off and explains that it skips the interrupt and wait. Cancelling or Escape sends nothing.

A shutdown waits out its grace, which is minutes, so while its request is open the
control says it is **still proceeding and shows its evidence**: the time elapsed,
the grace it is waiting out and until when, and every run in scope whose own
record has reached the view saying it was put down (`dispatch-stopped`,
`host-shutdown`). A request that ends without the server's answer — the connection
dropped, the server gone — is shown **lost**, never as still proceeding, with the
warning that the engine may still be carrying the shutdown out; a refusal is shown
in the server's words. When it answers, the **report** is shown run by run: the
owner, each dispatch with what its interrupt was answered and how it ended, the
teardown, each branch and where it went, and the host's other unpublished branches
it did not push. A shutdown the engine says was not complete reads **Shutdown
incomplete**, never as a success.

`e2e/dag-ui-shutdown.spec.ts` confirms real shutdowns, so each journey starts a
server of its own over a corpus written for it alone, under an empty
`ONEVCS_HOME`, where nothing names a process except the one a journey spawns to be
killed.

## Action items

The sidebar's **Action items** entry opens `/human-items`, a page of its own beside
the Host page: the host-wide queue of tasks and questions the engine's human-item
contract describes. It is read as the `human-items` view of the tab's one subscription,
so a change made anywhere arrives on the stream the tab already holds, and written
through the `/api/human-items` routes. Its layout, keyboard model, density target and what it is proven against are in
[`docs/human-items.md`](human-items.md); the journeys are
`apps/dag-ui-e2e/dag-ui-human-items.spec.ts`.

## The agents a run launched

The engine stamps every dispatch it starts — a node's, each step of a lifecycle
node, the observer graph, the drafting graph — so that every oneharness turn under
it, however the repository wired it, appends one line to the run's own **pointer
file** saying where its session went. **The transcripts stay in each oneharness's
own store**: the engine names no store, a repository's own `history_dir` or the
platform default is honoured untouched, and the pointer line says which. That
file is read back through `GET /api/v2/runs/{run}/agents` and its node route, and the
timelines draw what it names without the repository having configured anything for it.
How many sessions it names is the run detail's `agent_count`.

- **A node's sessions are rows of its dispatches**, in the turn they started in, and
  the observer's, which belong to no node, are on Overall's run-level timeline.
- **Opening one** shows its transcript through the conversation view the app has for a
  `oneharness_session` artifact: `GET /api/v2/runs/{run}/artifacts/{history_id}`,
  asked for by the harness run's history id alone. The server resolves that through the
  three fields the pointer line carries, in the store the line names; no path on the
  host is asked for by the browser, and a session the store no longer holds says so in
  place of the conversation.

`apps/dag-ui-e2e/dag-ui-controls.spec.ts` opens an observer's and a node's sessions
against the real API over runs whose pointer files the fixture wrote beside their
journals.

## What llmlint decided

A session one of llmlint's judges had opens on the llmlint run it belongs to, above its
transcript, from its node's timeline and from Overall's. From the top: how many failed,
the diff judged and **Open run**; every outcome as a bar and counts; the failures with
their reasons and lines, three of them until the rest are asked for; and the rule set,
one closed line for each source. The rules this conversation judged are marked. It is
`@llmlint/ui`'s own `RunView`, over `GET /api/v2/runs/{run}/llmlint`, which matches the
session by its recorded name and by nothing else.

A session is known to be llmlint's by the `role` label llmlint gives it. One that neither
llmlint nor llmlint-test has a record of says "Results not recorded", and a history that
cannot be read "Results unavailable", each with why in its tooltip. Any other session
shows nothing of this. The result is read when the panel opens and never before: a run's
first answer carries none of it.

**The Rules page**, at `/rules` from the sidebar, is `@llmlint/ui`'s explorer over the
mounted API: every rule, run, test case and suite run recorded on this host, each view at
an address of its own in the page's hash. It offers no Storage view, because this API
removes nothing, and no Test cases where the server finds no llmlint-test. A run that a
node of a run here made names that node and opens it. It looks for new runs when it is
opened, returned to or refreshed, never on a timer, so the header's update setting is not
shown there.

`apps/dag-ui-e2e/dag-ui-llmlint-session.spec.ts` and `dag-ui-rules-page.spec.ts` drive
both over histories the released llmlint, llmlint-test and oneharness record.

## The graph timeline

The overall view answers the question above a node: **what has this run spent its
life on?** It is one plot with three levels, each one click from the next and all
three in the vocabulary the node view already uses, projected from
`GET /api/v2/runs/{run_id}/timeline?scope=run`.

- **Collapsed** it is a single line covering the whole run — from its earliest
  record to its last, or to the moment the served payload was read while the run
  is still going. "Now" is the payload's own `observed_at` rather than the
  browser's clock, so the line says how long the run had been going when it was
  last read instead of drifting between polls.
- **Opened once** it is one row per plan node, plus a **run-level row** — named
  `Run-level`, the engine's own lane rather than any member's — for the sessions
  recorded at no node: the observer graph's members watching the graph and the
  run's own check-ins. Each row says how long it recorded work and how long it
  did not.
- **Opened again**, a row is that node's own category lanes: the same words the
  node view draws, read out of the `scope=run` summaries, in the one ordering the
  whole payload gives them. A summary's lane is the member word it carries, which
  is what tells a lint member from the worker beside it.

Every plot is handed one controlled range, so a wheel or a brush anywhere reframes
all of them and a column means the same instant at every level. There is
deliberately **no time cursor** here: a cursor locks a plot to a position in a
stream being read beside it, and a graph is many streams at once.

**Silence is drawn.** A run's wall time is mostly not work — a node waits on a
dependency, a graph waits on a person, a driver waits on a provider — and blank
space cannot be told from a record that is missing. A stretch nothing was recorded
in is a hatched segment carrying how long it lasted, and a node the run never
reached is that reading for its whole life. Interior gaps too narrow to see are
dropped; the gaps at the two ends never are, because they are what makes every row
span the same interval, which is what one shared zoom rests on.

Clicking a node's row — its name, or any segment of it, working or idle — opens
that node's view. A run-level session has no node to drill into, so it opens in the
same two-thirds right panel a node's own sessions open in, with `ConversationTimeline`
and role-labeled turns, and Escape closes it.

A dozen rows stacked in one reading is what decides this surface's width behaviour.
Each row is a card of its own so the stack has an edge to be read against, its head
wraps its name away from the recorded-versus-idle reading rather than holding the row
wider than the screen, and at the phone the axis's two clock readings stack for the
same reason. The rows themselves state `min-width: 0`: a row's min-content is its
legend plus two monospace clock readings, which is wider than a phone, and without
that the rows sized the card and took their own controls off the side. A row is
narrow at that width and its segments are slivers — one shared zoom is the answer to
that, and it is why a wheel or a brush on any row reframes every one of them.

## Reading a segment

Hovering or focusing any segment, in any plot on any view, states what it is: its
label, its lane, its status, when it started and ended, how long it took, and for a
failure the excerpt of what went wrong. `@oneharness/ui` composes that text — this app
never restates it — but it paints it as a fixed 320px popover *inside* the plot, at a
fixed offset below the lane row, with no collision handling. A plot only has to be
shorter than the popover for the bottom of the reading to be cut off, which every
collapsed line and every graph row is, at every width in the matrix.

Widening a box does not fix that, because the clipping is not one box: the plot clips,
the node view's pinned region clips, and the overall view's scroll area clips. Nor does
un-clipping the plot, which trades the cut bottom for a popover that leaves the screen
sideways — measured at 241px past a 390px viewport.

So the presentation moves out of that stack entirely.
`src/features/timeline/TimelinePopover.tsx` is one layer mounted once at the app root,
which watches for a segment being pointed at or focused, **reads the text off the very
element the segment's `aria-describedby` names**, and renders it into a fixed-position
portal on the document — placed against the segment, flipped above it when there is no
room below, and clamped to the screen on both axes. The package's own copy stays where
it is and stays what `aria-describedby` resolves to, so assistive technology reads the
description exactly as before; it is only retired from the painted surface, and the
portal copy is `aria-hidden` because it is a second rendering of a description the
reader already has. It follows the segment as its region scrolls and as the window
resizes, and it goes when the segment does — including when the view it was in is
replaced under a reading nobody dismissed.

**Pointed at and focused are tracked apart**, which the package does not do: its plot
clears on mouse-leave whether or not the segment still holds focus, so a reader who had
tabbed to a segment lost its reading the moment a stationary pointer stopped being over
it — which a region scrolling underneath does by itself. Here the pointer wins while it
is over a segment, because that is the one being asked about, and the focused reading
comes back when the pointer leaves rather than nothing coming back.

One layer at the root covers all three scopes, because all three are the same
component: the graph timeline's rows, a node's plot, and the `ConversationTimeline` in
the opened panel — that last one nested deepest inside the clipping, in a panel inside
a scroll area.

**A marker is read the same way, off a reading this app composes.** The package gives
a marker button an `aria-label` and this app's category glyph and no description
element at all, so there is nothing there for the layer above to read — and a marker
that has to be opened before it can be identified makes a plot of them no faster to
scan than a list. What a marker's hover states is therefore the record's own kind,
name, moment and category, hung on the glyph by
`src/features/timeline/item-reading.tsx` — which is the same module that composes the
heading the detail panel opens that record under, so the two surfaces are one account
rather than two that agree until somebody edits one. Adding the description element to
`@oneharness/ui` instead would have taken on a sixth repository and its release chain
for content that package does not have: the categories are this app's. The visible
reading is `aria-hidden` and travels as an attribute rather than as text inside the
button, so the record a marker's own label already names is not announced twice. The
reading is looked for both at and inside whatever an event landed on, because the two
ways of reaching a marker land on different elements: a pointer enters the glyph, and
focus lands on the package's button around it.

## The node timeline view

Opening a node replaces the graph with a view over the whole working area — the
graph stays one breadcrumb away, reachable by pointer, by Tab, and under the
Escape key. It is a **timeline over a transcript**, both projected from
`GET /api/v2/runs/{run_id}/timeline` and locked to one clock:

**The node is read whole as it opens.** The first screen draws the node's latest
window; the view then reads every row of the node through one streamed read,
`GET /api/v2/runs/{run}/timeline/node-stream?scope=node&node={node}`, and draws each
line of rows as it lands, merging rows by record (`record_id ?? id`), since a turn's
opening and close share a row id. While the read is in flight, the chart and the
event list are `aria-busy` and the stretch not yet held is hatched "Still loading".
If the read runs past `NODE_TIMELINE_PARTIAL_DELAY_MS`
(`@onepipeline-ui/timeline-categories`, the
`dag-ui-node-timeline-complete-seconds` threshold), the chart is marked "Partial —
loading" with how many records have arrived. A failed read is tried again after a
growing wait, three times in all, and then shown with Try again. Nothing is paged
back by scrolling: there is nothing left to page.

- the **timeline** is pinned across the full width and opens as one compact line
  showing what dominated each moment. Expanding gives every category a row:
  Queued, then **one lane per member word the served payload carries, in the
  order the payload serves them**, then Verification, Publication, Lock waits,
  Human wait. The member lanes are the run's own: a session's `agent_role` is the
  member name the run's graph declared for it, served under that word, and the
  browser keeps no table of them — a run of this host's shape reads in `worker`,
  `check-in`, `llmlint`, `pr-author` and `monitor` as recorded, and a run whose
  observer graph declared `ticker` and `sentinel` reads in those two, in that
  order, labelled with those words (`features/timeline/timeline-model.ts`,
  `laneVocabulary`). There is no `judge` lane: the judge is one party of the
  member it supervised and is served under that member's word, so it is drawn in
  that member's lane and told from the member's own session by its transport,
  read beside the word — `worker · judge` — wherever the session is named
  (`dispatchRoleLabel`). Before timeline schema 10 the same run read in six lanes
  this app named — Worker, Judge, Lint, Orchestrator, Check-in, PR author — with
  the observer's `monitor` mapped onto Orchestrator and any other member dropped.
  A session the run recorded no declared member for is named by the party it ran
  as and drawn in a Dispatch lane that exists only while such a session does.
  Which sessions open a dispatch and which supervise one is read off the closed
  `transport_role`, never off the member word. The structural lanes are the served
  span-kind vocabulary rendered as words — an operator never reads a served
  identifier such as `rollup` or `pr-drafting`, and the span kinds that *hold*
  work rather than being work (the run, the node, a lifecycle step) occupy no lane
  at all. A journal record is a moment rather than an interval, so
  it is a **marker** — an icon on a full-height line over every lane — and the icon
  says which of eleven **categories** the record belongs to, so the plot can be
  scanned rather than read record by record. The category is derived in the browser
  (`features/timeline/event-category.tsx`) by rules over the wire kind, with an
  exception table only for the kinds those rules would misfile; it is never served,
  and a kind no rule names still draws, under a default category of its own. The
  transcript row beside a marker carries the same glyph, so one record is
  recognisable on both surfaces. A tool call's row is one line, the server's own
  description of it — a shell call's command, a file tool's verb and path, a
  search's pattern — and opening it opens the conversation turn it was made in,
  focused on that call. Every conversation is read whole from the transcript the
  turn was recorded in; a turn whose transcript is gone says so and names the
  file, and only a run recorded before turns pointed at their transcript, with no
  report and no history file left, shows the recorder's cut copy — under a note
  saying so. The axis carries a marker at round second, minute or hour steps, and
  a crosshair under the pointer reads that point's time and the time elapsed since
  the plot's start; the markers read local wall-clock time and elapsed-from-start,
  and the compact line and the
  expanded lanes always span the same window, so a moment does not move when the
  view is collapsed. An aggregate is plotted at the total it carries, not across
  the window its records happened to fall in. The compact line is sized to fit
  whole at every width, because it is the view a node opens on. The eleven
  expanded lanes a run of this host's shape draws — more where a host declared
  more members — and a reading fit no viewport shorter than the laptop the layout
  is designed against, so below that the region scrolls: the axis is painted inside the plot's
  own clipping box, so it cannot be pinned above that fold, and collapsing is the
  one-click way back to it.
- **Queued** is the lane a gap used to be. The engine records why a node it has not
  settled is not running, and timeline schema 8 serves those holds as spans of their
  own — so the stretch between a node becoming ready and its dispatch says what was
  ahead of it rather than reading as the harness having done nothing. A hold is
  written when it begins and again when what holds the node changes, so a node
  behind three running nodes that finish one at a time draws as three successive
  spans naming three shrinking sets. The row is named from the served `reasons`
  rather than from a sentence the server wrote: one phrase per thing holding it,
  joined, so a node held by a dependency *and* a decision point reads as two things
  where a node held by one reads as one. A run recorded before the engine wrote any
  of this draws the gap it always drew — nothing is inferred from a late dispatch.
- the **transcript** below it is the reading: one **line** per span and event, oldest
  first by each record's own time and, at one instant, in the order recorded — as
  Overall's list and a conversation's turns are. A dispatch is a card of its turns
  only while that holds: where another record falls inside its time the card ends, and
  a card marked **continued**, naming the same dispatch, follows the record
  (`src/features/timeline/dispatch-list.ts`). A running node, and a live run's
  Overall, open at their newest event and follow new ones while the reader is there;
  scrolled up, nothing moves them and **Jump to latest** takes them back
  (`useLatest.ts`). Each line carries its category, its name and its recorded facts —
  a rich log line rather than a card, because a thirty-node graph's journal is tens
  of thousands of records and at a card each most of the scrolling is whitespace.
  Any sequence of rows repeated back to back at least twice — rows of the same kind
  drawn with the same label — stands as one block: one pass through the loop, its
  count (`×12`) and the stretch of time it covered, with one control that opens it
  into every row it stands for, in order, and `aria-expanded` saying which way it
  goes. The loop saving the most rows wins, so a hold toggling forty times is one
  block of three rows; a selected row inside a block opens it. Each surface is one
  row, joined from every record of it, reading as waiting, read or answered and
  when; its detail holds each step's time and the reply. The list's own header holds
  the **event-type filter**, a multi-select of the types in
  `@onepipeline-ui/timeline-categories`'s `EVENT_TYPES` — every row is of exactly
  one — kept in the address as repeated `hide-event` parameters; a filter hiding
  every row says so and offers to show every type again. Overall lists the run's
  own records — those recorded after its graph ended among them — the same way
  (`eventList` in `features/timeline/timeline-model.ts`). Scrolling it moves the
  timeline's cursor and clicking a segment or a marker scrolls and focuses its
  item; both directions are the package's `useTimelineScrollSync`. The selection
  is in the address, so an item stays bookmarkable.
- **detail on demand** slides in from the right over two thirds of the working
  area, leaving the navigation alone. Escape and its own control close it. A
  conversation renders the package's `ConversationTimeline` pinned above its
  turns, each `TurnCard` carrying the session's own call — the member word, with
  the transport beside it for a judge or a lint run.
- one **onejudge dispatch** — the agent session plus the judge and lint sessions
  that supervised it — is one labelled group, nested in the transcript and named
  on the conversation header. Schema 10 serves that identity as `dispatch_id`;
  until this repository's read model emits it,
  `src/features/timeline/timeline-model.ts` recovers the same grouping from the
  nesting and roles schema 9 does serve.
- a **change to files** is a line of its own at the moment it was seen: lines added
  and removed, then as many file names as fit and how many more there are. It reads
  the same in the run's list, its step's list and under its turn in the conversation,
  and has its own entry in the event filter. The records say which calls were running
  and never which one made the change, so one call is named ("changed while `X`
  ran") and several are counted on the line and listed alike in the detail. Opening a
  line asks the server for that change alone and draws its whole diff in the
  package's `DiffView`, at an address of its own; a list only ever holds the summary.
  A file whose lines were not kept says why beside the files that have them, a turn
  that could not record its changes says so once, and a change whose history file is
  gone says that. A sealed step's change is its kind and size until the step is
  unsealed.
- at phone width a row's label is its **icon alone**, its word kept as the row's
  description for a screen reader, and the row's text takes the room of the label's
  word and of the hidden time.
- whether the run **has a turn it can reach** for this node is stated in its header,
  beside the state badge, for as long as it is working. A planner deciding whether
  to redirect a running node or stop it needs that first, because absent an answer
  the safe assumption is "cancel" — the expensive one. It is deliberately the
  narrower claim: a reachable turn is one a note can be *delivered into*, not a
  promise the harness will act on it, and nothing in the published stack reports the
  latter for a turn in flight. `GraphState.node_control` carries one entry per node
  in flight and none for any other, so a settled node says nothing here rather than
  saying it cannot be reached.
  The badge is a word and not the clause behind it: this header is the one thing above
  a plot sized from what it leaves, and the collapsed line is the view a node opens
  on, so the reason rides the badge's accessible description — where a pointer and a
  screen reader both reach it — and the record that states it at length is the
  redirection below.
- a **redirected turn** is a record in the transcript at the moment it happened,
  saying whether the note went into the turn that was already running or onto the
  node's next dispatch. A turn that ran for two hours and changed what it was doing
  halfway is otherwise unreadable: the transcript shows a worker inexplicably
  switching tasks. Opened, it states the delivery, the member addressed and how many
  bytes were offered — never the planner's prose, which is not what a reader of the
  turn is asking — and, for one that did not land, the producing library's own reason.
- a **surface** — something the run raised to somebody about this node — is a
  record named by the kind the host raised it under and what it said, and opened
  it reads as a letter: one sentence saying who sent what about which step; one line
  saying it is still waiting (on whom, for how long, and the steps an answer lets go
  on, read off the run's graph), answered (by whom and when) or for information; the
  message once, with its Markdown drawn; its answer under it; and **Record**, closed,
  with every recorded field and the raw record to copy. A record of work stopped or
  tried again reads the same way. The kinds are an open list: the engine relays any
  well-formed kind a host's observer binding defines and any author its launch
  declared, so `message-wording.json` words the ones known here and any other is
  named as recorded under a general headline. A fact no record holds is left out or
  said to be unrecorded, never worked out from something else.
  An **edit** by an author other than the planner is named by that author on its
  row and in its facts, and the engine's own report of it is a surface like any
  other, `edit-applied`, raised by that author.
- the node's **task, completion criteria, dependencies and Remote** are tabs
  beside the timeline. Remote keeps the change request, branch, merge and release
  information above a table of checks, with status, runtime and requiredness. The
  status is one coloured icon and word: the check's outcome once it has one
  (`passed`, `failed`, `skipped`, `neutral`), its progress before (`queued`,
  `running`). A change request is named by its short id, `<repository>#<number>`,
  wherever it is linked; a URL that is not a GitHub pull request reads
  "Change request". A finished check's runtime is its own `completed_at` minus its own
  `started_at`; a running one counts on from its start and says `running`; a queued
  one shows none.
  Each recorded check URL opens its destination. The tab strip wraps at intermediate
  widths and scrolls on the phone so the timeline has room to be drawn.
- the Task tab lists the node's **Skills** as a fact beside its graph overrides,
  in the plan's order, or "None" where the plan names none. Each name links, in a
  new tab, to the `SKILL.md` exactly as the node's latest skill-recording dispatch
  received it (the served `skills[].link`), so a reader checks a worker's
  instructions even after the skill has changed; where the node was dispatched more
  than once, "As dispatch N received it" says whose they are. A name without a
  faithful link is plain text beside why: the recorded reason in a reader's words
  (not on GitHub at that commit, the repository has no GitHub host, outside the
  repository, unreadable), or, with no link served, "not dispatched yet" or "this
  run recorded no skill links" for a run recorded before the engine linked skills.

Nothing in either surface grows with the size of the run that it need not. A loop
however long reads as one block of one pass, and a conversation hands out
`PAGE_SIZE` turns at a time.

The view reads only what it shows. The run detail is fetched for the selected run
alone and with `include_conversations=false`; the ordered record comes from the
timeline; and a transcript is fetched by id only for the item that is open. A node
the run has recorded nothing for says so, and a timeline read that fails is
reported where the timeline would have been rather than leaving an empty pane.

## Screens: seeing the app while it changes

The operator iterates on this surface visually, and a polish problem at one width is
invisible until somebody starts the app by hand at that width. `just dag-ui-screens`
removes that step — and the same capture is where the pictures in `README.md` come
from, which is the only way somebody deciding whether to install this can see the
product at all:

```sh
just dag-ui-screens                       # every surface at every viewport
just dag-ui-screens --grep "at 390x844"   # one width; extra arguments reach Playwright
```

`scripts/visual-capture.sh` is that path's one source and there is deliberately no
second. It builds what is photographed on this machine — the workspace install, the
Vite bundle, the `onepipeline-api` binary that serves it, and the pinned `onepipeline`
CLI that builds the Action items worlds — and then renders inside
a browser container pinned to this repository's own `@playwright/test`, because glyph
rasterisation and the browser build decide bytes and the capture is gated on the
content hash of every image. `screenshots.config.ts` reuses `playwright.config.ts`
wholesale, so the fixture server, Vite, the free ports and the throwaway fixture
directory are all chosen exactly as they are for the e2e run, and it adds what makes a
capture reproducible: Chromium's determinism flags and the fixed instant the corpus and
the browser clock are both pinned to.

The capture lands in the directory `SHOTS_OUT` names — which is how manual review
and `.github/workflows/visual-docs.yml` point it at `shots/current/<arch>` — and, when
nothing names one, in a directory of that invocation's own under the gitignored
`shots/local/`, so two operators or two agents capturing at the same time neither
collide nor dirty the tree. It writes one PNG per surface per viewport plus
`captures.json`, screencomp's index: each shot's name, the viewport it was taken at,
its SHA-256 and its path. `screencomp gallery --input <directory>` renders that into
one card per screen you toggle through its five widths, which is also what the guard
builds at `shots/review/` when it blocks a push.

`apps/dag-ui-e2e/AGENTS.md` is the durable note on all of it: why the capture is
byte-reproducible, what it is pinned to, how the guard is activated, and what to do
when this view legitimately changes.

The **viewport matrix** is declared once, in `e2e/viewports.ts`, and used twice: the
gallery captures at every entry, and `e2e/dag-ui-navigation.spec.ts` drives the journeys
whose outcome depends on width at the widest and narrowest of them.

Each entry's name is what a captured file and a journey title are called, so the table
below reads in the same words the gallery does. `src/test/dag-ui-doc.test.ts`
reconciles it with that declaration, so a width can neither reach the gallery without
reaching this table nor be promised here without being photographed — and
`src/test/visual-docs.test.ts` reconciles the same declaration with the `viewport`
toggle in `screencomp.toml`, which is the third place these names have to agree because
it is the control the rendered gallery offers over them.

| Viewport | What it stands for |
| --- | --- |
| 1920x1080 | a full desktop screen |
| 1440x900 | a large laptop |
| 1280x800 | a common laptop |
| 1024x768 | the smallest desktop layout still in use |
| 390x844 | a phone — the only entry where the navigation is a drawer rather than a column |

Both this table and the surface table below are **floors rather than snapshots**. An
entry may be added to either; an entry removed is a width, or a screen, that the
gallery stops documenting and the README can no longer show — which is a decision
about what this app is held to, not a way to make a capture pass. The floors are the
thirteen surfaces and five widths the gallery has covered since `1916225`.

The **surfaces** are declared once too, as `SURFACES` in `e2e/gallery.screens.spec.ts`,
and each one names the PNG it writes at every viewport — so the table below is also how
to find a capture in the gallery directory. `src/test/dag-ui-doc.test.ts`
reconciles it with that declaration for the same reason it reconciles the matrix: a
surface can neither be photographed without being listed here nor promised here without
being photographed.

| Captured file | What it shows |
| --- | --- |
| `01-run-list-overall` | the run list beside the overall view, its graph timeline collapsed to one line |
| `02-graph-rows` | that line opened into one row per node beside the run's own, with one row opened again into its lanes |
| `03-run-level-session` | a run-level session opened over that reading in the right panel |
| `04-graph` | the graph |
| `05-node-collapsed` | the node view as it opens: the compact line over its transcript |
| `06-node-expanded` | the same view with one row per category |
| `07-node-item-detail` | a verification opened over that reading |
| `08-conversation` | a conversation in the right panel |
| `09-node-redirected` | a node reading as having a reachable turn, with the redirection that turn took open beside it |
| `10-node-no-turn-to-reach` | a node whose run has no turn to reach, with the note that could only be deferred open beside it |
| `11-project-list` | projects and their runs in one sidebar, the open drawer at phone width |
| `11-project-outputs` | a project page listing registered outputs and their attestations |
| `12-host` | host resources, unwatched runs and host shutdown |
| `21-remote` | publication, release and each check’s evidence |
| `15-recorded-node-collapsed` | the recorded worker and change request drafter in their own groups, collapsed |
| `16-recorded-node-expanded` | the same recorded sessions with their lanes expanded |
| `17-recorded-gate-run` | the gate's own result and measured duration |
| `18-recorded-session-closed` | the closed session's recorded fields |
| `19-recorded-node-dispatched` | the dispatch's attempt and persona |
| `20-recorded-overall` | execution ending at settlement, and the run's own events with the completion 41 hours later among them |
| `22-node-timeline-crosshair` | the node timeline's axis markers, and its crosshair reading the time and the elapsed time under the pointer |
| `23-overall-timeline-crosshair` | the overall timeline's axis markers, and its crosshair reading the time and the elapsed time under the pointer |
| `38-conversation-item` | an agent message opened from the node's events: its conversation alone, scrolled to that item and outlined in the selection accent |
| `39-refusal-rows` | refused edits as rows of the run's event list, each its one-line summary by its author and not applied |
| `40-refusal-detail` | a refused edit's detail: its author, summary, node and command, and its complete refusal read whole |
| `41-sealed-graph` | a run with two nodes sealed in one confidentiality domain, each card carrying the domain's lock badge beside its kind, in the same states and edges as the rest |
| `42-sealed-node-timeline` | a sealed node's timeline: the sealed banner, each row by its kind and shape — calls by category, words by length — and the worker turn's token usage in its header |
| `43-sealed-drawer` | a sealed node's drawer while this browser holds no key: the sealed notice, the node's counts, and the domain key's login form |
| `44-sealed-drawer-unlocked` | the same drawer while this browser holds the domain's key: the node's whole conversation under the bar naming that key, with Forget key |
| `45-node-skills` | a skills-bearing node's Task tab: each required skill linked to its `SKILL.md` as the second of two dispatches received it, under the label naming that dispatch |
| `24-held-graph` | a run holding finished work for releases: a held-unlanded and a draft node, each card naming what it awaits |
| `25-held-node` | the draft node's view, naming every release it awaits in full above the settlement's detail |
| `26-action-items` | Action items: six long realistic cards under their priority headings, each saying when it was raised, Sort in the filter row or beside the folded filters at phone width, and the questions' answer boxes |
| `27-action-items-filters` | the same cards grouped by kind with the filters showing, unfolded at phone width |
| `28-action-items-detail` | an item's detail with its whole body, beside the list or over it at phone width |
| `29-action-items-dismissed` | the green toast after Dismiss, offering Restore and Add reason, the card already gone |
| `30-action-items-comment` | the green toast after Complete, offering Reopen and taking a comment |
| `31-action-items-refused` | the red toast with the engine's refusal of a review whose document changed, and the replacement card |
| `32-action-items-reopen-unavailable` | Reopen greyed for a review with no undo, its question mark pressed and the reason showing |
| `34-action-items-history` | an item's history in the detail: raised and completed by the manager, completed and noted by you, every time as an age |
| `35-action-items-dismissed-reason` | a dismissed item under State: Dismissed, the reason saved with it on its card beside Reopen |
| `36-action-items-expired` | items the engine expired under State: Expired, each in the expired treatment with its reason and the condition that held, beside Reopen |
| `37-action-items-failing-check` | the open view: an item whose expiry check is failing, its failure on one line, and one that expires at a time |
| `46-budget-cards` | the graph of a run whose nodes changed budgets, each card with its budget line or the words that stand for it |
| `47-budget-overall` | the run's budgets tile among its metrics, and its three largest changes drawn against their baselines |
| `48-budget-node-tab` | a node's Budgets tab: each budget it changed, its value drawn against its baseline and expected range |
| `49-budgets-page` | the Budgets page: open regressions and the largest changes over every repository the runs changed |
| `50-llmlint-session` | an llmlint session's panel: how the run it belongs to came out, its first failures and its rule set, above the transcript |
| `51-llmlint-run` | the Rules page on one llmlint run: its failures, the diff they are in, and the node that made it |
| `52-file-change-rows` | a worker turn's file changes among its calls: lines added and removed, then the file names that fit |
| `53-file-change-diff` | one file change opened: what was running while it was made, and each file's highlighted diff |

The tier asserts nothing beyond having reached each surface with its real reads landed:
it is the operator's eyes, and `e2e/dag-ui-navigation.spec.ts` is what holds the
behaviour it photographs.

## Getting around: what scrolls and what stays put

The shell is exactly one viewport tall and every region inside it scrolls on its own,
which fails silently: a region that overflows its container reports nothing, it just
puts content where no scroll can reach it. `e2e/dag-ui-navigation.spec.ts` holds that
arrangement to what an operator can actually do — the run list scrolls and pages the
next runs in, the working area scrolls without moving the run list, a graph → node →
timeline item walk comes back the way it went, a deep link opens what it names at phone
width, and Escape leaves the node view. Each journey ends by asserting the *document*
does not scroll, because a document taller than the window is the signature of a region
that has put its content out of reach.

The same file holds what a region does with content **wider** than itself, which is
the other half of the same failure and the one a vertical scroll cannot rescue. Each
of these is a measurement of a real element against the box that is supposed to hold
it, rather than a screenshot somebody has to notice something in:

- every card of the graph is inside the canvas, at the widest entry and the narrowest;
- every item of a node's transcript is inside that region, and the region has nothing
  to scroll sideways to, driven at the node whose labels are unbreakable branch names;
- a turn's tool call is wholly in the viewport at phone width **and opens**, because
  the control that opens it is the row that was going off the edge;
- a lone recorded term takes the whole fact row, since the list paints its cells by
  showing its own border colour between them and an empty cell is a filled panel;
- a hovered **marker's** reading is whole on the same terms, driven at all five widths
  too, and it is the record's own: what it is, when it happened, and the category its
  glyph drew it as. Each width drives the marker the plot painted last, because
  neighbouring markers overlap once the plot is narrow enough and a covered one is not
  a marker a reader could hover either. Beside it, one journey opens the record it
  named and finds every part of that line in the panel's heading;
- a hovered segment's reading is whole — on screen on every side, with nothing hidden
  inside its own box, and carrying exactly the text of the description the segment
  names. That one is driven at **all five** widths rather than the two extremes,
  because the clipping it replaced was never a narrow-screen problem: it cut the same
  reading on a full desktop screen. Around it: the same reading reached by Tab from the
  top of the document rather than by pointer, in each of the three plots, following its
  segment through a scroll and a resize, flipped above a segment with no room below it,
  and gone when the pointer leaves, when focus leaves, and when the view it was in is
  replaced;
- the graph is whole on **both** axes, and stays inside the canvas at the new zoom
  floor the controls can now reach.

## Verification

```sh
just check
just gate
just dag-ui-screens
```

`just check` runs both tiers of the app's suite. Testing Library exercises the
views through the real telemetry client with only the browser's `fetch` and
`EventSource` replaced. Playwright then drives the built user journeys in a real
browser against a real `onepipeline-api serve` process:
`apps/dag-ui-e2e/fixtures/runs.mjs` writes a throwaway run directory in the SDK's
own on-disk shape — a launch record, a plan, the run's own recorded result, and
the merged event store — `serve-fixture.mjs` serves it through the compiled binary,
and `playwright.config.ts` starts both that server and Vite. Nothing between the
browser and the read model is doubled. The server acts as the session that launched
the supervised runs, so a stop on one of them is the owner's and a stop on any other
is refused naming its owner. Run driving belongs to the engine CLI; this binary has no browser or hidden CLI control that adopts a run.

The gallery spec lives beside the journeys because it drives the same surfaces against
the same stack, but it asserts nothing and writes images, so `playwright.config.ts`
ignores `*.screens.spec.ts` and `screenshots.config.ts` runs nothing else. The journey
files themselves are ordered: Playwright collects test files in name order, and
`dag-ui.spec.ts`'s last journeys deliberately take the served runs away one at a time,
so `dag-ui-navigation.spec.ts` is named to sort ahead of it.

Everything that tier does not share with another run of itself is chosen per
run: `playwright.config.ts` asks the kernel for its ports and makes its own fixture
directory, records both in the environment its workers are forked with, and
`e2e/global-teardown.ts` removes the directory afterwards. Concurrent worktrees are
the normal state on this host, and fixed ports plus one shared fixture path made two
overlapping runs collide by construction — a `--strictPort` Vite refusing a port the
other run holds, and a fixture server rebuilding the run directory the other run is
asserting against. The one port that must *refuse* connections, so the
unreachable-API journey has a real failure to observe, is held bound but unlistened
by the stall server (`serve-fixture.mjs --refuse-port`): leaving it merely free would
let a concurrent run's own API server take it.

That capture is deliberately outside `just check`, outside `just gate` and outside
ci.yml's quality job — `.github/workflows/visual-docs.yml` is a workflow of its own: its
product is images a reviewer reads for clipping, overlap and reflow, which no selector
describes, and it costs a container and a build to make them. It is what found
the tab list widening the working area past the viewport, the pinned timeline leaving
the transcript no room at ten expanded lanes, and the document that scrolled out from
under `scrollIntoView`. It went on to find the axis sliced through the middle of its own
digits by the fold, the six tab names spilling past *both* edges of a scroller that
could only ever reach one of them, and — once they wrapped — a second row of them
drawn below the strip that was supposed to hold it. The pass after that found the
graph cropped rather than fitted wherever the working area was narrower than the graph
divided by `fitView`'s zoom floor, a transcript whose grid column had been sized to an
unbreakable branch name and so ran past the side of a region that scrolls vertically,
the tool row of a turn — which is the control that opens it — held at its own
min-content and pushed off the edge of a panel that clips sideways, and a fact list
painting half a panel of its own border colour beside a record that states one term.
Each is now a journey, because a gallery only catches what someone looks at.

The one it caught that no box in this app could hold is the reading a hovered segment
carries — see [Reading a segment](#reading-a-segment) below, which is where that moved
to and why.

Every ordinary run exercises that choice; only two overlapping runs exercise what
it is for, so `isolation.config.ts` is one more Playwright run that starts no server
of its own and launches two real runs of the tier at once, asserting each built and
removed a fixture directory of its own. It is a separate config deliberately: a spec
under the tier's own `testDir` would inherit the environment recording that run's
choice, and the runs it launched would reuse it rather than choose their own.

The fixture stamps the live run's own sessions from the same wall clock its
journal is written with, and in the shape one claude-code dispatch really
records: a worker that talks for a couple of minutes, the lint run it makes of
its own work happening inside that dispatch, and the judge supervising it once it
stops. That is what the node view has to survive — sessions stamped on a fixed
calendar date sit hours from the spans they belong to, and every dispatch is then
plotted as a sliver too narrow to see, let alone click, while the journeys pass
anyway because a sliver still clears the design system's minimum bar width. The
journeys therefore read a supervising session's width as a *share of the plot*.

The fixture's `dag-ui-busy` run is the scale case: one node with two hundred
recorded sessions, one of them thirty turns long, so the browser tier proves the
grouped rail and both pagings against a real server rather than a payload written
by hand. What it cannot reach is a read that fails between the timeline and the
transcript it names — the run detail and the timeline are projected from the same
strict journal, so no served run fails one and not the other, and a browser only
sees the failure with the whole API unreachable. Those branches carry a
line-scoped `llmlint: ignore[changed_behavior_has_e2e]` naming this reason, and
are driven through the real telemetry client in `src/app/App.test.tsx`.

The run bar keeps the run id, its state, Stop and last activity on one line at every desktop viewport, and wraps within itself on a phone. Stop is absent after the run ends, including failure and explicit stop. The activity clips with an ellipsis, keeps its full text in its title, and opens the exact node timeline event named by its `event_id`.
