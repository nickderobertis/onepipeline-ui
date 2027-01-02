# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.106.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.105.0...v0.106.0) - 2027-01-02

### Added

- *(dag-ui)* [**breaking**] show the file changes agents make as events that open a highlighted diff ([#1042](https://github.com/nickderobertis/onepipeline-ui/pull/1042))

## [0.105.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.104.0...v0.105.0) - 2027-01-01

### Added

- *(deps)* [**breaking**] link the engine that delivers an answer to any live run of its project ([#1039](https://github.com/nickderobertis/onepipeline-ui/pull/1039))

## [0.104.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.103.2...v0.104.0) - 2027-01-01

### Fixed

- *(deps)* [**breaking**] link the engine and plan store that read spike reports as documents ([#1037](https://github.com/nickderobertis/onepipeline-ui/pull/1037))

## [0.103.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.103.1...v0.103.2) - 2026-12-31

### Fixed

- *(dag-ui)* draw the agent's turns and tool calls at their recorded times in the conversation drawer ([#1033](https://github.com/nickderobertis/onepipeline-ui/pull/1033))

## [0.103.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.103.0...v0.103.1) - 2026-12-31

### Fixed

- *(dag-ui)* list every event oldest first, and show a lost or restored connection as a toast ([#1029](https://github.com/nickderobertis/onepipeline-ui/pull/1029))

## [0.103.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.6...v0.103.0) - 2026-12-31

### Added

- *(dag-ui)* [**breaking**] show the run a step launched, on the step and nested in the navigation ([#1030](https://github.com/nickderobertis/onepipeline-ui/pull/1030))

## [0.102.6](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.5...v0.102.6) - 2026-12-31

### Added

- *(dag-ui)* redesign the channel message drawer so it reads at a glance ([#1027](https://github.com/nickderobertis/onepipeline-ui/pull/1027))

## [0.102.5](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.4...v0.102.5) - 2026-12-29

### Added

- *(dag-ui)* open commits from budget charts, read values at a cursor and choose the expected range's confidence ([#1012](https://github.com/nickderobertis/onepipeline-ui/pull/1012))

### Fixed

- *(dag-ui-e2e)* make the read-latency journeys settle in the budgets job ([#1015](https://github.com/nickderobertis/onepipeline-ui/pull/1015))
- *(dag-ui-e2e)* make the budget page, node tab and first-answer tests settle every run ([#1014](https://github.com/nickderobertis/onepipeline-ui/pull/1014))

## [0.102.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.3...v0.102.4) - 2026-12-28

### Performance

- *(ci)* compile one onevcs and no jemalloc in test-linux ([#1009](https://github.com/nickderobertis/onepipeline-ui/pull/1009))

## [0.102.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.2...v0.102.3) - 2026-12-28

### Performance

- *(ci)* fit the Linux tests in 36 minutes without a build cache and restore that limit ([#988](https://github.com/nickderobertis/onepipeline-ui/pull/988))

## [0.102.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.1...v0.102.2) - 2026-12-28

### Added

- *(deps)* link the engine release that adds the held-send event and preserves released sealed retries ([#1005](https://github.com/nickderobertis/onepipeline-ui/pull/1005))

## [0.102.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.102.0...v0.102.1) - 2026-12-28

### Added

- *(dag-ui)* show the rules, results and rule history of every llmlint run above its transcript ([#993](https://github.com/nickderobertis/onepipeline-ui/pull/993))

## [0.102.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.101.0...v0.102.0) - 2026-12-27

### Added

- *(dag-ui)* [**breaking**] show what each node and run did to budgets, with the full budget history beside it ([#985](https://github.com/nickderobertis/onepipeline-ui/pull/985))

## [0.101.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.100.0...v0.101.0) - 2026-12-16

### Added

- *(dag-ui)* keep a project's runs under its row, marked by kind colour, with plan outputs on its page ([#973](https://github.com/nickderobertis/onepipeline-ui/pull/973))

### Fixed

- *(deps)* [**breaking**] announce the public API follows onepipeline's =0.135.1, and read a node's timeline to its close ([#975](https://github.com/nickderobertis/onepipeline-ui/pull/975))

## [0.100.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.99.0...v0.100.0) - 2026-12-12

### Added

- *(dag-ui)* [**breaking**] link each plan task's skills on its node to the SKILL.md its worker received ([#971](https://github.com/nickderobertis/onepipeline-ui/pull/971))

## [0.99.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.98.0...v0.99.0) - 2026-12-12

### Fixed

- *(deps)* [**breaking**] link the engine that reads each check execution once and copies only a write's own human task ([#969](https://github.com/nickderobertis/onepipeline-ui/pull/969))

## [0.98.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.97.0...v0.98.0) - 2026-12-10

### Added

- *(dag-ui)* [**breaking**] link the engine that seals confidentiality domains, and label each node's domain with its activity shape ([#963](https://github.com/nickderobertis/onepipeline-ui/pull/963))

## [0.97.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.96.0...v0.97.0) - 2026-12-09

### Fixed

- *(deps)* [**breaking**] link the engine whose approval items list and reopen after attestation ([#960](https://github.com/nickderobertis/onepipeline-ui/pull/960))

## [0.96.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.95.2...v0.96.0) - 2026-12-08

### Fixed

- *(deps)* [**breaking**] link the engine whose plan nodes name the skills their worker must use ([#958](https://github.com/nickderobertis/onepipeline-ui/pull/958))
- *(deps)* record what onepipeline 0.124.1 brings, and keep the status-word journey within its time ([#931](https://github.com/nickderobertis/onepipeline-ui/pull/931))

## [0.95.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.95.1...v0.95.2) - 2026-12-03

### Performance

- *(dag-ui)* cut the conversation drawer's opening cost so its journeys pass under load ([#928](https://github.com/nickderobertis/onepipeline-ui/pull/928))

## [0.95.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.95.0...v0.95.1) - 2026-12-02

### Fixed

- *(dag-ui-e2e)* remove the causes of two intermittent browser journey failures ([#925](https://github.com/nickderobertis/onepipeline-ui/pull/925))

## [0.95.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.94.1...v0.95.0) - 2026-12-01

### Fixed

- *(deps)* [**breaking**] link onepipeline 0.124.0, whose relaunched plans rework their drafts in place ([#922](https://github.com/nickderobertis/onepipeline-ui/pull/922))

## [0.94.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.94.0...v0.94.1) - 2026-12-01

### Added

- *(dag-ui)* adopt readable tool calls from the conversation package and align every timeline chart ([#911](https://github.com/nickderobertis/onepipeline-ui/pull/911))

## [0.94.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.93.0...v0.94.0) - 2026-12-01

### Added

- *(dag-ui)* put each launching session at the top of the sidebar and open its conversation ([#912](https://github.com/nickderobertis/onepipeline-ui/pull/912))
- *(dag-ui)* serve and link judge turns, group events by turn with the judge's own events, and fix drawer and run badge ([#902](https://github.com/nickderobertis/onepipeline-ui/pull/902))

### Fixed

- *(deps)* [**breaking**] announce that the read API surface follows onepipeline 0.123.1 ([#915](https://github.com/nickderobertis/onepipeline-ui/pull/915))

## [0.93.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.92.0...v0.93.0) - 2026-11-30

### Fixed

- *(deps)* [**breaking**] link the engine whose task criteria name their verifier ([#905](https://github.com/nickderobertis/onepipeline-ui/pull/905))

## [0.92.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.91.0...v0.92.0) - 2026-11-27

### Fixed

- *(deps)* [**breaking**] link the engine and store that convert every details block and carry the in-review status ([#897](https://github.com/nickderobertis/onepipeline-ui/pull/897))

## [0.91.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.90.1...v0.91.0) - 2026-11-25

### Fixed

- *(tests)* make the DAG view's conversation and transcript journeys deterministic ([#894](https://github.com/nickderobertis/onepipeline-ui/pull/894))
- *(deps)* [**breaking**] link the engine that owes no watch on a run waiting only on a person ([#891](https://github.com/nickderobertis/onepipeline-ui/pull/891))

## [0.90.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.90.0...v0.90.1) - 2026-11-24

### Fixed

- *(deps)* link the engine whose onevcs waits out a host rate limit ([#887](https://github.com/nickderobertis/onepipeline-ui/pull/887))

## [0.90.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.89.1...v0.90.0) - 2026-11-24

### Fixed

- *(deps)* [**breaking**] announce that the read API's surface follows onepipeline 0.119.0 ([#885](https://github.com/nickderobertis/onepipeline-ui/pull/885))
- *(deps)* link the engine that tells a redone node which dependencies changed ([#883](https://github.com/nickderobertis/onepipeline-ui/pull/883))

## [0.89.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.89.0...v0.89.1) - 2026-11-23

### Added

- *(dag-ui)* open every conversation event straight into its conversation at its own highlighted item ([#876](https://github.com/nickderobertis/onepipeline-ui/pull/876))

### Fixed

- *(deps)* link the engine that lets a node landing nothing depend on a kept spike ([#878](https://github.com/nickderobertis/onepipeline-ui/pull/878))

## [0.89.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.88.1...v0.89.0) - 2026-11-22

### Fixed

- *(deps)* [**breaking**] link the engine whose plan store closes duplicates, reads quota and lists only open board items ([#874](https://github.com/nickderobertis/onepipeline-ui/pull/874))

## [0.88.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.88.0...v0.88.1) - 2026-11-22

### Fixed

- *(deps)* link the engine whose onetaskgraph copies a board without a request per task ([#871](https://github.com/nickderobertis/onepipeline-ui/pull/871))

## [0.88.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.87.2...v0.88.0) - 2026-11-21

### Fixed

- *(deps)* [**breaking**] link the engine whose run-end hook fires for a settle after its driver exited ([#867](https://github.com/nickderobertis/onepipeline-ui/pull/867))

## [0.87.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.87.1...v0.87.2) - 2026-11-21

### Fixed

- *(deps)* link the engine and store whose Linear batch reads accept issue keys ([#860](https://github.com/nickderobertis/onepipeline-ui/pull/860))

## [0.87.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.87.0...v0.87.1) - 2026-11-21

### Added

- *(dag-ui)* open conversation items at the item, hover readings everywhere, refused edits as one-line events ([#851](https://github.com/nickderobertis/onepipeline-ui/pull/851))

## [0.87.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.86.0...v0.87.0) - 2026-11-21

### Added

- *(action-items)* [**breaking**] show expired items, and retire them on an open page without a reload ([#856](https://github.com/nickderobertis/onepipeline-ui/pull/856))

## [0.86.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.85.2...v0.86.0) - 2026-11-21

### Fixed

- *(deps)* [**breaking**] state that the read API's surface follows onepipeline 0.116 ([#854](https://github.com/nickderobertis/onepipeline-ui/pull/854))
- *(deps)* link the engine whose plan verbs filter checks and override copied metadata ([#850](https://github.com/nickderobertis/onepipeline-ui/pull/850))

## [0.85.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.85.1...v0.85.2) - 2026-11-21

### Added

- *(action-items)* sort oldest first, show when each item was raised, and give every action visible, proven feedback ([#848](https://github.com/nickderobertis/onepipeline-ui/pull/848))

## [0.85.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.85.0...v0.85.1) - 2026-11-20

### Fixed

- *(deps)* link the engine and store that keep Linear metadata in a collapsed block ([#845](https://github.com/nickderobertis/onepipeline-ui/pull/845))

## [0.85.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.84.1...v0.85.0) - 2026-11-20

### Fixed

- *(dag-ui)* page history for every span the timeline draws, and open each event in one view ([#844](https://github.com/nickderobertis/onepipeline-ui/pull/844))
- *(deps)* [**breaking**] link the engine and plan store whose project graph names each task's location ([#841](https://github.com/nickderobertis/onepipeline-ui/pull/841))

## [0.84.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.84.0...v0.84.1) - 2026-11-19

### Added

- *(dag-ui)* node timelines that always finish loading, and transcripts in recorded order ([#832](https://github.com/nickderobertis/onepipeline-ui/pull/832))

## [0.84.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.6...v0.84.0) - 2026-11-18

### Fixed

- *(deps)* [**breaking**] state that the read API's surface follows onepipeline 0.114 ([#827](https://github.com/nickderobertis/onepipeline-ui/pull/827))
- *(deps)* link the engine whose node guard can settle a node as not needed ([#825](https://github.com/nickderobertis/onepipeline-ui/pull/825))

## [0.83.6](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.5...v0.83.6) - 2026-11-18

### Fixed

- *(deps)* link the engine that re-runs a settled node with --redo ([#821](https://github.com/nickderobertis/onepipeline-ui/pull/821))

## [0.83.5](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.4...v0.83.5) - 2026-11-17

### Added

- *(dag-ui)* a cleaner run page, readable cards and links, and answerable question cards ([#818](https://github.com/nickderobertis/onepipeline-ui/pull/818))

## [0.83.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.3...v0.83.4) - 2026-11-17

### Fixed

- *(deps)* link the engine whose engineer persona proves one-off work once ([#812](https://github.com/nickderobertis/onepipeline-ui/pull/812))

## [0.83.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.2...v0.83.3) - 2026-11-16

### Fixed

- *(deps)* link the engine whose warm host-wide unpublished read answers in under a second ([#807](https://github.com/nickderobertis/onepipeline-ui/pull/807))

## [0.83.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.1...v0.83.2) - 2026-11-15

### Fixed

- *(deps)* link the engine and plan store whose attestations survive a copy ([#800](https://github.com/nickderobertis/onepipeline-ui/pull/800))

## [0.83.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.83.0...v0.83.1) - 2026-11-15

### Fixed

- *(api)* keep the server answering while a run's timeline is built ([#798](https://github.com/nickderobertis/onepipeline-ui/pull/798))

## [0.83.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.82.1...v0.83.0) - 2026-11-14

### Fixed

- *(deps)* [**breaking**] link the engine whose plan store projects lists and maps onto board fields ([#799](https://github.com/nickderobertis/onepipeline-ui/pull/799))

### Performance

- *(api)* open every large run's Overall first screen in under a second ([#791](https://github.com/nickderobertis/onepipeline-ui/pull/791))

## [0.82.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.82.0...v0.82.1) - 2026-11-14

### Fixed

- *(dag-ui-e2e)* hold the large-run and action-items journeys within their limits on a loaded CI runner ([#792](https://github.com/nickderobertis/onepipeline-ui/pull/792))

## [0.82.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.81.2...v0.82.0) - 2026-11-14

### Fixed

- *(deps)* [**breaking**] link the engine and onevcs that read a repository's declared publication policy ([#786](https://github.com/nickderobertis/onepipeline-ui/pull/786))

### Performance

- *(api)* [**breaking**] open a large run's first screen in under a second ([#782](https://github.com/nickderobertis/onepipeline-ui/pull/782))

## [0.81.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.81.1...v0.81.2) - 2026-11-13

### Added

- *(deps)* link the engine and plan store that run command steps ([#778](https://github.com/nickderobertis/onepipeline-ui/pull/778))

## [0.81.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.81.0...v0.81.1) - 2026-11-13

### Fixed

- *(deps)* link the engine whose warm host-wide unpublished read re-derives nothing ([#749](https://github.com/nickderobertis/onepipeline-ui/pull/749))

## [0.81.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.80.2...v0.81.0) - 2026-11-12

### Added

- [**breaking**] record what a person submits in the browser as the user's and show who made each ruling ([#762](https://github.com/nickderobertis/onepipeline-ui/pull/762))

## [0.80.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.80.1...v0.80.2) - 2026-11-12

### Fixed

- *(dag-ui)* show loaded history, accept dispatch spans with no id, and open off-graph node links ([#748](https://github.com/nickderobertis/onepipeline-ui/pull/748))

## [0.80.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.80.0...v0.80.1) - 2026-11-12

### Performance

- *(ci)* hold the large-run budgets on pull requests within the existing CI limits ([#746](https://github.com/nickderobertis/onepipeline-ui/pull/746))

## [0.80.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.79.0...v0.80.0) - 2026-11-12

### Added

- *(deps)* [**breaking**] link the engine that translates expandable blocks on copy ([#742](https://github.com/nickderobertis/onepipeline-ui/pull/742))

## [0.79.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.78.0...v0.79.0) - 2026-11-11

### Added

- [**breaking**] open a large run in under a second, loading the rest progressively ([#725](https://github.com/nickderobertis/onepipeline-ui/pull/725))

### Fixed

- *(deps)* [**breaking**] link the engine whose bus has no validators ([#739](https://github.com/nickderobertis/onepipeline-ui/pull/739))
- *(deps)* [**breaking**] link the engine whose unpublished reads answer in a second ([#735](https://github.com/nickderobertis/onepipeline-ui/pull/735))

## [0.78.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.77.0...v0.78.0) - 2026-11-11

### Fixed

- *(release)* [**breaking**] let a release be cut when the v0.77.0 baseline no longer builds ([#731](https://github.com/nickderobertis/onepipeline-ui/pull/731))
- *(deps)* link the engine that links oneagentgraph 0.11.4 ([#729](https://github.com/nickderobertis/onepipeline-ui/pull/729))

## [0.77.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.76.0...v0.77.0) - 2026-11-10

### Fixed

- *(deps)* [**breaking**] link the engine whose observer graph follows the run journal ([#723](https://github.com/nickderobertis/onepipeline-ui/pull/723))

## [0.76.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.75.0...v0.76.0) - 2026-11-10

### Added

- *(dag-ui)* [**breaking**] answer questions by choice or in your own words, and send several answers at once ([#714](https://github.com/nickderobertis/onepipeline-ui/pull/714))

## [0.75.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.74.0...v0.75.0) - 2026-11-09

### Fixed

- *(deps)* [**breaking**] link the engine that runs the bus's message hooks ([#719](https://github.com/nickderobertis/onepipeline-ui/pull/719))

## [0.74.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.73.0...v0.74.0) - 2026-11-09

### Fixed

- *(deps)* [**breaking**] link the engine that shows a failed worktree provisioning ([#717](https://github.com/nickderobertis/onepipeline-ui/pull/717))

## [0.73.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.72.0...v0.73.0) - 2026-11-09

### Fixed

- *(deps)* [**breaking**] link the engine that finds earlier Linear counterparts ([#709](https://github.com/nickderobertis/onepipeline-ui/pull/709))

## [0.72.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.71.0...v0.72.0) - 2026-11-09

### Added

- *(dag-ui)* [**breaking**] action item cards, grouping, one-click undoable resolve, and shared task rendering ([#690](https://github.com/nickderobertis/onepipeline-ui/pull/690))

## [0.71.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.70.3...v0.71.0) - 2026-11-09

### Fixed

- *(deps)* link the engine that copies reference-style links to Linear inline ([#689](https://github.com/nickderobertis/onepipeline-ui/pull/689))
- *(deps)* [**breaking**] link the engine whose plan store screens narrow writes without extra reads ([#703](https://github.com/nickderobertis/onepipeline-ui/pull/703))

## [0.70.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.70.2...v0.70.3) - 2026-11-08

### Added

- *(dag-ui)* structured navigation, separate update settings per area, and one run-kind dropdown ([#686](https://github.com/nickderobertis/onepipeline-ui/pull/686))

## [0.70.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.70.1...v0.70.2) - 2026-11-07

### Added

- push action-item changes to the Action items page ([#674](https://github.com/nickderobertis/onepipeline-ui/pull/674))

## [0.70.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.70.0...v0.70.1) - 2026-11-07

### Fixed

- *(ci)* put real numbers in the onepipeline-ui budget report ([#676](https://github.com/nickderobertis/onepipeline-ui/pull/676))

## [0.70.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.69.0...v0.70.0) - 2026-11-07

### Fixed

- *(deps)* [**breaking**] state that the read API's surface follows the linked onepipeline release ([#678](https://github.com/nickderobertis/onepipeline-ui/pull/678))
- *(deps)* link the engine that rewrites private-destination reference links ([#675](https://github.com/nickderobertis/onepipeline-ui/pull/675))

## [0.69.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.68.1...v0.69.0) - 2026-11-06

### Fixed

- *(deps)* [**breaking**] link the engine that keeps copied design-document references working ([#651](https://github.com/nickderobertis/onepipeline-ui/pull/651))

## [0.68.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.68.0...v0.68.1) - 2026-11-06

### Fixed

- *(deps)* link the engine that keeps copied private-source section links ([#647](https://github.com/nickderobertis/onepipeline-ui/pull/647))

## [0.68.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.67.0...v0.68.0) - 2026-11-05

### Added

- *(deps)* [**breaking**] link the engine whose plan-store writes rewrite declared private terms ([#642](https://github.com/nickderobertis/onepipeline-ui/pull/642))

## [0.67.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.66.1...v0.67.0) - 2026-11-05

### Added

- mark each check required or not and show attention events ([#615](https://github.com/nickderobertis/onepipeline-ui/pull/615))

### Fixed

- *(deps)* [**breaking**] link the engine whose exports carry every file ([#621](https://github.com/nickderobertis/onepipeline-ui/pull/621))

## [0.66.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.66.0...v0.66.1) - 2026-11-04

### Fixed

- make browser human items visible and actionable host-wide ([#610](https://github.com/nickderobertis/onepipeline-ui/pull/610))

## [0.66.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.65.4...v0.66.0) - 2026-11-03

### Fixed

- *(deps)* [**breaking**] link the onepipeline engine that lands section links on their headings ([#606](https://github.com/nickderobertis/onepipeline-ui/pull/606))

## [0.65.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.65.3...v0.65.4) - 2026-11-03

### Fixed

- *(deps)* link the engine and plan store that create new Linear projects again ([#604](https://github.com/nickderobertis/onepipeline-ui/pull/604))

## [0.65.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.65.2...v0.65.3) - 2026-11-03

### Fixed

- *(deps)* link the engine that reads a plan from its own source ([#594](https://github.com/nickderobertis/onepipeline-ui/pull/594))

## [0.65.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.65.1...v0.65.2) - 2026-11-02

### Fixed

- *(test)* stop the e2e fixture server's port race and a Windows live-test timeout ([#581](https://github.com/nickderobertis/onepipeline-ui/pull/581))

## [0.65.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.65.0...v0.65.1) - 2026-11-02

### Fixed

- *(deps)* update pulldown-cmark to 0.13.6 for RUSTSEC-2026-0433 ([#576](https://github.com/nickderobertis/onepipeline-ui/pull/576))

## [0.65.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.64.0...v0.65.0) - 2026-11-02

### Fixed

- *(deps)* [**breaking**] announce that the crate's surface follows the onepipeline 0.98 engine ([#572](https://github.com/nickderobertis/onepipeline-ui/pull/572))
- *(deps)* link the engine that projects plan items and summarizes the item report ([#570](https://github.com/nickderobertis/onepipeline-ui/pull/570))

## [0.64.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.63.0...v0.64.0) - 2026-11-01

### Added

- *(deps)* [**breaking**] link the engine whose plan store makes a create safe to retry ([#563](https://github.com/nickderobertis/onepipeline-ui/pull/563))

## [0.62.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.62.0...v0.62.1) - 2026-10-30

### Fixed

- *(deps)* link the engine whose plan store re-copies unchanged Linear plans with no write ([#553](https://github.com/nickderobertis/onepipeline-ui/pull/553))

## [0.62.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.61.0...v0.62.0) - 2026-10-30

### Added

- [**breaking**] add a separate human action items view ([#547](https://github.com/nickderobertis/onepipeline-ui/pull/547))

## [0.61.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.60.0...v0.61.0) - 2026-10-30

### Fixed

- *(deps)* link the engine whose observer keeps a stopped turn from reading as lost ([#549](https://github.com/nickderobertis/onepipeline-ui/pull/549))
- *(deps)* [**breaking**] link the engine whose store lets a private GitHub home hold public tasks ([#546](https://github.com/nickderobertis/onepipeline-ui/pull/546))

## [0.60.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.59.1...v0.60.0) - 2026-10-30

### Fixed

- *(deps)* [**breaking**] link the engine whose onevcs never refuses a removal at the public boundary ([#545](https://github.com/nickderobertis/onepipeline-ui/pull/545))

## [0.59.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.59.0...v0.59.1) - 2026-10-29

### Fixed

- *(deps)* link the engine carrying the plan store and launcher fixes ([#541](https://github.com/nickderobertis/onepipeline-ui/pull/541))

## [0.59.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.58.1...v0.59.0) - 2026-10-27

### Performance

- *(deps)* [**breaking**] link the engine whose store batches private-source copies ([#531](https://github.com/nickderobertis/onepipeline-ui/pull/531))

## [0.58.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.58.0...v0.58.1) - 2026-10-27

### Fixed

- *(npm)* make the npm-installed onepipeline-api command become the read API process instead of running it as a child ([#528](https://github.com/nickderobertis/onepipeline-ui/pull/528))

## [0.58.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.57.0...v0.58.0) - 2026-10-27

### Added

- *(deps)* [**breaking**] link the engine that ships its SBOM on npm, and ship the read API's SBOM in every npm platform package ([#524](https://github.com/nickderobertis/onepipeline-ui/pull/524))

## [0.57.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.56.0...v0.57.0) - 2026-10-27

### Added

- *(deps)* [**breaking**] link the engine that holds a local-direct landing for its release, and show nodes held for one ([#521](https://github.com/nickderobertis/onepipeline-ui/pull/521))

## [0.56.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.55.0...v0.56.0) - 2026-10-27

### Fixed

- *(deps)* [**breaking**] link the engine whose driver stays responsive however large its journal grows ([#522](https://github.com/nickderobertis/onepipeline-ui/pull/522))
- *(deps)* link the engine whose plan store carries an id-only anchor into a public projection ([#516](https://github.com/nickderobertis/onepipeline-ui/pull/516))

## [0.55.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.54.0...v0.55.0) - 2026-10-26

### Fixed

- *(deps)* [**breaking**] link the engine that keeps every run's observer monitor on its own config ([#513](https://github.com/nickderobertis/onepipeline-ui/pull/513))

## [0.54.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.53.1...v0.54.0) - 2026-10-25

### Fixed

- *(deps)* [**breaking**] link the engine whose private-term check honours a host's public phrases ([#511](https://github.com/nickderobertis/onepipeline-ui/pull/511))

## [0.53.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.53.0...v0.53.1) - 2026-10-25

### Fixed

- *(deps)* link the engine that ends a run's observer judge command when the run ends ([#508](https://github.com/nickderobertis/onepipeline-ui/pull/508))

## [0.53.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.52.0...v0.53.0) - 2026-10-25

### Added

- [**breaking**] link the screened export coordination engine ([#489](https://github.com/nickderobertis/onepipeline-ui/pull/489))

## [0.52.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.51.0...v0.52.0) - 2026-10-25

### Added

- [**breaking**] link the engine that holds nodes only on trackers their edges name ([#465](https://github.com/nickderobertis/onepipeline-ui/pull/465))

## [0.51.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.50.0...v0.51.0) - 2026-10-24

### Added

- *(deps)* [**breaking**] show every conversation whole from its transcript, open it at any tool call, and time the timeline ([#457](https://github.com/nickderobertis/onepipeline-ui/pull/457))

### Fixed

- *(deps)* link the engine whose stop ends every turn a dispatch started ([#458](https://github.com/nickderobertis/onepipeline-ui/pull/458))

## [0.50.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.49.0...v0.50.0) - 2026-10-24

### Fixed

- *(deps)* [**breaking**] follow onepipeline 0.89.0's types in the read API's public surface ([#455](https://github.com/nickderobertis/onepipeline-ui/pull/455))
- *(deps)* link the engine that links the status-preserving plan store ([#453](https://github.com/nickderobertis/onepipeline-ui/pull/453))

## [0.49.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.48.1...v0.49.0) - 2026-10-24

### Added

- *(deps)* [**breaking**] link the engine that skips withdrawn tasks and carries live-added images ([#446](https://github.com/nickderobertis/onepipeline-ui/pull/446))

### Performance

- keep the Observatory current from pushed changes instead of refetching ([#444](https://github.com/nickderobertis/onepipeline-ui/pull/444))

## [0.48.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.48.0...v0.48.1) - 2026-10-23

### Fixed

- *(test)* capture the Graph view only once its edges are drawn ([#443](https://github.com/nickderobertis/onepipeline-ui/pull/443))

## [0.48.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.47.0...v0.48.0) - 2026-10-23

### Performance

- *(deps)* [**breaking**] link the engine whose plan store approves in fewer calls ([#441](https://github.com/nickderobertis/onepipeline-ui/pull/441))

## [0.47.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.46.0...v0.47.0) - 2026-10-23

### Added

- *(deps)* [**breaking**] one project-centric navigation with run kinds and a Host page ([#432](https://github.com/nickderobertis/onepipeline-ui/pull/432))

### Fixed

- serve the recorded agent role for observer-graph sessions ([#436](https://github.com/nickderobertis/onepipeline-ui/pull/436))

## [0.46.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.45.2...v0.46.0) - 2026-10-22

### Added

- [**breaking**] link onepipeline with pooled server cleanup ([#431](https://github.com/nickderobertis/onepipeline-ui/pull/431))

### Fixed

- make the shutdown dialog test and recorded-run screenshots deterministic ([#434](https://github.com/nickderobertis/onepipeline-ui/pull/434))

## [0.45.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.45.1...v0.45.2) - 2026-10-22

### Added

- one Remote tab with a per-check table, and a paired one-line channel ([#428](https://github.com/nickderobertis/onepipeline-ui/pull/428))

## [0.45.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.45.0...v0.45.1) - 2026-10-22

### Fixed

- place every timeline event and span where its own records put it ([#426](https://github.com/nickderobertis/onepipeline-ui/pull/426))

## [0.45.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.44.0...v0.45.0) - 2026-10-22

### Added

- [**breaking**] remove watch, adopt and owner-scoped shutdown from the Observatory and its read API ([#425](https://github.com/nickderobertis/onepipeline-ui/pull/425))
- *(deps)* [**breaking**] link the engine whose plan store verifies Linear copies and homes private plans privately ([#422](https://github.com/nickderobertis/onepipeline-ui/pull/422))

## [0.44.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.43.1...v0.44.0) - 2026-10-21

### Performance

- *(deps)* [**breaking**] link the engine whose plan store copies faster ([#411](https://github.com/nickderobertis/onepipeline-ui/pull/411))

## [0.43.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.43.0...v0.43.1) - 2026-10-21

### Fixed

- *(ci)* finish the Linux test job reliably inside its time limit ([#409](https://github.com/nickderobertis/onepipeline-ui/pull/409))

## [0.43.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.42.0...v0.43.0) - 2026-10-20

### Added

- *(deps)* [**breaking**] link the engine whose manager notes interrupt live turns ([#405](https://github.com/nickderobertis/onepipeline-ui/pull/405))

### Fixed

- *(release)* finish a re-run whose earlier attempt already published ([#403](https://github.com/nickderobertis/onepipeline-ui/pull/403))

## [0.42.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.41.2...v0.42.0) - 2026-10-20

### Added

- *(deps)* [**breaking**] link the engine that marks a plan's home done when its run settles ([#400](https://github.com/nickderobertis/onepipeline-ui/pull/400))

## [0.41.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.41.1...v0.41.2) - 2026-10-20

### Added

- *(release)* build, publish and verify linux-arm64 again as a sixth release job ([#390](https://github.com/nickderobertis/onepipeline-ui/pull/390))

### Fixed

- *(release)* wait for wheels and npm packages a registry has not listed yet ([#391](https://github.com/nickderobertis/onepipeline-ui/pull/391))
- *(deps)* link the engine release carrying this plan's fixes ([#388](https://github.com/nickderobertis/onepipeline-ui/pull/388))

## [0.41.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.41.0...v0.41.1) - 2026-10-20

### Added

- relay publication-resumed and serve a continued rework through every route ([#386](https://github.com/nickderobertis/onepipeline-ui/pull/386))

## [0.41.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.40.2...v0.41.0) - 2026-10-20

### Added

- *(deps)* [**breaking**] link the engine that moves landed issues to done ([#384](https://github.com/nickderobertis/onepipeline-ui/pull/384))

## [0.40.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.40.0...v0.40.1) - 2026-10-19

### Fixed

- *(release)* publish and verify the npm package on every platform ([#379](https://github.com/nickderobertis/onepipeline-ui/pull/379))

## [0.40.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.39.0...v0.40.0) - 2026-10-19

### Added

- *(deps)* [**breaking**] link the engine that stacks, reworks and continues review drafts ([#371](https://github.com/nickderobertis/onepipeline-ui/pull/371))

### Fixed

- *(deps)* link the engine whose harness core launches Codex with plugins off ([#369](https://github.com/nickderobertis/onepipeline-ui/pull/369))

## [0.39.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.38.1...v0.39.0) - 2026-10-18

### Added

- *(deps)* [**breaking**] link the engine and sibling releases that read YAML with serde-saphyr ([#360](https://github.com/nickderobertis/onepipeline-ui/pull/360))

## [0.38.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.37.0...v0.38.0) - 2026-10-16

### Added

- *(deps)* [**breaking**] link the engine that copies a private source's documents ([#351](https://github.com/nickderobertis/onepipeline-ui/pull/351))

### Fixed

- *(deps)* adopt the engine that copies a private source's documents ([#348](https://github.com/nickderobertis/onepipeline-ui/pull/348))

## [0.37.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.36.1...v0.37.0) - 2026-10-16

### Added

- *(deps)* [**breaking**] link the engine with the extended source cache ([#345](https://github.com/nickderobertis/onepipeline-ui/pull/345))

## [0.36.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.36.0...v0.36.1) - 2026-10-15

### Fixed

- *(deps)* align the API with the generic test-word engine ([#339](https://github.com/nickderobertis/onepipeline-ui/pull/339))

## [0.36.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.35.0...v0.36.0) - 2026-10-15

### Added

- *(deps)* [**breaking**] link the engine with supervised manager landings ([#337](https://github.com/nickderobertis/onepipeline-ui/pull/337))

## [0.35.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.34.1...v0.35.0) - 2026-10-14

### Added

- *(deps)* [**breaking**] link the engine whose boundary roots its members ([#332](https://github.com/nickderobertis/onepipeline-ui/pull/332))

## [0.34.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.33.0...v0.34.0) - 2026-10-13

### Added

- *(deps)* [**breaking**] link the engine whose plan store carries comments and caches remote sources ([#320](https://github.com/nickderobertis/onepipeline-ui/pull/320))

## [0.33.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.32.0...v0.33.0) - 2026-10-13

### Fixed

- *(deps)* [**breaking**] link the engine whose onevcs retires a branch only on its own repository's merged change request ([#323](https://github.com/nickderobertis/onepipeline-ui/pull/323))
- *(contract)* say a draft is lifted early only when nothing runs on its head ([#319](https://github.com/nickderobertis/onepipeline-ui/pull/319))

## [0.32.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.31.1...v0.32.0) - 2026-10-13

### Added

- *(deps)* [**breaking**] link the engine that answers the unpublished verdict in its stop guard ([#321](https://github.com/nickderobertis/onepipeline-ui/pull/321))

## [0.31.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.31.0...v0.31.1) - 2026-10-13

### Fixed

- *(hooks)* remove CI-duplicated pre-push checks ([#316](https://github.com/nickderobertis/onepipeline-ui/pull/316))

## [0.31.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.30.1...v0.31.0) - 2026-10-12

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.69's types ([#313](https://github.com/nickderobertis/onepipeline-ui/pull/313))

### Fixed

- *(deps)* link the engine whose host view reads only live runs ([#311](https://github.com/nickderobertis/onepipeline-ui/pull/311))

## [0.30.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.30.0...v0.30.1) - 2026-10-12

### Added

- *(deps)* link the engine that settles an armed publication ([#297](https://github.com/nickderobertis/onepipeline-ui/pull/297))

## [0.30.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.29.0...v0.30.0) - 2026-10-12

### Added

- [**breaking**] follow onepipeline 0.68's public surface in the API crate ([#296](https://github.com/nickderobertis/onepipeline-ui/pull/296))
- adopt boundary engine in the API binary ([#294](https://github.com/nickderobertis/onepipeline-ui/pull/294))

## [0.29.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.28.0...v0.29.0) - 2026-10-11

### Added

- *(deps)* [**breaking**] announce that the surface follows onepipeline 0.66's types ([#291](https://github.com/nickderobertis/onepipeline-ui/pull/291))
- *(deps)* link the engine that holds a session for a live launch flow ([#289](https://github.com/nickderobertis/onepipeline-ui/pull/289))

## [0.28.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.27.0...v0.28.0) - 2026-10-11

### Added

- *(deps)* [**breaking**] link the engine whose plan store projects metadata onto board fields ([#282](https://github.com/nickderobertis/onepipeline-ui/pull/282))

## [0.27.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.6...v0.27.0) - 2026-10-11

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.64 ([#279](https://github.com/nickderobertis/onepipeline-ui/pull/279))
- *(deps)* link the engine carrying judge settings ([#277](https://github.com/nickderobertis/onepipeline-ui/pull/277))

## [0.26.6](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.5...v0.26.6) - 2026-10-10

### Added

- *(deps)* link the engine whose plan store prints a project's dependency graph ([#270](https://github.com/nickderobertis/onepipeline-ui/pull/270))

## [0.26.5](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.4...v0.26.5) - 2026-10-09

### Added

- *(deps)* link the engine that replays a dead driver's claimed commands ([#268](https://github.com/nickderobertis/onepipeline-ui/pull/268))

## [0.26.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.3...v0.26.4) - 2026-10-08

### Added

- *(deps)* link the engine whose plan store carries image assets ([#260](https://github.com/nickderobertis/onepipeline-ui/pull/260))

## [0.26.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.2...v0.26.3) - 2026-10-08

### Fixed

- *(build)* build the TypeScript packages with the workspace's own compiler on Windows ([#252](https://github.com/nickderobertis/onepipeline-ui/pull/252))

## [0.26.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.26.1...v0.26.2) - 2026-10-08

### Fixed

- *(deps)* link the engine and plan store that carry a reference's fragment through a copy ([#249](https://github.com/nickderobertis/onepipeline-ui/pull/249))

## [0.26.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.25.0...v0.26.0) - 2026-10-07

### Added

- *(deps)* [**breaking**] link the engine whose plan store maps statuses per item kind ([#242](https://github.com/nickderobertis/onepipeline-ui/pull/242))

## [0.25.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.24.1...v0.25.0) - 2026-10-07

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.62 ([#240](https://github.com/nickderobertis/onepipeline-ui/pull/240))

### Fixed

- *(deps)* link the engine letting a preserved node build on another ([#238](https://github.com/nickderobertis/onepipeline-ui/pull/238))

## [0.24.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.24.0...v0.24.1) - 2026-10-06

### Fixed

- *(deps)* link the engine that lets a waiting human approval be reparented ([#235](https://github.com/nickderobertis/onepipeline-ui/pull/235))

## [0.24.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.23.2...v0.24.0) - 2026-10-05

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.61 ([#225](https://github.com/nickderobertis/onepipeline-ui/pull/225))

### Fixed

- *(deps)* link the engine that preserves a node's branch and reports each change's cycle time ([#223](https://github.com/nickderobertis/onepipeline-ui/pull/223))

## [0.23.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.23.1...v0.23.2) - 2026-10-04

### Fixed

- *(deps)* link the engine that keeps a quiet driver driven ([#218](https://github.com/nickderobertis/onepipeline-ui/pull/218))

## [0.23.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.23.0...v0.23.1) - 2026-10-03

### Fixed

- *(deps)* link the engine release that reads a run's ending ([#213](https://github.com/nickderobertis/onepipeline-ui/pull/213))

## [0.23.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.22.4...v0.23.0) - 2026-10-03

### Fixed

- *(deps)* [**breaking**] follow the linked engine's surface across its incompatible versions ([#211](https://github.com/nickderobertis/onepipeline-ui/pull/211))
- *(deps)* link the engine that runs a plan across member projects ([#209](https://github.com/nickderobertis/onepipeline-ui/pull/209))

## [0.22.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.22.3...v0.22.4) - 2026-10-02

### Fixed

- *(deps)* link the engine that gives a correlated ruling to its question on a settled run ([#202](https://github.com/nickderobertis/onepipeline-ui/pull/202))

## [0.22.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.22.2...v0.22.3) - 2026-10-02

### Fixed

- *(deps)* link the engine that hands a merge conflict to its worker ([#201](https://github.com/nickderobertis/onepipeline-ui/pull/201))

## [0.22.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.22.1...v0.22.2) - 2026-10-02

### Fixed

- *(deps)* link the engine release whose store fetches only the search pages it needs ([#190](https://github.com/nickderobertis/onepipeline-ui/pull/190))

## [0.22.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.22.0...v0.22.1) - 2026-10-01

### Fixed

- *(adopt)* adopt a run after the server's own binary was replaced under it ([#193](https://github.com/nickderobertis/onepipeline-ui/pull/193))

## [0.22.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.21.1...v0.22.0) - 2026-10-01

### Added

- *(deps)* [**breaking**] link the engine whose change requests open as drafts and settle green team drafts as done ([#183](https://github.com/nickderobertis/onepipeline-ui/pull/183))

## [0.21.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.21.0...v0.21.1) - 2026-10-01

### Fixed

- *(deps)* link the engine release that holds a session's runs to a wake budget ([#175](https://github.com/nickderobertis/onepipeline-ui/pull/175))

## [0.21.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.20.0...v0.21.0) - 2026-10-01

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.56 ([#173](https://github.com/nickderobertis/onepipeline-ui/pull/173))
- *(deps)* link the engine whose template layers extend the layer below ([#170](https://github.com/nickderobertis/onepipeline-ui/pull/170))

### Fixed

- *(history)* serve a session without opening the history store around it ([#169](https://github.com/nickderobertis/onepipeline-ui/pull/169))

## [0.20.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.19.0...v0.20.0) - 2026-10-01

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.55 ([#163](https://github.com/nickderobertis/onepipeline-ui/pull/163))
- *(deps)* adopt the onepipeline engine with layered oneharness config and message events ([#160](https://github.com/nickderobertis/onepipeline-ui/pull/160))

## [0.19.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.18.1...v0.19.0) - 2026-09-30

### Fixed

- *(deps)* [**breaking**] link the engine whose retirement pass reuses verdicts ([#157](https://github.com/nickderobertis/onepipeline-ui/pull/157))

## [0.18.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.18.0...v0.18.1) - 2026-09-30

### Added

- *(deps)* link the engine release whose store searches boards natively and follows copy links ([#155](https://github.com/nickderobertis/onepipeline-ui/pull/155))

## [0.18.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.17.1...v0.18.0) - 2026-09-29

### Added

- *(deps)* [**breaking**] link the engine whose copied tasks get destination-scoped ids ([#145](https://github.com/nickderobertis/onepipeline-ui/pull/145))
- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.53 ([#151](https://github.com/nickderobertis/onepipeline-ui/pull/151))
- *(deps)* link the engine release carrying status --no-providers and watch --log ([#143](https://github.com/nickderobertis/onepipeline-ui/pull/143))

## [0.17.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.17.0...v0.17.1) - 2026-09-28

### Added

- *(deps)* link the engine release whose write-back writes only what changed ([#135](https://github.com/nickderobertis/onepipeline-ui/pull/135))

## [0.17.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.16.1...v0.17.0) - 2026-09-28

### Added

- *(deps)* [**breaking**] announce that the public surface follows onepipeline 0.52 ([#130](https://github.com/nickderobertis/onepipeline-ui/pull/130))
- *(deps)* link the engine release carrying task templates ([#129](https://github.com/nickderobertis/onepipeline-ui/pull/129))

## [0.16.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.16.0...v0.16.1) - 2026-09-28

### Fixed

- *(release)* build the Linux wheels now that the engine brings vendored OpenSSL ([#127](https://github.com/nickderobertis/onepipeline-ui/pull/127))

## [0.16.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.15.0...v0.16.0) - 2026-09-28

### Added

- *(deps)* [**breaking**] announce the move to onepipeline 0.51.0 as the break it is ([#124](https://github.com/nickderobertis/onepipeline-ui/pull/124))
- *(deps)* link the engine that reads its plans through the linked onetaskgraph crates ([#123](https://github.com/nickderobertis/onepipeline-ui/pull/123))

## [0.15.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.14.0...v0.15.0) - 2026-09-27

### Added

- *(deps)* [**breaking**] adopt the engine that names a node's branch from a template ([#119](https://github.com/nickderobertis/onepipeline-ui/pull/119))

## [0.14.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.13.0...v0.14.0) - 2026-09-26

### Added

- *(deps)* [**breaking**] announce the break linking onepipeline 0.47.0 makes ([#115](https://github.com/nickderobertis/onepipeline-ui/pull/115))
- *(deps)* relink the read API for live graph overrides ([#113](https://github.com/nickderobertis/onepipeline-ui/pull/113))

## [0.13.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.12.1...v0.13.0) - 2026-09-25

### Added

- *(api)* [**breaking**] this crate's surface follows onepipeline's exact pin ([#108](https://github.com/nickderobertis/onepipeline-ui/pull/108))

### Fixed

- *(deps)* link the engine and bus releases without the agent crate ([#106](https://github.com/nickderobertis/onepipeline-ui/pull/106))

## [0.12.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.12.0...v0.12.1) - 2026-09-23

### Documentation

- *(visual)* adopt the screencomp gate and lead the README with the Observatory ([#96](https://github.com/nickderobertis/onepipeline-ui/pull/96))

## [0.12.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.11.2...v0.12.0) - 2026-09-23

### Added

- *(deps)* [**breaking**] announce the break linking onepipeline 0.44.2 makes ([#93](https://github.com/nickderobertis/onepipeline-ui/pull/93))
- *(deps)* link the engine that resolves an extends chain ([#91](https://github.com/nickderobertis/onepipeline-ui/pull/91))

## [0.11.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.11.1...v0.11.2) - 2026-09-21

### Added

- *(shutdown)* shut down a run, this session's runs, or the host, behind a confirm ([#83](https://github.com/nickderobertis/onepipeline-ui/pull/83))

## [0.11.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.11.0...v0.11.1) - 2026-09-21

### Added

- *(serve)* serve the browser bundle and the read API on one origin ([#79](https://github.com/nickderobertis/onepipeline-ui/pull/79))

## [0.11.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.10.1...v0.11.0) - 2026-09-20

### Added

- *(agents)* show every agent a run, node or project launched ([#75](https://github.com/nickderobertis/onepipeline-ui/pull/75))

## [0.10.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.10.0...v0.10.1) - 2026-09-20

### Added

- *(dag-ui)* project pages and a supervising surface for every post-launch verb ([#71](https://github.com/nickderobertis/onepipeline-ui/pull/71))

## [0.10.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.9.0...v0.10.0) - 2026-09-20

### Added

- *(api)* serve projects and every post-launch verb over the onepipeline SDK ([#68](https://github.com/nickderobertis/onepipeline-ui/pull/68))

## [0.9.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.8.0...v0.9.0) - 2026-09-18

### Added

- *(timeline)* [**breaking**] serve a lane for every member a run's recorded graphs declare, with no member built in ([#63](https://github.com/nickderobertis/onepipeline-ui/pull/63))

## [0.8.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.7.3...v0.8.0) - 2026-09-18

### Added

- *(deps)* [**breaking**] link the engine release whose channel relays any surface kind and any declared author ([#60](https://github.com/nickderobertis/onepipeline-ui/pull/60))

## [0.7.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.7.2...v0.7.3) - 2026-09-13

### Added

- *(deps)* adopt the engine and onejudge releases that stack judges, and serve each judge's decision ([#56](https://github.com/nickderobertis/onepipeline-ui/pull/56))

### Fixed

- *(deps)* link the engine and sibling releases that run a controlled codex turn under its own model ([#54](https://github.com/nickderobertis/onepipeline-ui/pull/54))

## [0.7.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.7.1...v0.7.2) - 2026-09-02

### Added

- *(run-list)* one flat list, a row refreshed by name, and a live run that opens ([#52](https://github.com/nickderobertis/onepipeline-ui/pull/52))

## [0.7.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.7.0...v0.7.1) - 2026-09-02

### Added

- *(timeline)* serve a ready node's queue as spans and read the list as a log ([#49](https://github.com/nickderobertis/onepipeline-ui/pull/49))

## [0.7.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.5...v0.7.0) - 2026-09-02

### Added

- *(deps)* adopt the engine release that serves a bounded per-run summary ([#46](https://github.com/nickderobertis/onepipeline-ui/pull/46))

## [0.6.5](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.4...v0.6.5) - 2026-09-02

### Added

- *(deps)* adopt the engine release this host runs, and its siblings ([#42](https://github.com/nickderobertis/onepipeline-ui/pull/42))

### Fixed

- *(payload)* serve a two-party dispatch's transcript as the agent's turns ([#44](https://github.com/nickderobertis/onepipeline-ui/pull/44))

## [0.6.4](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.3...v0.6.4) - 2026-08-29

### Changed

- *(release)* declare release targets in the canonical release-targets.toml ([#40](https://github.com/nickderobertis/onepipeline-ui/pull/40))

## [0.6.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.2...v0.6.3) - 2026-08-23

### Added

- show the release that carried each landed node, and every release event ([#36](https://github.com/nickderobertis/onepipeline-ui/pull/36))

## [0.6.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.1...v0.6.2) - 2026-08-21

### Fixed

- *(api)* serve a settled dispatch from the report that holds its transcript ([#33](https://github.com/nickderobertis/onepipeline-ui/pull/33))

## [0.6.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.6.0...v0.6.1) - 2026-08-21

### Added

- *(api)* serve a dispatch's prose, tool results and per-turn cost while it is still running ([#31](https://github.com/nickderobertis/onepipeline-ui/pull/31))

## [0.6.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.5.0...v0.6.0) - 2026-08-21

### Fixed

- *(api)* serve the transcript, the spans and the marker reading a run actually recorded ([#29](https://github.com/nickderobertis/onepipeline-ui/pull/29))

## [0.5.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.4.0...v0.5.0) - 2026-08-19

### Added

- [**breaking**] read the DAG Observatory's artifacts, and seal the confinement proof ([#23](https://github.com/nickderobertis/onepipeline-ui/pull/23))

## [0.4.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.3.4...v0.4.0) - 2026-08-15

### Added

- [**breaking**] adopt the roundless onepipeline SDK and expose stream filters ([#17](https://github.com/nickderobertis/onepipeline-ui/pull/17))

## [0.3.3](https://github.com/nickderobertis/onepipeline-ui/compare/v0.3.2...v0.3.3) - 2026-08-12

### Added

- surface turn interruption in the read API ([#12](https://github.com/nickderobertis/onepipeline-ui/pull/12))

## [0.3.2](https://github.com/nickderobertis/onepipeline-ui/compare/v0.3.1...v0.3.2) - 2026-08-11

### Fixed

- pass a supervisor's stop through the npm launcher ([#10](https://github.com/nickderobertis/onepipeline-ui/pull/10))

## [0.3.1](https://github.com/nickderobertis/onepipeline-ui/compare/v0.3.0...v0.3.1) - 2026-08-11

### Fixed

- make the release trigger cover everything a release publishes ([#8](https://github.com/nickderobertis/onepipeline-ui/pull/8))

## [0.3.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.2.0...v0.3.0) - 2026-08-10

### Added

- [**breaking**] consume the sibling's telemetry document, and serve schema 11 ([#4](https://github.com/nickderobertis/onepipeline-ui/pull/4))

## [0.2.0](https://github.com/nickderobertis/onepipeline-ui/compare/v0.1.0...v0.2.0) - 2026-08-09

### Added

- [**breaking**] ship the DAG Observatory, and publish the read API as onepipeline-api-cli ([#2](https://github.com/nickderobertis/onepipeline-ui/pull/2))

## [0.1.0](https://github.com/nickderobertis/onepipeline-ui/releases/tag/v0.1.0) - 2026-08-08

### Added

- bootstrap onepipeline-ui with the read-API contract landed interface-only

### Fixed

- make the runs root unrepresentable unless it was read
- clear the llmlint findings the first whole-tree judge pass raised
# Changelog

All notable changes to this project are documented here.

This file is maintained by [release-plz](https://release-plz.dev): it writes a
section from the conventional commits since the last release, in the version-bump
PR whose merge cuts the release. Do not hand-edit it.
