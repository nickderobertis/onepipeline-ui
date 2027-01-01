import { readFile } from "node:fs/promises";
import {
  TELEMETRY_SCHEMA_VERSION,
  TIMELINE_SCHEMA_VERSION,
} from "@onepipeline-ui/dag-model";
// eslint-disable-next-line @nx/enforce-module-boundaries -- This verifies the package export over a real HTTP boundary.
import { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { expect, test } from "vitest";
import { serveLoopback } from "./loopback-server.js";

test("a package consumer reads a validated response from a real HTTP server", async () => {
  const server = await serveLoopback((request) => {
    const url = new URL(request.url);
    if (
      url.pathname === "/api/v2/runs" &&
      url.searchParams.get("include_settled") === "false"
    ) {
      return Response.json({
        api_version: 2,
        telemetry_schema_version: TELEMETRY_SCHEMA_VERSION,
        observed_at: "2026-07-26T12:00:00Z",
        runs: [],
      });
    }
    return Response.json(
      { error: { code: "not_found", message: "Not found" } },
      { status: 404 },
    );
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    expect((await client.listRuns()).runs).toEqual([]);
  } finally {
    await server.stop();
  }
});

test("a package consumer receives typed HTTP and response-contract failures", async () => {
  const server = await serveLoopback((request) => {
    const path = new URL(request.url).pathname;
    if (path.endsWith("/invalid")) {
      return Response.json({
        api_version: 2,
        telemetry_schema_version: TELEMETRY_SCHEMA_VERSION,
        observed_at: "2026-07-26T12:00:00Z",
        run: {},
        rounds: [],
        conversations: [],
      });
    }
    return Response.json(
      { error: { code: "not_found", message: "Run is missing" } },
      { status: 404 },
    );
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    await expect(client.getRun("invalid")).rejects.toMatchObject({
      message: "Telemetry response failed contract validation",
    });
    await expect(client.getRun("missing")).rejects.toMatchObject({
      status: 404,
      code: "not_found",
      message: "Run is missing",
    });
  } finally {
    await server.stop();
  }
});

test("a package consumer reads and validates one complete conversation", async () => {
  const conversation = {
    conversation: {
      canContinue: false,
      harnesses: ["codex"],
      id: "conversation-1",
      name: "Worker",
      project: "repo",
      startedAt: "2026-07-26T12:00:00Z",
      state: "completed",
      turns: [],
    },
    attribution: {
      runId: "run-1",
      transportRole: "agent",
      agentRole: "worker",
    },
  };
  const server = await serveLoopback((request) => {
    const path = new URL(request.url).pathname;
    if (path.endsWith("/conversations/conversation-1")) {
      return Response.json(conversation);
    }
    if (path.endsWith("/conversations/invalid")) {
      return Response.json({ conversation: { id: 7 } });
    }
    return Response.json(
      { error: { code: "not_found", message: "Conversation is missing" } },
      { status: 404 },
    );
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    expect(
      (await client.getConversation("run-1", "conversation-1")).conversation.id,
    ).toBe("conversation-1");
    await expect(
      client.getConversation("run-1", "invalid"),
    ).rejects.toMatchObject({
      message: "Telemetry response failed contract validation",
    });
    await expect(
      client.getConversation("run-1", "missing"),
    ).rejects.toMatchObject({
      status: 404,
      code: "not_found",
    });
  } finally {
    await server.stop();
  }
});

test("a package consumer fetches a run timeline over a real HTTP boundary", async () => {
  let seen = "";
  const server = await serveLoopback((request) => {
    const url = new URL(request.url);
    seen = url.pathname + url.search;
    if (url.pathname === "/api/v2/runs/demo/timeline") {
      return Response.json({
        api_version: 2,
        timeline_schema_version: TIMELINE_SCHEMA_VERSION,
        observed_at: "2026-07-26T12:00:00Z",
        run_id: "demo",
        spans: [
          {
            id: "node-1-api",
            kind: "node",
            label: "api",
            started_at: "2026-07-26T12:00:00Z",
            ended_at: null,
            node_id: "api",
            events: [],
          },
          {
            id: "rollup-lock-wait-9",
            kind: "rollup",
            label: "lock-wait",
            started_at: "2026-07-26T12:00:01Z",
            ended_at: "2026-07-26T12:00:30Z",
            parent_id: "node-1-api",
            count: 1722,
            total_duration_ms: 430500,
            events: [],
          },
        ],
      });
    }
    return Response.json(
      { error: { code: "run_not_found", message: "Run is missing" } },
      { status: 404 },
    );
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    const timeline = await client.getTimeline("demo");
    expect(seen).toBe("/api/v2/runs/demo/timeline?scope=run");
    // The node is still running, and a thousand lock waits arrived as one rollup.
    expect(timeline.spans[0]?.ended_at).toBeNull();
    expect(timeline.spans[1]?.count).toBe(1722);
    await expect(client.getTimeline("absent")).rejects.toMatchObject({
      status: 404,
      code: "run_not_found",
    });
  } finally {
    await server.stop();
  }
});

/** The envelope every wrapped verb answers under. */
const enveloped = {
  api_version: 2,
  telemetry_schema_version: TELEMETRY_SCHEMA_VERSION,
  observed_at: "2026-08-07T12:00:00Z",
} as const;

test("a package consumer reads grouped projects, host, unwatched runs and status over a real HTTP boundary", async () => {
  const row = {
    run_id: "run-1",
    state: "settled",
    phase: "settled",
    last_event: "node-settled",
    timing_quality: "complete",
    linkage_quality: "labelled",
    timing: {
      agent_seconds: 1,
      judge_seconds: null,
      llmlint_seconds: null,
      gate_seconds: 0,
      publication_wait_seconds: 0,
      lock_wait_seconds: 0,
      setup_seconds: 0,
      scheduling_seconds: 0,
      wall_seconds: 1,
      agent_model_ms: null,
      judge_model_ms: null,
      llmlint_model_ms: null,
      tool_ms: null,
      idle_orchestration_ms: null,
      unattributed_ms: 0,
      wall_ms: 1000,
      fractions: {
        agent_model: null,
        judge_model: null,
        llmlint_model: null,
        tool: null,
        idle_orchestration: null,
        lock_wait: 0,
        setup: 0,
        scheduling: 0,
      },
    },
    node_counts: { done: 1 },
    project: "local-md:observatory",
    liveness: "PARKED",
    unread_surfaces: 0,
  };
  const group = {
    project: "local-md:observatory",
    name: "observatory",
    last_write_at: 1786104030000,
    runs: [row],
  };
  const requested: string[] = [];
  const server = await serveLoopback((request) => {
    const url = new URL(request.url);
    requested.push(`${request.method} ${url.pathname}${url.search}`);
    switch (url.pathname) {
      case "/api/v2/projects":
        return Response.json({ ...enveloped, projects: [group] });
      // The id reaches the route path-encoded, and is read back through its own
      // parser: the colon never splits the segment.
      case "/api/v2/projects/local-md%3Aobservatory":
        return Response.json({ ...enveloped, ...group });
      case "/api/v2/host":
        return Response.json({ ...enveloped, rendered: "host a-host\n" });
      case "/api/v2/goals":
        return Response.json({ ...enveloped, rendered: "== a project\n" });
      case "/api/v2/unwatched":
        return Response.json({
          ...enveloped,
          reported: [
            { run: "run-1", standing: "ACTIVE", why_not_watched: "no watcher" },
          ],
          unresolved: [],
        });
      case "/api/v2/runs/run-1/status":
        return Response.json({
          ...enveloped,
          run_id: "run-1",
          liveness: "DRIVER DEAD",
          unread_surfaces: { count: 2, oldest_seconds: 40 },
          node_status: { a: "done" },
          summary: "1/1 done",
          rendered: "run-1  SETTLED  1/1 done\n",
        });
      default:
        return Response.json(
          { error: { code: "not_found", message: "Not found" } },
          { status: 404 },
        );
    }
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    expect((await client.listProjects()).projects[0]?.runs[0]?.run_id).toBe(
      "run-1",
    );
    expect((await client.getProject("local-md:observatory")).name).toBe(
      "observatory",
    );
    expect((await client.host()).rendered).toBe("host a-host\n");
    expect((await client.unwatched()).reported[0]?.run).toBe("run-1");
    const status = await client.getStatus("run-1");
    expect(status.liveness).toBe("DRIVER DEAD");
    expect(status.unread_surfaces.oldest_seconds).toBe(40);
  } finally {
    await server.stop();
  }
});

test("a package consumer reads the agents a run, a node and a project launched over a real HTTP boundary", async () => {
  const session = {
    history_session: "worker-20260807T120003Z-3163646",
    name: "worker",
    history_dir: "/a-store",
    history_project: "a-project",
    history_file: "/a-store/a-project/worker-20260807T120003Z-3163646.jsonl",
    project: "/a-workspace",
    started: "2026-08-07T12:00:03Z",
    labels: {
      "onepipeline.node": "a",
      "onepipeline.run_id": "run-1",
      "onepipeline.scope": "node",
    },
    runs: [
      {
        history_id: "0198a5b3-2c4d-7e60-8f01-000000000001",
        harness: "claude-code",
        harness_id: "claude-code",
        started: "2026-08-07T12:00:03Z",
      },
    ],
    run_id: "run-1",
  };
  const requested: string[] = [];
  const server = await serveLoopback((request) => {
    const url = new URL(request.url);
    requested.push(`${request.method} ${url.pathname}`);
    switch (url.pathname) {
      case "/api/v2/runs/run-1/agents":
        return Response.json({
          ...enveloped,
          run_id: "run-1",
          sessions: [session],
          skipped: 0,
        });
      // A node that dispatched nothing is an empty list rather than an error.
      case "/api/v2/runs/run-1/nodes/b/agents":
        return Response.json({
          ...enveloped,
          run_id: "run-1",
          node: "b",
          sessions: [],
          skipped: 0,
        });
      // The project id reaches the route path-encoded, as `getProject` sends it.
      case "/api/v2/projects/local-md%3Aobservatory/agents":
        return Response.json({
          ...enveloped,
          project: "local-md:observatory",
          sessions: [session],
          skipped: 1,
        });
      case "/api/v2/runs/run-1/artifacts/0198a5b3-2c4d-7e60-8f01-000000000001":
        return Response.json({
          ...enveloped,
          id: "0198a5b3-2c4d-7e60-8f01-000000000001",
          kind: "oneharness_session",
          content: '{"text": "what the agent said"}',
          truncated: false,
        });
      default:
        return Response.json(
          {
            error: { code: "project_not_found", message: "no such project" },
          },
          { status: 404 },
        );
    }
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    const agents = await client.getAgents("run-1");
    expect(agents.sessions[0]?.labels["onepipeline.node"]).toBe("a");
    expect(agents.sessions[0]?.runs[0]?.variant).toBeUndefined();
    expect((await client.getNodeAgents("run-1", "b")).sessions).toEqual([]);
    const project = await client.getProjectAgents("local-md:observatory");
    expect(project.skipped).toBe(1);
    // The link the entry carries: its run and its harness run's history id, on
    // the artifact route, is the transcript.
    const [entry] = project.sessions;
    const transcript = await client.getArtifact(
      entry?.run_id ?? "",
      entry?.runs[0]?.history_id ?? "",
    );
    expect(transcript.kind).toBe("oneharness_session");
    expect(transcript.content).toContain("what the agent said");
    await expect(client.getProjectAgents("local-md:nobody")).rejects.toThrow(
      "no such project",
    );
    expect(requested).toContain(
      "GET /api/v2/projects/local-md%3Aobservatory/agents",
    );
  } finally {
    await server.stop();
  }
});

test("a package consumer opens one file change by its id, or is told why it cannot", async () => {
  const golden = JSON.parse(
    await readFile(
      new URL("../../../tests/fixtures/run-file-change.json", import.meta.url),
      "utf8",
    ),
  );
  const server = await serveLoopback((request) => {
    const { pathname } = new URL(request.url);
    return pathname === `/api/v2/runs/run-1/file-changes/${golden.id}`
      ? Response.json(golden)
      : Response.json(
          {
            error: {
              code: "file_change_unavailable",
              message: "its history file is gone",
            },
          },
          { status: 404 },
        );
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    const change = await client.getFileChange("run-1", golden.id);
    expect(change.patch).toContain("only-in-the-diff");
    // Every call open at the time is served, none of them as the one that did it.
    expect(change.during.map((call) => call.description)).toEqual([
      "sed -i s/a/b/ src/comet.ts",
      "make charts",
    ]);
    await expect(client.getFileChange("run-1", "gone.1")).rejects.toMatchObject(
      { code: "file_change_unavailable" },
    );
  } finally {
    await server.stop();
  }
});

test("a package consumer stops a run and reads the engine's answer or refusal verbatim", async () => {
  const received: { method: string; path: string; body: string }[] = [];
  const server = await serveLoopback(async (request) => {
    const url = new URL(request.url);
    const body = await request.text();
    received.push({
      method: request.method,
      path: url.pathname + url.search,
      body,
    });
    switch (url.pathname) {
      case "/api/v2/runs/run-1/stop":
        if (body === '{"force":false}')
          return Response.json(
            {
              error: {
                code: "not_owner",
                message:
                  "run run-1 belongs to [codex:160c290a], not to this session",
              },
            },
            { status: 409 },
          );
        return Response.json({
          ...enveloped,
          run_id: "run-1",
          stopped: true,
          owner: "[codex:160c290a]",
          forced: true,
          teardown: "nothing-to-stop",
        });

      default:
        return Response.json(
          { error: { code: "not_found", message: "Not found" } },
          { status: 404 },
        );
    }
  });
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    await expect(client.stop("run-1")).rejects.toMatchObject({
      status: 409,
      code: "not_owner",
      message: "run run-1 belongs to [codex:160c290a], not to this session",
    });
    expect((await client.stop("run-1", true)).forced).toBe(true);

    expect(received.map(({ method, path }) => `${method} ${path}`)).toEqual([
      "POST /api/v2/runs/run-1/stop",
      "POST /api/v2/runs/run-1/stop",
    ]);
    expect(received[0]?.body).toBe('{"force":false}');
    expect(received[1]?.body).toBe('{"force":true}');
  } finally {
    await server.stop();
  }
});

test("a package consumer reopens and notes a human item and reads the engine's receipt or refusal", async () => {
  // The receipts are the goldens `tests/e2e/human_items.rs` wrote from the real
  // server, served back over a real socket.
  const golden = async (name: string): Promise<unknown> =>
    JSON.parse(
      await readFile(
        new URL(`../../../tests/fixtures/${name}`, import.meta.url),
        "utf8",
      ),
    );
  const reopened = await golden("human-item-reopen.json");
  const noted = await golden("human-item-note.json");
  const received: { method: string; path: string; body: string }[] = [];
  // llmlint: ignore-block[e2e_not_mocked] the layer under test is this package, a client of the read API, driven as a consumer drives it over a real socket, as every journey in this file is; the receipts it reads are the goldens `tests/e2e/human_items.rs` wrote from the real server, and the refusal is the error envelope `tests/contract.rs` holds every route to. The real reopen and note routes are driven over the real engine journal by `tests/e2e/human_items.rs` and by the browser journeys in `apps/dag-ui-e2e/dag-ui-human-items.spec.ts`.
  const server = await serveLoopback(async (request) => {
    const url = new URL(request.url);
    const body = await request.text();
    received.push({ method: request.method, path: url.pathname, body });
    if (url.pathname === "/api/human-items/hi-1/reopen")
      return Response.json(reopened);
    if (url.pathname === "/api/human-items/hi-1/note")
      return body === '{"text":" "}'
        ? Response.json(
            {
              error: {
                code: "human_item_conflict",
                message: "a note's text must not be blank",
              },
            },
            { status: 409 },
          )
        : Response.json(noted);
    return Response.json(
      { error: { code: "not_found", message: "Not found" } },
      { status: 404 },
    );
  });
  // llmlint: ignore-end[e2e_not_mocked]
  try {
    const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
    expect((await client.reopenHumanItem("hi-1")).item.item.state).toBe("open");
    const receipt = await client.noteHumanItem("hi-1", "Ended on its own.");
    expect(receipt.item.item.resolution?.reason).toBe(
      "The outage ended on its own.",
    );
    await expect(client.noteHumanItem("hi-1", " ")).rejects.toMatchObject({
      status: 409,
      code: "human_item_conflict",
      message: "a note's text must not be blank",
    });
    // An id that is not a bare name never reaches the wire.
    await expect(client.reopenHumanItem("../hi-1")).rejects.toThrow();
    expect(received).toEqual([
      { method: "POST", path: "/api/human-items/hi-1/reopen", body: "{}" },
      {
        method: "POST",
        path: "/api/human-items/hi-1/note",
        body: '{"text":"Ended on its own."}',
      },
      {
        method: "POST",
        path: "/api/human-items/hi-1/note",
        body: '{"text":" "}',
      },
    ]);
  } finally {
    await server.stop();
  }
});

test("a package consumer reads a node's streamed timeline line by line over a real HTTP boundary", async () => {
  const row = (seq: number) => ({
    id: `e${seq}`,
    record_id: `host.${seq}`,
    kind: "turn-started",
    at: `2026-07-26T12:00:${String(seq).padStart(2, "0")}.000Z`,
    span_id: "node.api",
  });
  const bodies: Record<string, string> = {
    whole: [
      {
        kind: "start",
        total: 3,
        split: { heads_s: 0.1, fetch_s: 0, build_s: 0.2 },
      },
      { kind: "rows", rows: [row(3), row(2)] },
      { kind: "rows", rows: [row(1)] },
      { kind: "end" },
    ]
      .map((line) => `${JSON.stringify(line)}\n`)
      .join(""),
    failed: `${JSON.stringify({ kind: "start", total: 1, split: { heads_s: 0, fetch_s: 0, build_s: 0 } })}\n${JSON.stringify({ kind: "error", message: "the journal went away" })}\n`,
    cut: `${JSON.stringify({ kind: "start", total: 1, split: { heads_s: 0, fetch_s: 0, build_s: 0 } })}\n`,
  };
  const seen: string[] = [];
  const server = await serveLoopback((request) => {
    const url = new URL(request.url);
    seen.push(url.pathname + url.search);
    const body = bodies[url.pathname.split("/")[4] ?? ""];
    if (body !== undefined && url.pathname.endsWith("/timeline/node-stream"))
      return new Response(body, {
        headers: { "content-type": "application/x-ndjson" },
      });
    return Response.json(
      { error: { code: "node_not_found", message: "No such node" } },
      { status: 404 },
    );
  });
  const lines = async (run: string, node = "api") => {
    const read = [];
    for await (const line of client.streamNodeTimeline(run, node))
      read.push(line);
    return read;
  };
  const client = new TelemetryClient(`http://127.0.0.1:${server.port}`);
  try {
    const read = await lines("whole");
    expect(seen[0]).toBe(
      "/api/v2/runs/whole/timeline/node-stream?scope=node&node=api",
    );
    expect(read.map((line) => line.kind)).toEqual(["start", "rows", "rows"]);
    expect(
      read
        .flatMap((line) => (line.kind === "rows" ? line.rows : []))
        .map((each) => each.record_id),
    ).toEqual(["host.3", "host.2", "host.1"]);
    await expect(lines("failed")).rejects.toMatchObject({
      message: "the journal went away",
      code: "node_stream_failed",
    });
    await expect(lines("cut")).rejects.toMatchObject({
      code: "node_stream_cut_off",
    });
    await expect(lines("absent")).rejects.toMatchObject({
      status: 404,
      code: "node_not_found",
    });
  } finally {
    await server.stop();
  }
});
