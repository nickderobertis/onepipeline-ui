import type { BudgetRow } from "@onepipeline-ui/dag-model";
import type { MouseEvent, ReactNode } from "react";
import { budgetHref, openInApp } from "../../lib/budgetsRoute";

/** `url` where it is an http or https address, which alone becomes a link. */
function webAddress(url: string | null | undefined): string | undefined {
  if (!url || !URL.canParse(url)) return undefined;
  const { protocol, href } = new URL(url);
  return protocol === "https:" || protocol === "http:" ? href : undefined;
}

/** A link out of the app, or its text alone where it names no web address. */
export function HostLink({
  url,
  children,
  label,
}: {
  readonly url: string | null | undefined;
  readonly children: ReactNode;
  readonly label?: string;
}) {
  const href = webAddress(url);
  if (href === undefined) return <span>{children}</span>;
  return (
    <a aria-label={label} href={href} rel="noreferrer" target="_blank">
      {children}
    </a>
  );
}

/** A link to another address of this app, opened without loading the page again. */
export function AppLink({
  href,
  children,
  label,
  className,
}: {
  readonly href: string;
  readonly children: ReactNode;
  readonly label?: string;
  readonly className?: string;
}) {
  const open = (event: MouseEvent) => {
    // A new tab or window is the browser's to open.
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      return;
    event.preventDefault();
    openInApp(href);
  };
  return (
    <a aria-label={label} className={className} href={href} onClick={open}>
      {children}
    </a>
  );
}

/** A budget's name, which opens its history on the Budgets page. */
export function BudgetLink({ row }: { readonly row: BudgetRow }) {
  return (
    <AppLink
      className="budget-name"
      href={budgetHref(row)}
      label={`${row.id}: open its history`}
    >
      {row.id}
    </AppLink>
  );
}
