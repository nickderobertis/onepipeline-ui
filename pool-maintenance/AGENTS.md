# Pool maintenance measurement

The measurement must own its build tree: neither other builds' new artifacts
nor their superseded ones belong to its workload. It seeds that tree by copying
`target/debug` under the lock cargo holds while it writes there: a copy taken while
another task compiles reads a half-built tree. Do not seed from anything a concurrent
task can write without such a lock. `prepare-budgets-host` does the builds, beside
whatever else runs, and `budgets-host` the timed pass, alone (`parallelism: false`).
Keep the private tree warm between measurements; the untimed
backlog pass bounds it before the steady-state pass.

Run the declared maintenance recipe from the repository root, where the
justfile resolves manifest-derived variables, passing the private target as
its argument. Ordinary maintenance keeps the default checkout target.
