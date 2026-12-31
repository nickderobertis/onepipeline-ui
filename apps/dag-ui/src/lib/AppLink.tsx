import type { MouseEvent, ReactNode } from "react";
import { openInApp } from "./budgetsRoute";

/** A link to another address of this app, opened without loading the page again. */
export function AppLink({
  href,
  children,
  label,
  className,
  shownKind,
}: {
  readonly href: string;
  readonly children: ReactNode;
  readonly label?: string;
  readonly className?: string;
  /** The kind of the run the address opens, shown from then on if it was hidden. */
  readonly shownKind?: string | null;
}) {
  const open = (event: MouseEvent) => {
    // A new tab or window is the browser's to open.
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey)
      return;
    event.preventDefault();
    openInApp(href, shownKind);
  };
  return (
    <a aria-label={label} className={className} href={href} onClick={open}>
      {children}
    </a>
  );
}
