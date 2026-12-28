import {
  type ComponentType,
  createElement,
  type ReactNode,
  useEffect,
  useReducer,
} from "react";

/** A part of a view, and the fetch of its code, made once. */
type Place<Props extends object> = ComponentType<Props> & {
  readonly load: () => Promise<void>;
};

/**
 * A part of a view that arrives in a chunk of its own once there is something for it
 * to show, so it does not weigh on a run's first screen, and one that cannot be
 * fetched leaves `missing` there and the rest of the view alone.
 *
 * Not React's `lazy`: under a `Suspense` that has shown its fallback React holds
 * what replaces it back for 300 ms, a third of the time budgets and llmlint results
 * each have to show in, and it suspends even where the code was fetched ahead of the
 * answer it draws.
 */
export function place<Props extends object>(
  load: () => Promise<ComponentType<Props>>,
  {
    missing,
    waiting = null,
  }: {
    readonly missing: () => ReactNode;
    readonly waiting?: ReactNode;
  },
): Place<Props> {
  let arrived: ComponentType<Props> | undefined;
  let fetching: Promise<void> | undefined;
  const fetch = () => {
    fetching ??= load()
      .catch(() => missing)
      .then((shown) => {
        arrived = shown;
      });
    return fetching;
  };
  function Shown(props: Props) {
    const [, draw] = useReducer((drawn: number) => drawn + 1, 0);
    useEffect(() => {
      if (arrived !== undefined) return;
      let shown = true;
      void fetch().then(() => {
        if (shown) draw();
      });
      return () => {
        shown = false;
      };
    }, []);
    return arrived === undefined ? waiting : createElement(arrived, props);
  }
  return Object.assign(Shown, { load: fetch });
}
