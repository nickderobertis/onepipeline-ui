import {
  Alert,
  AlertDescription,
  AlertTitle,
  Card,
  CardContent,
  type ConversationFocus,
  TurnCard,
} from "@oneharness/ui";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { TriangleAlert } from "lucide-react";
import { Fragment } from "react";
import { cardTurn } from "./file-change";
import { TurnFileChanges } from "./TurnFileChanges";
import { useRead } from "./useRead";

/**
 * The conversation one oneharness invocation had — the prompt it ran, every tool
 * it called, the text it finished on — read whole by the server out of the
 * history file through the engine's transcript resolver, and drawn as the
 * conversation turn it was through the design system's own `TurnCard`. A pointer
 * at a transcript the store no longer holds is said in the server's own words,
 * naming the file and why, never shown as an empty conversation.
 *
 * In `lib` because two features open one: the timeline's detail panel opens the
 * session a record relayed, and the agents panel opens the session a pointer line
 * names. Each asks by the opaque history id and never by a path.
 *
 * `focusFirstPrompt` is the timeline's: an `oneharness-session` record opens its
 * invocation at the prompt it ran, marked and placed at the top of the panel.
 */
export function HarnessConversation({
  artifactId,
  client,
  focusFirstPrompt = false,
  onOpenChange,
  runId,
}: {
  readonly artifactId: string;
  readonly client: TelemetryClient;
  readonly focusFirstPrompt?: boolean;
  /** Opens one of its changes to files, by the change's id. */
  readonly onOpenChange?: (id: string) => void;
  readonly runId: string;
}) {
  // A run id never holds a slash, so the pair cannot spell another pair.
  const artifact = useRead(
    `${runId}/${artifactId}`,
    () => client.getArtifact(runId, artifactId),
    0,
  );
  const turns = artifact.value?.turns ?? [];
  const first = turns[0];
  const focus: ConversationFocus | undefined =
    focusFirstPrompt && first !== undefined
      ? { turnId: first.id, part: "prompt" }
      : undefined;
  return (
    <>
      <h3 className="detail-heading">Oneharness conversation</h3>
      {artifact.loading ? (
        <p aria-live="polite" className="detail-note">
          Loading conversation…
        </p>
      ) : artifact.value === undefined ? (
        <p aria-live="polite" className="detail-note">
          The history store holds no readable copy of that conversation.
        </p>
      ) : artifact.value.unavailable !== undefined ? (
        <Alert variant="destructive">
          <TriangleAlert />
          <AlertTitle>Transcript unavailable</AlertTitle>
          <AlertDescription>{artifact.value.unavailable}</AlertDescription>
        </Alert>
      ) : (
        <Card className="gap-0 py-3">
          <CardContent className="px-3">
            {turns.map((turn) => (
              <Fragment key={turn.id}>
                <TurnCard
                  {...(focus?.turnId === turn.id ? { focus } : {})}
                  turn={cardTurn(turn)}
                />
                <TurnFileChanges
                  changes={turn.fileChanges}
                  {...(onOpenChange === undefined
                    ? {}
                    : { onOpen: onOpenChange })}
                />
              </Fragment>
            ))}
          </CardContent>
        </Card>
      )}
    </>
  );
}
