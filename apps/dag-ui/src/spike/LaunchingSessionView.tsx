// SPIKE MOCK (spike-visual, user-words-in-briefs) — throwaway, never lands.
import { Badge, Message, MessageContent } from "@oneharness/ui";
import fixture from "./launching-session.json";

type Entry = (typeof fixture.entries)[number] & {
  question?: string;
  tool?: string;
  item?: { id: string; title: string };
};

const time = (at: string) => `${at.slice(0, 10)} ${at.slice(11, 19)} UTC`;

export function LaunchingSessionView({ none }: { none: boolean }) {
  if (none) {
    return (
      <div className="p-6 text-sm text-muted-foreground">
        This run records no launching session.
      </div>
    );
  }
  return (
    <section
      aria-label="Launching session"
      className="flex h-full min-h-0 flex-col gap-4 overflow-auto p-6"
    >
      <ol className="flex max-w-4xl flex-col gap-4">
        {(fixture.entries as Entry[]).map((entry) => (
          <li className="flex flex-col gap-1.5" key={entry.at}>
            <div className="flex items-center gap-2 text-xs text-muted-foreground">
              <time dateTime={entry.at}>{time(entry.at)}</time>
              <Badge variant="outline">{entry.kind}</Badge>
              {entry.tool && <code>{entry.tool}</code>}
              {entry.item && (
                <a
                  className="text-primary underline underline-offset-2"
                  href={`/human-items?item=${entry.item.id}`}
                >
                  {entry.item.title} ({entry.item.id})
                </a>
              )}
            </div>
            <Message
              className={entry.kind === "tool call" ? "w-full max-w-full" : undefined}
              from={
                entry.kind === "tool call" ? "assistant" : "user"
              }
            >
              <MessageContent>
                {entry.question && (
                  <p className="mb-1 text-xs opacity-70">
                    Asked: {entry.question}
                  </p>
                )}
                {entry.kind === "tool call" ? (
                  <pre className="min-w-[60ch] whitespace-pre font-mono text-xs">
                    {entry.text}
                  </pre>
                ) : (
                  <p className="whitespace-pre-wrap">{entry.text}</p>
                )}
              </MessageContent>
            </Message>
          </li>
        ))}
      </ol>
    </section>
  );
}
