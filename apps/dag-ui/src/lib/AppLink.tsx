import type { MouseEvent, ReactNode } from "react";
import { openInApp } from "./budgetsRoute";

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
