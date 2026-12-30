import { Button } from "@oneharness/ui";
import type { TimelineEvent } from "@onepipeline-ui/dag-model";
import { TaskMarkdown } from "@onetaskgraph/ui";
import { formatDistanceStrict } from "date-fns";
import { millisecondsInDay } from "date-fns/constants";
import {
  ChevronRight,
  CircleCheck,
  CircleDashed,
  CircleHelp,
  Copy,
  Info,
} from "lucide-react";
import { type ReactNode, useId } from "react";
import { Timestamp } from "../../lib/Timestamp";
import { parseTimestamp } from "../../lib/time";
import {
  authorWords,
  choicesAsItems,
  type Message,
  type MessageGraph,
  type Standing,
  standingOf,
  wordingOf,
} from "./message";
import { useCopy } from "./useCopy";
import { useNow } from "./useNow";

/**
 * One channel message, read as a letter: a sentence saying who sent what about
 * which step, one line on whether anybody has to answer, the message itself, its
 * answer, and the record behind them closed at the end.
 */
export function MessageLetter({
  children,
  event,
  graph,
  message,
}: {
  /** The record's fields, as the drawer draws every record's. */
  readonly children: ReactNode;
  readonly event: TimelineEvent;
  readonly graph: MessageGraph;
  readonly message: Message;
}) {
  const headline = useId();
  const standing = standingOf(message, graph);
  const asks =
    message.blocking === true ||
    standing.is === "wanted" ||
    standing.is === "answered";
  return (
    <article aria-labelledby={headline} className="message-letter">
      <h2 className="message-headline" id={headline}>
        <Headline message={message} standing={standing} />
      </h2>
      <StatusLine message={message} standing={standing} />
      {message.text !== undefined ? (
        <section
          aria-label="Message"
          className="message-prose"
          {...(asks ? { "data-asks": "true" } : {})}
        >
          <TaskMarkdown source={choicesAsItems(message.text)} />
        </section>
      ) : (
        !message.isRecord && (
          <p className="message-absent">What it said was not recorded.</p>
        )
      )}
      {standing.is === "answered" && <AnswerGiven answer={standing.answer} />}
      <Record event={event}>{children}</Record>
    </article>
  );
}

const capitalized = (words: string) =>
  `${words.charAt(0).toUpperCase()}${words.slice(1)}`;

function Headline({
  message: { kind, source, step },
  standing,
}: {
  readonly message: Message;
  readonly standing: Standing;
}) {
  const wording = wordingOf(kind);
  const says =
    standing.is === "answered"
      ? (wording.answered ?? wording.says)
      : wording.says;
  const onStep = step !== undefined && (
    <>
      {" "}
      on <b className="message-step-name">{step}</b>
    </>
  );
  if (source === undefined)
    return (
      <>
        {capitalized(wording.noun)}
        {onStep}, from a sender that was not recorded
      </>
    );
  // A step that raised the message itself is its sender, and is named once.
  if (source === step)
    return (
      <>
        <b className="message-step-name">{step}</b> {says}
      </>
    );
  const author = authorWords(source, kind);
  // An author's own name keeps its spelling; only a role opens a sentence.
  const sender = author === source ? author : capitalized(author);
  return wording.sentFromStep === true ? (
    <>
      {sender}
      {onStep} {says}
    </>
  ) : (
    <>
      {sender} {says}
      {onStep}
    </>
  );
}

const STANDINGS = {
  answered: { Icon: CircleCheck, tone: "answered" },
  waiting: { Icon: CircleHelp, tone: "waiting" },
  wanted: { Icon: CircleHelp, tone: "waiting" },
  lapsed: { Icon: CircleDashed, tone: "info" },
  "answer-unrecorded": { Icon: CircleDashed, tone: "info" },
  unstated: { Icon: CircleDashed, tone: "info" },
  information: { Icon: Info, tone: "info" },
} as const satisfies Record<Standing["is"], unknown>;

function StatusLine({
  message,
  standing,
}: {
  readonly message: Message;
  readonly standing: Standing;
}) {
  const { Icon, tone } = STANDINGS[standing.is];
  return (
    <p
      aria-label="Status"
      className="message-status"
      data-tone={tone}
      role="note"
    >
      <Icon aria-hidden="true" size={17} />
      <span className="message-standing">
        <StandingWords message={message} standing={standing} />
      </span>
    </p>
  );
}

function StandingWords({
  message: { isRecord, sentAt },
  standing,
}: {
  readonly message: Message;
  readonly standing: Standing;
}) {
  switch (standing.is) {
    case "answered":
      return <AnsweredWords answer={standing.answer} sentAt={sentAt} />;
    case "waiting":
      return (
        <>
          <b>
            Waiting on the planner
            {sentAt !== undefined && <WaitedFor since={sentAt} />}.
          </b>{" "}
          {sentAt === undefined && "When it was sent was not recorded. "}
          <Unblocks standing={standing} />
        </>
      );
    case "lapsed":
      return (
        <>
          <b>No longer waiting.</b> No answer was recorded, and its step has
          ended ({standing.status}). <Sent at={sentAt} />
        </>
      );
    case "answer-unrecorded":
      return (
        <>
          <b>It asked for an answer.</b> Whether one came was not recorded.{" "}
          <Sent at={sentAt} />
        </>
      );
    case "wanted":
      return (
        <>
          <b>It asks the planner for an answer.</b> No step waits on it.{" "}
          <Sent at={sentAt} />
        </>
      );
    case "unstated":
      return (
        <>
          <b>Whether it needs an answer was not recorded.</b>{" "}
          <Sent at={sentAt} />
        </>
      );
    case "information":
      return (
        <>
          <b>For information.</b> Nobody has to answer.{" "}
          <Sent at={sentAt} word={isRecord ? "Recorded" : "Sent"} />
        </>
      );
  }
}

