import type { BudgetRow } from "@onepipeline-ui/dag-model";
import type { ReactNode } from "react";
import { AppLink } from "../../lib/AppLink";
import { budgetHref } from "../../lib/budgetsRoute";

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
