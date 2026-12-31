import { useLayoutEffect } from "react";

/** What rises from the page's bottom edge, each naming the height it takes. */
type Room = "--toast-room" | "--send-room" | "--connection-room";

/**
 * Publish `height` as a custom property of the whole page, so whatever else rises
 * from the bottom sits clear of it wherever it is drawn. `styles.css` declares each
 * at zero, which is what it returns to.
 */
export function useRoom(room: Room, height: number): void {
  useLayoutEffect(() => {
    const { style } = document.documentElement;
    style.setProperty(room, `${height}px`);
    return () => {
      style.removeProperty(room);
    };
  }, [room, height]);
}