function Sent({
  at,
  word = "Sent",
}: {
  readonly at?: string;
  readonly word?: string;
}) {
  if (at === undefined) return <>When it was sent was not recorded.</>;
  return (
    <>
      {word} <Timestamp at={at} />.
    </>
  );
}

function AnsweredWords({
  answer: { at, by, fromUser },
  sentAt,
}: {
  readonly answer: Extract<Standing, { is: "answered" }>["answer"];
  readonly sentAt?: string;
}) {
  const waited =
    at === undefined || sentAt === undefined
      ? undefined
      : elapsed(sentAt, parseTimestamp(at)?.getTime());
  return (
    <>
      <b>
        Answered
        {by !== undefined && ` by ${authorWords(by)}`}
        {fromUser && " in the user’s words"}
        {at !== undefined && (
          <>
            {" at "}
            <Timestamp at={at} />
          </>
        )}
      </b>
      {waited !== undefined && `, after ${waited}`}.
      {by === undefined && " Who answered was not recorded."}
      {at === undefined && " When was not recorded."}
    </>
  );
}

/** Counted from the recorded moment while it is on screen. */
function WaitedFor({ since }: { readonly since: string }) {
  const waited = elapsed(since, useNow(true));
  return waited === undefined ? null : <> for {waited}</>;
}

/**
 * The time between, in its largest whole unit up to days, since a month would round
 * weeks away; a clock behind the run's reads as none.
 */
function elapsed(from: string, until: number | undefined): string | undefined {
  const began = parseTimestamp(from)?.getTime();
  if (began === undefined || until === undefined) return undefined;
  const ended = Math.max(began, until);
  return formatDistanceStrict(began, ended, {
    roundingMethod: "floor",
    ...(ended - began >= millisecondsInDay ? { unit: "day" } : {}),
  });
}

function Unblocks({
  standing: { held, step },
}: {
  readonly standing: Extract<Standing, { is: "waiting" }>;
}) {
  if (held === undefined)
    return (
      <>
        What it holds up is not known: the run’s graph does not name its step.
      </>
    );
  if (step !== undefined)
    return (
      <>
        An answer lets this step go on
        {held.length > 0 && (
          <>
            , then <Steps ids={held} />
          </>
        )}
        .
      </>
    );
  if (held.length === 0) return <>No step is held for it.</>;
  return (
    <>
      Held until it is answered: <Steps ids={held} />.
    </>
  );
}

const Step = ({ id }: { readonly id: string }) => (
  <code className="message-step">{id}</code>
);

/** Separated by commas a screen reader pauses on, which the boxes replace on screen. */
const Steps = ({ ids }: { readonly ids: readonly string[] }) =>
  ids.map((id, at) => (
    <span key={id}>
      {at > 0 && ", "}
      <Step id={id} />
    </span>
  ));

function AnswerGiven({
  answer: { completion, reason, text },
}: {
  readonly answer: Extract<Standing, { is: "answered" }>["answer"];
}) {
  return (
    <section aria-label="Answer" className="message-answer">
      <h3>Answer</h3>
      {text !== undefined && (
        <div className="message-prose">
          <TaskMarkdown source={text} />
        </div>
      )}
      {reason !== undefined && reason !== text && (
        <div className="message-prose">
          <TaskMarkdown source={reason} />
        </div>
      )}
      {completion !== undefined && (
        <p>
          {completion
            ? "It was ruled complete."
            : "It was ruled not complete yet."}
        </p>
      )}
      {text === undefined &&
        reason === undefined &&
        completion === undefined && <p>What it said was not recorded.</p>}
    </section>
  );
}

function Record({
  children,
  event,
}: {
  readonly children: ReactNode;
  readonly event: TimelineEvent;
}) {
  const raw = JSON.stringify(event, null, 2);
  const { copy, outcome } = useCopy(raw);
  return (
    <details className="message-record">
      <summary>
        <ChevronRight aria-hidden="true" size={14} /> Record
      </summary>
      {children}
      <figure aria-label="Raw record" className="refusal-figure">
        <figcaption>
          <span className="detail-heading">Raw record</span>
          <span aria-live="polite">
            {outcome === "copied" && "Copied"}
            {outcome === "refused" &&
              "This browser did not allow the copy; select the text instead."}
          </span>
          <Button onClick={copy} size="sm" type="button" variant="outline">
            <Copy aria-hidden="true" /> Copy raw record
          </Button>
        </figcaption>
        {/* Focusable, so the keyboard can scroll it. */}
        {/* biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region has to be reachable by the keyboard to be read by it. */}
        <pre className="refusal-text" tabIndex={0}>
          {raw}
        </pre>
      </figure>
    </details>
  );
}
