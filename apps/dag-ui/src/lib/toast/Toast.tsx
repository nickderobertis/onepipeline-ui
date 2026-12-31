import { X } from "lucide-react";
import type { ReactNode } from "react";
import { type ToastStay, useToastLifecycle } from "./useToastLifecycle";

/**
 * One message that rises over the page and leaves by itself: muted green for what
 * went through, muted red for what failed. When it leaves is
 * {@link useToastLifecycle}'s.
 */
export function Toast({
  label,
  message,
  phase,
  tone,
  children,
  ...stay
}: ToastStay & {
  /** Names the toast among the page's regions. */
  readonly label: string;
  readonly message: ReactNode;
  readonly phase?: string;
  readonly tone: "success" | "failure";
  /** What the reader can do about it, under the message. */
  readonly children?: ReactNode;
}) {
  const holds = useToastLifecycle(stay);
  return (
    <section
      aria-label={label}
      className="toast"
      data-phase={phase}
      data-tone={tone}
      {...holds}
    >
      <p
        className="toast-message"
        role={tone === "failure" ? "alert" : "status"}
      >
        {message}
      </p>
      {children}
      <button
        aria-label="Close"
        className="toast-close"
        onClick={stay.onClose}
        type="button"
      >
        <X aria-hidden="true" size={14} />
      </button>
    </section>
  );
}
