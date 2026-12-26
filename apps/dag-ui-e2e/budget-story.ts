/**
 * What a budget journey's repositories and runs hold, in the shape
 * `examples/budget-corpus.rs` reads and refuses anything else than.
 */

/** Something that happens to a budget at a commit, counted from the oldest. */
export type Happening =
  | { readonly shift: { readonly at: number; readonly by: number } }
  | { readonly fix: { readonly at: number } }
  | { readonly limit: { readonly at: number; readonly to: number } }
  | {
      readonly unit: {
        readonly at: number;
        readonly unit: string;
        readonly factor: number;
      };
    }
  | { readonly remove: { readonly at: number } };

export interface Budget {
  readonly id: string;
  readonly mean: number;
  readonly noise: number;
  readonly count?: number;
  readonly file?: string;
  readonly unit?: string;
  readonly higher_is_better?: boolean;
  readonly limit?: number;
  readonly commit_related?: boolean;
  readonly samples?: number;
  readonly link?: boolean;
  readonly events?: readonly Happening[];
}

/** One change's saved result: what base commit `at` measures, and `values` of its own. */
export interface ChangeResult {
  readonly ref: string;
  readonly head: string;
  readonly at: number;
  readonly values?: Readonly<Record<string, number>>;
  readonly measured?: number;
  /** The budgets the change no longer declares. */
  readonly undeclared?: readonly string[];
}

export interface Repository {
  readonly repository: string;
  readonly commits: number;
  readonly landed?: number;
  readonly saves?: boolean;
  readonly budgets: readonly Budget[];
  readonly changes?: readonly ChangeResult[];
  readonly analysis?: Readonly<Record<string, number>>;
}

export interface Node {
  readonly id: string;
  /** Host first; absent for a node that made no change. */
  readonly repository?: string;
  readonly heads?: readonly string[];
  readonly landed_at?: number;
  readonly settled: boolean;
  readonly checked?: boolean;
}

export interface Writing {
  readonly repositories?: readonly Repository[];
  readonly runs?: readonly {
    readonly run: string;
    readonly nodes: readonly Node[];
  }[];
  readonly checks?: readonly {
    readonly run: string;
    readonly node: string;
    readonly repository: string;
    readonly finished: boolean;
  }[];
  readonly settled?: readonly { readonly run: string; readonly node: string }[];
}

/** A head commit named by one hexadecimal digit. */
export const head = (digit: string): string => digit.repeat(40);

/** The base commit the story's change lands as, counted from the oldest. */
export const LANDS = 25;
/** The later commit that fixes, accepts, redefines or removes what it did. */
export const LATER = LANDS + 6;
export const REPOSITORY = "acme/app";
export const HOSTED = `github.com/${REPOSITORY}`;
export const RUN = "budget-run";

/**
 * A repository of 40 commits whose change, landing as {@link LANDS}, did one of
 * everything a change can do.
 */
export const STORY: Repository = {
  repository: REPOSITORY,
  commits: 40,
  budgets: [
    {
      id: "still-worse",
      mean: 190,
      noise: 5,
      unit: "ms",
      samples: 5,
      link: true,
      events: [{ shift: { at: LANDS, by: 9 } }],
    },
    {
      id: "fixed-later",
      mean: 100,
      noise: 2,
      events: [{ shift: { at: LANDS, by: 9 } }, { fix: { at: LATER } }],
    },
    {
      id: "partly-fixed",
      mean: 100,
      noise: 2,
      events: [
        { shift: { at: LANDS, by: 20 } },
        { shift: { at: LATER, by: -8 } },
      ],
    },
    {
      id: "accepted-later",
      mean: 100,
      noise: 2,
      limit: 110,
      events: [
        { shift: { at: LANDS, by: 9 } },
        { limit: { at: LATER, to: 150 } },
      ],
    },
    {
      id: "accepted-itself",
      mean: 100,
      noise: 2,
      limit: 110,
      events: [
        { shift: { at: LANDS, by: 9 } },
        { limit: { at: LANDS, to: 150 } },
      ],
    },
    {
      id: "remeasured-later",
      mean: 100,
      noise: 2,
      events: [
        { shift: { at: LANDS, by: 9 } },
        { unit: { at: LATER, unit: "ms", factor: 1000 } },
      ],
    },
    {
      id: "remeasured-early",
      mean: 100,
      noise: 2,
      events: [{ unit: { at: LANDS + 1, unit: "ms", factor: 1000 } }],
    },
    {
      id: "removed-later",
      mean: 100,
      noise: 2,
      events: [{ shift: { at: LANDS, by: 9 } }, { remove: { at: LATER } }],
    },
    { id: "unconfirmed", mean: 100, noise: 2 },
    {
      id: "frames",
      mean: 58,
      noise: 0.5,
      unit: "fps",
      higher_is_better: true,
      events: [{ shift: { at: LANDS, by: -10 } }],
    },
    {
      id: "better",
      mean: 100,
      noise: 2,
      events: [{ shift: { at: LANDS, by: -9 } }],
    },
    {
      id: "weather",
      mean: 100,
      noise: 2,
      commit_related: false,
      events: [{ shift: { at: LANDS, by: 9 } }],
    },
    {
      id: "steady",
      mean: 100,
      noise: 2,
      count: 12,
      file: "apps/web/budgets.yaml",
    },
  ],
  changes: [
    {
      ref: "work/lands",
      head: head("a"),
      at: LANDS,
      values: { unconfirmed: 125, "remeasured-early": 125 },
    },
  ],
};

/** The story's own node: settled, its checks ended, landed as {@link LANDS}. */
export const LANDED: Node = {
  id: "lands",
  repository: HOSTED,
  heads: [head("a")],
  landed_at: LANDS,
  settled: true,
  checked: true,
};
