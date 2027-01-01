//! The distribution contract: one binary name and one version source across
//! crates.io, PyPI, and npm.
//!
//! Three manifests describe the same artifact, and only one of them — the npm
//! launcher — is driven end to end by `tests/e2e/packaging.rs`. The wheel is
//! built by maturin inside the release workflow, where a name or binding that
//! had drifted would surface as a public, half-published release. These
//! assertions are what make that drift fail here instead.
//!
//! The two `npm_build` tests below assemble a package without running it: what
//! a released package must *contain*. Running the launcher a user installed is
//! `tests/e2e/packaging.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

// This repository's boundary check on the canonical release-target schema, and
// the reader the assertions below take the declaration through. Shared with
// `tests/e2e/release_probe.rs`, which drives the probe over every identifier the
// same document declares.
#[path = "support/release_declaration.rs"]
mod release_declaration;

use release_declaration::{Declaration, FILE};

fn read(relative: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

/// The console command every distribution installs.
const COMMAND: &str = "onepipeline-api";

/// The distribution name the PyPI and npm wrappers publish under.
const WRAPPER: &str = "onepipeline-api-cli";

/// The crate name, on crates.io and in `cargo install`.
const CRATE: &str = "onepipeline-ui";

/// The npm distribution that carries the frontend rather than a binary.
const FRONTEND: &str = "onepipeline-ui";

/// The `name = "..."` a TOML manifest sets inside `header`, e.g. `[[bin]]`.
///
/// Reading the section rather than the whole file is the point: `Cargo.toml`
/// declares two different names, and a substring search would let either one
/// satisfy an assertion about the other.
fn manifest_name(manifest: &str, header: &str) -> String {
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == header;
        } else if inside {
            if let Some(value) = line.strip_prefix("name = ") {
                return value.trim_matches('"').to_owned();
            }
        }
    }
    panic!("no name is declared under {header}");
}

#[test]
fn the_crate_ships_the_binary_the_wrappers_wrap() {
    let cargo = read("Cargo.toml");
    assert_eq!(
        manifest_name(&cargo, "[package]"),
        CRATE,
        "the crate is not named {CRATE}, so `cargo install {CRATE}` installs nothing"
    );
    assert_eq!(
        manifest_name(&cargo, "[[bin]]"),
        COMMAND,
        "the binary the wrappers carry is not the command they claim to install"
    );
}

/// The command must not collide with the frontend package, which ships assets
/// and no binary. Naming both `onepipeline-ui` is what this rename undid: an
/// install of one would hand you the name the other's users type.
#[test]
fn the_command_does_not_collide_with_the_frontend_package() {
    assert_ne!(
        COMMAND, FRONTEND,
        "the command shares a name with a package that installs no command"
    );
}

#[test]
fn the_wheel_wraps_the_binary_and_takes_its_version_from_cargo() {
    let pyproject = read("pyproject.toml");
    assert!(pyproject.contains(&format!("name = \"{WRAPPER}\"")));
    // maturin's `bin` bindings are what make the wheel carry the prebuilt
    // binary rather than a Python extension module.
    assert!(pyproject.contains("bindings = \"bin\""));
    assert!(pyproject.contains("manifest-path = \"Cargo.toml\""));
    // release-plz is the single version driver: a literal version here would be
    // a second source to drift.
    assert!(pyproject.contains("dynamic = [\"version\"]"));
    assert!(
        !pyproject.contains("\nversion = "),
        "pyproject.toml pins a version; maturin must source it from Cargo.toml"
    );
}

#[test]
fn the_npm_launcher_wraps_the_binary_and_carries_no_version_of_its_own() {
    let manifest: serde_json::Value =
        serde_json::from_str(&read("npm/onepipeline-api-cli/package.json"))
            .expect("parse manifest");
    assert_eq!(manifest["name"], WRAPPER);
    assert_eq!(manifest["bin"][COMMAND], format!("bin/{COMMAND}.js"));
    // `files` is what npm actually uploads: a shim the `bin` key points at but
    // `files` omits publishes a package whose command cannot start.
    assert_eq!(
        manifest["files"],
        serde_json::json!([format!("bin/{COMMAND}.js")])
    );
    // The committed manifest carries a placeholder; scripts/npm-build.mjs stamps
    // the crate version in at publish time (proven by tests/e2e/packaging.rs).
    assert_eq!(manifest["version"], "0.0.0-managed");
}

#[test]
fn the_frontend_package_carries_the_bundle_and_no_binary() {
    let manifest: serde_json::Value =
        serde_json::from_str(&read("npm/onepipeline-ui/package.json")).expect("parse manifest");
    assert_eq!(manifest["name"], FRONTEND);
    // Two deliverables, split by what they contain: this one is the built view,
    // so a `bin` or a platform dependency here would make it a second wrapper.
    assert!(
        manifest.get("bin").is_none(),
        "the frontend package declares a binary"
    );
    assert!(
        manifest.get("optionalDependencies").is_none(),
        "the frontend package pins per-platform binaries"
    );
    assert_eq!(manifest["files"], serde_json::json!(["dist"]));
    // The same placeholder discipline as the launcher: release-plz is the one
    // version driver, so a real number here would be a second source to drift.
    assert_eq!(manifest["version"], "0.0.0-managed");
}

#[test]
fn the_frontend_package_refuses_to_ship_without_a_built_bundle() {
    let out = tempfile::tempdir().expect("temp dir");
    let path = out.path().to_str().expect("utf-8 path");
    // Pointed at a directory nothing has built into, `ui` must say so rather than
    // publish a package whose `dist/` is empty.
    let built = npm_build(&["ui", "--out", path, "--bundle", path]);
    assert!(!built.status.success());
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(stderr.contains("no built frontend"), "{stderr}");
    assert!(stderr.contains("ACTION:"), "{stderr}");
}

/// Every `prefix<name>` in `source`, taking `name` for as long as `keep` holds.
///
/// Enough of a parser for the three declarations below and no more: each is a
/// list of identifiers a compiler already checks the spelling of, so what is
/// left to check is that the three lists say the same thing.
fn names_after(source: &str, prefix: &str, keep: fn(char) -> bool) -> BTreeSet<String> {
    source
        .match_indices(prefix)
        .map(|(at, _)| {
            source[at + prefix.len()..]
                .chars()
                .take_while(|character| keep(*character))
                .collect()
        })
        .collect()
}

/// `src/server.rs` is the one source for which stops this process honours, and
/// the two `tokio::signal` kinds it names are read out of it here.
///
/// Adding one there is the whole of the change; this fails until the launcher
/// and the journeys follow, which is the point.
fn stop_signals_the_server_installs() -> BTreeSet<String> {
    // tokio spells a signal by its disposition, POSIX by its number's name.
    let posix = |kind: &str| match kind {
        "terminate" => "SIGTERM",
        "interrupt" => "SIGINT",
        "hangup" => "SIGHUP",
        "quit" => "SIGQUIT",
        other => panic!(
            "src/server.rs installs SignalKind::{other}(), which this gate cannot name — \
             add it here, to the launcher's STOP_SIGNALS, and to tests/support/serving.rs's Stop"
        ),
    };
    let kinds = names_after(&read("src/server.rs"), "SignalKind::", |character| {
        character.is_ascii_alphanumeric() || character == '_'
    });
    assert!(
        !kinds.is_empty(),
        "src/server.rs installs no signal handler at all, so nothing can stop the server cleanly"
    );
    kinds.iter().map(|kind| posix(kind).to_owned()).collect()
}

/// The Windows launcher outlives exactly the stops the server handles — no
/// fewer, and no more.
///
/// On Windows, which has no exec, the npm launcher keeps a node process in
/// front of the binary, and a supervisor signals *that*. The launcher does not
/// pass the stop on: the console delivers the interrupt to the server itself,
/// and the launcher only listens for it so that node's default disposition does
/// not end the launcher before the server has shut down and chosen its status.
/// So the two agree about this set or the command cannot be stopped cleanly,
/// and they are written in different languages with no compiler between them —
/// which is how v0.3.1 shipped surviving none of them and exiting 143. Neither
/// too few (the launcher dies first and reports a status the server never
/// chose) nor too many: listening for a signal replaces node's default
/// disposition, so listening for one the binary does not handle leaves the
/// launcher outliving it.
///
/// `tests/support/serving.rs` is held to the same set, so the journeys in
/// `tests/e2e/` cannot cover only some of what the server promises.
#[test]
fn the_launcher_and_the_journeys_carry_exactly_the_stops_the_server_handles() {
    let installed = stop_signals_the_server_installs();

    let launcher = read(&format!("npm/{WRAPPER}/bin/{COMMAND}.js"));
    let (_, declared) = launcher
        .split_once("const STOP_SIGNALS = [")
        .expect("the launcher declares no STOP_SIGNALS");
    let (declared, _) = declared.split_once(']').expect("STOP_SIGNALS is unclosed");
    let listened: BTreeSet<String> = declared
        .split(',')
        .map(|name| name.trim().trim_matches('"').to_owned())
        .filter(|name| !name.is_empty())
        .collect();
    assert_eq!(
        listened, installed,
        "the npm launcher listens for a different set of stops than src/server.rs handles"
    );

    let signalled = names_after(
        &read("tests/support/serving.rs"),
        "libc::SIG",
        char::is_alphanumeric,
    )
    .iter()
    .map(|name| format!("SIG{name}"))
    .collect::<BTreeSet<String>>();
    assert_eq!(
        signalled, installed,
        "the e2e harness sends a different set of stops than src/server.rs handles"
    );
}

#[test]
fn every_release_target_has_a_platform_package_on_both_sides() {
    let targets = read("scripts/release.mjs");
    let build = read("scripts/npm-build.mjs");
    let launcher = read(&format!("npm/{WRAPPER}/bin/{COMMAND}.js"));
    let manifest = read("npm/onepipeline-api-cli/package.json");
    for (target, package) in [
        ("x86_64-unknown-linux-gnu", "onepipeline-api-cli-linux-x64"),
        (
            "aarch64-unknown-linux-gnu",
            "onepipeline-api-cli-linux-arm64",
        ),
        ("aarch64-apple-darwin", "onepipeline-api-cli-darwin-arm64"),
        ("x86_64-pc-windows-msvc", "onepipeline-api-cli-win32-x64"),
    ] {
        assert!(
            targets.contains(&format!("\"{target}\": {{")),
            "scripts/release.mjs releases no {target}"
        );
        assert!(build.contains(target), "npm-build.mjs maps no {target}");
        assert!(
            launcher.contains(package),
            "the launcher resolves no {package}"
        );
        assert!(
            manifest.contains(package),
            "the launcher declares no {package}"
        );
    }
}

#[test]
fn every_secret_the_workflows_read_is_in_the_manifest() {
    let manifest: serde_json::Value =
        serde_json::from_str(&read("gh-secrets.json")).expect("parse gh-secrets.json");
    let declared: Vec<&str> = manifest["secrets"]
        .as_array()
        .expect("secrets is an array")
        .iter()
        .map(|entry| entry["name"].as_str().expect("secret name"))
        .collect();
    for secret in [
        "RELEASE_PLZ_TOKEN",
        "CARGO_REGISTRY_TOKEN",
        "PYPI_TOKEN",
        "NPM_TOKEN",
        "OPENAI_API_KEY",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ] {
        assert!(
            declared.contains(&secret),
            "gh-secrets.json does not name {secret}"
        );
    }
    assert_eq!(
        manifest["destinations"][0]["repository"], "nickderobertis/onepipeline-ui",
        "the manifest syncs to another repository"
    );
}

/// The requirement string a dependency is declared at under `[dependencies]`.
///
/// Section-scoped for the same reason [`manifest_name`] is: `onepipeline` is
/// named in the dev-dependencies' prose and in `[package]`'s, and a substring
/// search would read either as the requirement the resolver uses.
fn dependency_requirement(cargo: &str, name: &str) -> String {
    let manifest: toml::Table = toml::from_str(cargo).expect("Cargo.toml parses");
    let entry = manifest["dependencies"]
        .get(name)
        .unwrap_or_else(|| panic!("Cargo.toml declares no dependency on {name}"));
    requirement_of(entry)
        .unwrap_or_else(|| panic!("Cargo.toml declares {name} with no version requirement"))
        .to_owned()
}

/// The version requirement a `[dependencies]` entry declares, in either spelling
/// a manifest can carry: the bare string, or the table whose `version` key is it.
fn requirement_of(entry: &toml::Value) -> Option<&str> {
    entry
        .as_str()
        .or_else(|| entry.get("version").and_then(toml::Value::as_str))
}

/// The version of `dependency` that `package` resolved to, as `Cargo.lock`
/// records the edge.
///
/// The lock disambiguates an edge by version only when more than one of that
/// package is in the graph, so an entry with no version is the single resolution
/// — read back off that package's own block.
fn locked_dependency(lock: &str, package: &str, dependency: &str) -> String {
    let block = lock
        .split("\n[[package]]\n")
        .find(|block| {
            block
                .lines()
                .any(|line| line == format!("name = \"{package}\""))
        })
        .unwrap_or_else(|| panic!("Cargo.lock does not resolve {package}"));
    let edge = block
        .lines()
        .map(str::trim)
        .find_map(|line| {
            line.trim_matches(|c| c == '"' || c == ',')
                .strip_prefix(dependency)
                .map(|rest| rest.trim().to_owned())
        })
        .unwrap_or_else(|| panic!("Cargo.lock records no {dependency} under {package}"));
    if edge.is_empty() {
        return locked_version(lock, dependency);
    }
    edge
}

/// The one version of `package` the lock resolved, for an edge that named none.
fn locked_version(lock: &str, package: &str) -> String {
    let block = lock
        .split("\n[[package]]\n")
        .find(|block| {
            block
                .lines()
                .any(|line| line == format!("name = \"{package}\""))
        })
        .unwrap_or_else(|| panic!("Cargo.lock does not resolve {package}"));
    block
        .lines()
        .find_map(|line| line.strip_prefix("version = "))
        .unwrap_or_else(|| panic!("Cargo.lock resolves {package} to no version"))
        .trim_matches('"')
        .to_owned()
}

/// The tools the workflow's `taiki-e/install-action` step provisions, read out of
/// its `tool:` block.
///
/// The block rather than the file: every name here is also written in the prose
/// around it, and a comment must not be able to satisfy an assertion about what
/// the release run can execute.
fn provisioned_tools(workflow: &str) -> Vec<String> {
    let mut lines = workflow.lines().skip_while(|line| line.trim() != "tool: |");
    let header = lines
        .next()
        .expect("release-plz.yml has no `tool: |` install block");
    let indent = header.len() - header.trim_start().len();
    lines
        .take_while(|line| line.trim().is_empty() || line.len() - line.trim_start().len() > indent)
        .map(|line| line.trim().to_owned())
        .filter(|line| !line.is_empty())
        .collect()
}

/// A `${{ env.NAME }}` reference resolved against the workflow's own `env:`, so
/// the pin is read where it is written rather than assumed to be one.
fn workflow_env(workflow: &str, reference: &str) -> String {
    let Some(name) = reference
        .strip_prefix("${{ env.")
        .and_then(|rest| rest.strip_suffix(" }}"))
    else {
        return reference.to_owned();
    };
    workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix(&format!("{name}:")))
        .unwrap_or_else(|| panic!("release-plz.yml references {name}, which it never sets"))
        .trim()
        .trim_matches('"')
        .to_owned()
}

/// release-plz's semver check is enabled and the workflow running it provisions
/// the tool it shells out to, at a version.
///
/// release-plz skips a check whose tool it cannot find, warning where nobody is
/// reading, so neither half is worth anything without the other.
#[test]
fn the_release_workflow_provisions_the_semver_check_it_enables() {
    assert!(
        read("release-plz.toml").contains("semver_check = true"),
        "release-plz.toml does not enable semver_check, so a breaking change \
         releases as whatever its commit type claimed"
    );
    let workflow = read(".github/workflows/release-plz.yml");
    let installed = provisioned_tools(&workflow)
        .into_iter()
        .find_map(|tool| {
            tool.strip_prefix("cargo-semver-checks@")
                .map(|pin| workflow_env(&workflow, pin))
        })
        .expect(
            "release-plz.yml provisions no cargo-semver-checks, so the check \
             release-plz.toml enables is skipped with a warning nobody reads",
        );
    let exact = installed.split('.').count() == 3
        && installed
            .split('.')
            .all(|part| part.parse::<u32>().is_ok() && !part.is_empty());
    assert!(
        exact,
        "cargo-semver-checks is provisioned as `{installed}` rather than an exact \
         x.y.z, so what reads the public surface is whatever was current that day"
    );
}

/// The release takes the reading, and release-plz versions from the same resolve.
///
/// `scripts/semver-check.sh` is the reading itself and `tests/e2e/semver_check.rs`
/// drives it; what is left to hold here is that the release still runs it, over
/// both the baseline the worktree step made *and* the tag it made it of — the tag
/// is what says whether the pending release claims compatibility, and so whether
/// a baseline nobody can build stops it — and that release-plz's own check
/// resolves off what it fetched rather than today's registry, which is the resolve
/// that fails and is reported as compatible.
#[test]
fn the_release_workflow_reads_the_surface_before_release_plz_versions_from_it() {
    let workflow = read(".github/workflows/release-plz.yml");
    let reading = workflow
        .lines()
        .find(|line| line.trim_start().starts_with("run: just semver-check"))
        .expect(
            "no step reads the public surface, leaving release-plz's silent \
             \"API compatible\" as the only reading a release gets",
        );
    for output in ["steps.baseline.outputs.root", "steps.baseline.outputs.ref"] {
        assert!(
            reading.contains(output),
            "the reading is not given `{output}`, so it reads a surface without \
             the release it is being compared to: {reading}"
        );
    }
    assert!(
        workflow.contains("CARGO_NET_OFFLINE"),
        "release-plz resolves its own check against today's registry, so the bump \
         comes from a baseline that may no longer compile"
    );
}

/// The SDK requirement is exact, and is the version the lockfile carries.
///
/// A crates.io consumer and cargo-semver-checks both resolve this crate without
/// our `Cargo.lock`, so a range hands them an SDK the tree never tested.
#[test]
fn the_sdk_requirement_is_the_exact_version_the_lockfile_carries() {
    let requirement = dependency_requirement(&read("Cargo.toml"), "onepipeline");
    let pinned = requirement.strip_prefix('=').unwrap_or_else(|| {
        panic!(
            "onepipeline is required as `{requirement}`, a range: an unlocked resolve \
             of this crate would build against an SDK the tree never tested"
        )
    });
    let lock = read("Cargo.lock");
    let (_, after) = lock
        .split_once("\nname = \"onepipeline\"\n")
        .expect("Cargo.lock does not resolve onepipeline");
    let locked = after
        .lines()
        .find_map(|line| line.trim().strip_prefix("version = "))
        .expect("Cargo.lock resolves onepipeline to no version")
        .trim_matches('"');
    assert_eq!(
        pinned, locked,
        "Cargo.toml pins onepipeline {pinned} and Cargo.lock resolves {locked}, so \
         `just bootstrap` provisions a CLI that speaks a different telemetry document \
         than a consumer's build of this crate reads"
    );
}

/// Every sibling vocabulary this crate reads is the release the pinned engine
/// itself reads it through.
///
/// The engine is pinned exactly and each sibling is not, for the reason
/// `src/AGENTS.md` gives: a requirement string cannot say "whatever the SDK
/// resolves", and pinning one here would be a second opinion about a version the
/// SDK's own graph decides. What can say it is the lockfile, which records both
/// edges — so this reads them rather than restating either in prose.
///
/// It matters in both directions and the second is the one that bites. This crate
/// *reads* records these libraries write, and `tests/contract.rs` holds its copies
/// of their vocabularies to their own declarations: a suite linking a different
/// release than the engine does would gate this crate's reading against a
/// vocabulary no record on disk was ever written by, and pass. Dev-dependencies
/// are therefore held to exactly the same rule as dependencies, including
/// siblings whose dev edge is the only one there is.
#[test]
fn every_sibling_is_the_release_the_pinned_engine_resolves() {
    let lock = read("Cargo.lock");
    for sibling in [
        "oneagentgraph",
        "onejudge",
        "onevcs",
        "onetaskgraph-core",
        "onetaskgraph-plugin-api",
    ] {
        let ours = locked_dependency(&lock, "onepipeline-ui", sibling);
        let theirs = locked_dependency(&lock, "onepipeline", sibling);
        assert_eq!(
            ours, theirs,
            "this crate resolves {sibling} {ours} and the pinned onepipeline resolves \
             {theirs}, so the vocabulary the suite gates against is not the one the records \
             reaching this crate were written by"
        );
    }
}

/// The engine release this crate links, which `Cargo.toml` must require exactly
/// and `Cargo.lock` must resolve once.
///
/// Stated here rather than read off either file, for the reason
/// [`STORE_RELEASE`] is: the requirement and the lock are what it checks, and the
/// comparison of the two above passes for any release both moved to together —
/// including one whose adopted runs write their plan's home nothing. It moves
/// with the `onepipeline` pin and [`STORE_RELEASE`], as one change.
const ENGINE_RELEASE: &str = "0.144.2";

/// Where the lock must resolve [`ENGINE_RELEASE`] from: crates.io, which serves
/// the release a crates.io consumer and the sibling CLI `just bootstrap`
/// provisions both reach. A git commit can carry the same version number while
/// its library is another, so the version alone cannot tell the two apart.
const ENGINE_SOURCE: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// Every way `lock` and `manifest` fail to link exactly [`ENGINE_RELEASE`] of the
/// engine, as a reader would be told them: a requirement that is not that release
/// exactly, a lock that resolves it at another release or more than one, and a
/// resolution from anywhere but [`ENGINE_SOURCE`].
fn engine_identity_disagreements(lock: &str, manifest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let manifest: toml::Table = toml::from_str(manifest).expect("Cargo.toml parses");
    let exact = format!("={ENGINE_RELEASE}");
    let requirement = manifest["dependencies"]
        .get("onepipeline")
        .and_then(requirement_of);
    if requirement != Some(exact.as_str()) {
        found.push(format!(
            "Cargo.toml requires onepipeline as {requirement:?}, not exactly {exact}"
        ));
    }
    let lock: toml::Table = toml::from_str(lock).expect("Cargo.lock parses");
    let engines: Vec<&toml::Value> = lock["package"]
        .as_array()
        .expect("the lock lists packages")
        .iter()
        .filter(|package| package["name"].as_str() == Some("onepipeline"))
        .collect();
    let versions: BTreeSet<&str> = engines
        .iter()
        .map(|package| package["version"].as_str().expect("a package version"))
        .collect();
    for package in &engines {
        let source = package.get("source").and_then(toml::Value::as_str);
        if source != Some(ENGINE_SOURCE) {
            found.push(format!(
                "the lock resolves onepipeline {} from {source:?}, not {ENGINE_SOURCE}",
                package["version"].as_str().expect("a package version")
            ));
        }
    }
    if versions.is_empty() {
        found.push("the lock resolves no onepipeline".to_owned());
    }
    if versions.len() > 1 {
        found.push(format!(
            "the lock resolves onepipeline at {} releases, {versions:?}, where the binary links one",
            versions.len()
        ));
    }
    for version in versions
        .iter()
        .filter(|version| **version != ENGINE_RELEASE)
    {
        found.push(format!(
            "the lock resolves onepipeline {version}, not the engine release {ENGINE_RELEASE}"
        ));
    }
    found
}

/// The manifest and lock link exactly the engine release this crate was proven
/// against.
#[test]
fn the_manifest_and_lock_link_exactly_the_engine_release() {
    let disagrees = engine_identity_disagreements(&read("Cargo.lock"), &read("Cargo.toml"));
    assert!(
        disagrees.is_empty(),
        "the engine this crate links is not {ENGINE_RELEASE}, once: {}",
        disagrees.join("; ")
    );
}

/// A manifest and lock that moved to another engine together — so the
/// requirement-against-lock comparison above passes — are refused naming the
/// release, as is a lock that resolves a second release of the engine.
#[test]
fn an_engine_moved_together_or_resolved_twice_is_refused_naming_it() {
    let lock = read("Cargo.lock");
    let manifest = read("Cargo.toml");
    let moved_to = "0.83.0";
    let entry = format!("name = \"onepipeline\"\nversion = \"{ENGINE_RELEASE}\"\n");
    assert_eq!(lock.matches(&entry).count(), 1, "one onepipeline entry");
    let moved_lock = lock.replace(
        &entry,
        &format!("name = \"onepipeline\"\nversion = \"{moved_to}\"\n"),
    );
    let requirement = format!("onepipeline = \"={ENGINE_RELEASE}\"");
    assert_eq!(
        manifest.matches(&requirement).count(),
        1,
        "one onepipeline requirement"
    );
    let moved_manifest = manifest.replace(&requirement, &format!("onepipeline = \"={moved_to}\""));

    // Moved together, the two still agree with each other — the case the
    // comparison of requirement and lock cannot see.
    assert_eq!(
        dependency_requirement(&moved_manifest, "onepipeline"),
        format!("={}", locked_version(&moved_lock, "onepipeline"))
    );
    let mut moved = engine_identity_disagreements(&moved_lock, &moved_manifest);
    moved.sort();
    assert_eq!(
        moved,
        [
            format!(
                "Cargo.toml requires onepipeline as Some(\"={moved_to}\"), not exactly ={ENGINE_RELEASE}"
            ),
            format!("the lock resolves onepipeline {moved_to}, not the engine release {ENGINE_RELEASE}"),
        ]
    );

    let twice = format!(
        "{lock}\n[[package]]\nname = \"onepipeline\"\nversion = \"0.79.1\"\n\
         source = \"{ENGINE_SOURCE}\"\n"
    );
    let mut doubled = engine_identity_disagreements(&twice, &manifest);
    doubled.sort();
    assert_eq!(
        doubled,
        [
            format!("the lock resolves onepipeline 0.79.1, not the engine release {ENGINE_RELEASE}"),
            format!(
                "the lock resolves onepipeline at 2 releases, {{\"{ENGINE_RELEASE}\", \"0.79.1\"}}, \
                 where the binary links one"
            ),
        ]
    );
}

/// A lock resolving the engine's own release number from a git commit is refused
/// naming where it came from: the version agrees and the requirement agrees, so
/// the source is the only thing that tells them apart.
#[test]
fn the_same_engine_release_from_another_source_is_refused_naming_it() {
    let lock = read("Cargo.lock");
    let manifest = read("Cargo.toml");
    let git = "git+https://github.com/nickderobertis/onepipeline?rev=f06d041c5e3e398d348858207d9f8e5d9add017a#f06d041c5e3e398d348858207d9f8e5d9add017a";
    let entry = format!(
        "name = \"onepipeline\"\nversion = \"{ENGINE_RELEASE}\"\nsource = \"{ENGINE_SOURCE}\""
    );
    assert_eq!(lock.matches(&entry).count(), 1, "one pinned engine source");
    let from_git = lock.replace(
        &entry,
        &format!("name = \"onepipeline\"\nversion = \"{ENGINE_RELEASE}\"\nsource = \"{git}\""),
    );
    assert_eq!(
        engine_identity_disagreements(&from_git, &manifest),
        [format!(
            "the lock resolves onepipeline {ENGINE_RELEASE} from Some(\"{git}\"), not {ENGINE_SOURCE}"
        )]
    );
}

/// The plan-store release this crate's pinned engine links, which every
/// `onetaskgraph-*` crate in the lock must be.
///
/// Stated here rather than read off either edge, because the edges are what it
/// checks: `onepipeline` pins the family exactly and this crate's dev-dependencies
/// follow it, so a lock where both moved to another store together would satisfy
/// a comparison of the two and still link a store whose closure handling nothing
/// here was proven against. It moves with the `onepipeline` pin, as one change, to
/// the store release that engine links.
const STORE_RELEASE: &str = "0.23.0";

/// The members of the plan-store family the shipped binary cannot be without:
/// the store itself, the plugin boundary, and the GitHub plugin a board is read
/// and its closures written through.
const STORE_MEMBERS: [&str; 3] = [
    "onetaskgraph-core",
    "onetaskgraph-plugin-api",
    "onetaskgraph-github-projects",
];

/// Every way `lock` and `manifest` fail to link exactly [`STORE_RELEASE`] of the
/// plan store, as a reader would be told them: a family member at another
/// release, a member resolved at more than one, a required member missing, an
/// engine edge to another release, or a dev-dependency on any member pinned to
/// anything but that release exactly, as a plain string or a table's `version`.
fn store_identity_disagreements(lock: &str, manifest: &str) -> Vec<String> {
    let lock: toml::Table = toml::from_str(lock).expect("Cargo.lock parses");
    let mut releases: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut engine_edges: Vec<String> = Vec::new();
    for package in lock["package"].as_array().expect("the lock lists packages") {
        let name = package["name"].as_str().expect("a package name");
        let version = package["version"].as_str().expect("a package version");
        if name.starts_with("onetaskgraph-") {
            releases
                .entry(name.to_owned())
                .or_default()
                .insert(version.to_owned());
        }
        if name == "onepipeline" {
            for edge in package
                .get("dependencies")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
            {
                if edge.starts_with("onetaskgraph-") {
                    engine_edges.push(edge.to_owned());
                }
            }
        }
    }
    let mut found = Vec::new();
    for member in STORE_MEMBERS {
        if !releases.contains_key(member) {
            found.push(format!("the lock resolves no {member}"));
        }
    }
    for (name, versions) in &releases {
        if versions.len() > 1 {
            found.push(format!(
                "the lock resolves {name} at {} releases, {versions:?}, where the binary links one",
                versions.len()
            ));
        }
        for version in versions.iter().filter(|version| *version != STORE_RELEASE) {
            found.push(format!(
                "the lock resolves {name} {version}, not the store release {STORE_RELEASE}"
            ));
        }
    }
    // An edge names a version only when the lock holds more than one of that
    // crate, and any version it names is one the binary would link.
    for edge in &engine_edges {
        if let Some((name, version)) = edge.split_once(' ') {
            if version != STORE_RELEASE {
                found.push(format!(
                    "onepipeline resolves {name} {version}, not the store release {STORE_RELEASE}"
                ));
            }
        }
    }
    let manifest: toml::Table = toml::from_str(manifest).expect("Cargo.toml parses");
    let exact = format!("={STORE_RELEASE}");
    let dev = manifest["dev-dependencies"]
        .as_table()
        .expect("Cargo.toml has dev-dependencies");
    let mut members: BTreeSet<&str> = ["onetaskgraph-core", "onetaskgraph-plugin-api"].into();
    members.extend(
        dev.keys()
            .map(String::as_str)
            .filter(|name| name.starts_with("onetaskgraph-")),
    );
    for member in members {
        let requirement = dev.get(member).and_then(requirement_of);
        if requirement != Some(exact.as_str()) {
            found.push(format!(
                "Cargo.toml requires {member} as {requirement:?}, not exactly {exact}"
            ));
        }
    }
    found
}

/// The lock links exactly one release of every `onetaskgraph-*` crate, and it is
/// the store release the pinned engine links.
#[test]
fn the_lock_links_exactly_one_release_of_the_plan_store_and_it_is_the_engines() {
    let disagrees = store_identity_disagreements(&read("Cargo.lock"), &read("Cargo.toml"));
    assert!(
        disagrees.is_empty(),
        "the plan store this crate links is not {STORE_RELEASE}, once: {}",
        disagrees.join("; ")
    );
}

/// A lock and manifest that moved to another store together — every edge
/// agreeing, so the sibling comparison above passes — are refused naming the
/// release, as is a lock that resolves a second release of one member.
#[test]
fn a_plan_store_moved_together_or_resolved_twice_is_refused_naming_it() {
    let lock = read("Cargo.lock");
    let manifest = read("Cargo.toml");
    let moved_to = "0.9.1";
    let mut moved_lock = lock.clone();
    for member in ["onetaskgraph-core", "onetaskgraph-plugin-api"] {
        let entry = format!("name = \"{member}\"\nversion = \"{STORE_RELEASE}\"\n");
        assert_eq!(moved_lock.matches(&entry).count(), 1, "one {member} entry");
        moved_lock = moved_lock.replace(
            &entry,
            &format!("name = \"{member}\"\nversion = \"{moved_to}\"\n"),
        );
    }
    let moved_manifest = manifest.replace(
        &format!("= \"={STORE_RELEASE}\""),
        &format!("= \"={moved_to}\""),
    );
    let mut moved = store_identity_disagreements(&moved_lock, &moved_manifest);
    moved.sort();
    assert_eq!(
        moved,
        [
            format!("Cargo.toml requires onetaskgraph-core as Some(\"={moved_to}\"), not exactly ={STORE_RELEASE}"),
            format!("Cargo.toml requires onetaskgraph-linear as Some(\"={moved_to}\"), not exactly ={STORE_RELEASE}"),
            format!("Cargo.toml requires onetaskgraph-plugin-api as Some(\"={moved_to}\"), not exactly ={STORE_RELEASE}"),
            format!("the lock resolves onetaskgraph-core {moved_to}, not the store release {STORE_RELEASE}"),
            format!("the lock resolves onetaskgraph-plugin-api {moved_to}, not the store release {STORE_RELEASE}"),
        ]
    );

    let twice = format!(
        "{lock}\n[[package]]\nname = \"onetaskgraph-plugin-api\"\nversion = \"0.7.3\"\n\
         source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
    );
    let mut doubled = store_identity_disagreements(&twice, &manifest);
    doubled.sort();
    assert_eq!(
        doubled,
        [
            format!("the lock resolves onetaskgraph-plugin-api 0.7.3, not the store release {STORE_RELEASE}"),
            format!(
                "the lock resolves onetaskgraph-plugin-api at 2 releases, {:?}, \
                 where the binary links one",
                BTreeSet::from(["0.7.3", STORE_RELEASE])
            ),
        ]
    );
}

/// The oneharness history store is read by linking its library, never by
/// spawning its CLI.
///
/// Both halves matter and only one of them is visible in a manifest. A
/// `oneharness_session` artifact's bytes live in a store this crate does not
/// own, and the two ways to reach them are not equivalent: the library reads,
/// while the CLI is a program on `PATH` whose version nothing here pins, whose
/// arguments are a second contract, and whose lookups reconcile the store's own
/// index. So the requirement is declared under `[dependencies]` — not
/// `[dev-dependencies]`, which would leave the shipped binary unable to serve
/// one — and no source or suite spawns a `oneharness` process.
#[test]
fn the_history_store_is_read_by_linking_its_library_and_never_by_spawning_its_cli() {
    let requirement = dependency_requirement(&read("Cargo.toml"), "oneharness-core");
    assert!(
        !requirement.is_empty(),
        "oneharness-core is declared with no version requirement"
    );
    // The reader and the producer of the pointer it resolves must be the same
    // release of that library, and the requirement string alone cannot say so:
    // a caret admits a whole 0.x line and nothing reconciles the two ends. The
    // lockfile does — it records what each side resolved — so this reads both
    // edges rather than restating one of them in prose.
    let lock = read("Cargo.lock");
    let resolved = |package: &str| locked_dependency(&lock, package, "oneharness-core");
    assert_eq!(
        resolved("onepipeline-ui"),
        resolved("oneagentgraph"),
        "this crate reads the oneharness history store through a different release of \
         oneharness-core than `oneagentgraph`, which writes the pointer into it"
    );
    for path in files_under("src")
        .into_iter()
        .chain(files_under("tests"))
        .filter(|path| path.ends_with(".rs"))
    {
        let source = read(&path);
        // Spelled in halves so this assertion is not itself a hit. What it looks
        // for is the program being *run* — the spawn spellings — rather than the
        // word, which is also a directory in the store's own default path.
        let program = format!("{}{}", "onehar", "ness");
        for spawned in [
            format!("new(\"{program}"),
            format!("arg(\"{program}"),
            format!("args([\"{program}"),
        ] {
            assert!(
                !source.contains(&spawned),
                "{path} names the `{program}` program as a string: its history store is \
                 read by linking that library, and a process is a second contract \
                 nothing here pins"
            );
        }
    }
}

/// Directories whose every file reaches a published artifact, so a file added to
/// one has to be covered without anyone remembering this test exists.
const ARTIFACT_TREES: &[&str] = &[
    "src",
    "apps/dag-ui/src",
    "packages/dag-layout/src",
    "packages/dag-model/src",
    "packages/telemetry-client/src",
    "npm/onepipeline-api-cli/bin",
];

/// Single files a published artifact ships, or is described by.
const ARTIFACT_FILES: &[&str] = &[
    "README.md",
    "LICENSE",
    "docs/contract.md",
    "pyproject.toml",
    "npm/onepipeline-api-cli/package.json",
    "npm/onepipeline-ui/package.json",
    "npm/onepipeline-ui/README.md",
    // The per-platform packages have no committed manifest: this is the only
    // source of the bytes theirs is written from.
    "scripts/npm-build.mjs",
    // Where those packages carry the binary's SBOM, which npm-build.mjs imports.
    "scripts/sbom.mjs",
    // The Linux wheels are compiled by this, in the image and with the
    // prerequisites and maturin invocation it names.
    "scripts/build-linux-wheel.sh",
    // What Vite emits into the frontend bundle is decided by these, and what it
    // inlines is pinned by the lockfile.
    "apps/dag-ui/index.html",
    "apps/dag-ui/vite.config.ts",
    "apps/dag-ui/tsconfig.json",
    "apps/dag-ui/package.json",
    "tsconfig.base.json",
    "package.json",
    "bun.lock",
];

/// Every package of this crate's graph over `edges`, as the features one build of it is
/// compiled with.
#[cfg(target_os = "linux")]
fn compiled_features(edges: &str) -> Vec<(String, String)> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let listed = std::process::Command::new(cargo)
        .args(["tree", "--offline", "--locked", "--no-dedupe", "--prefix"])
        .args(["none", "--format", "{p}|{f}", "--edges", edges])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree runs");
    assert!(
        listed.status.success(),
        "cargo tree --edges {edges}: {}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let mut packages: Vec<(String, String)> = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| line.split_once('|'))
        .map(|(package, features)| (package.to_owned(), features.to_owned()))
        .collect();
    packages.sort();
    packages.dedup();
    packages
}

/// Cargo unifies features over what it builds together, so a dev-dependency that turns on
/// a feature the server's own build leaves off has the tests compile that crate, and every
/// crate above it, a second time. `assert_cmd` alone did that to the engine: with two more
/// like it, 283 CPU-seconds of every cold `test-linux` (docs/linux-cold-cache-timing.md).
#[cfg(target_os = "linux")]
#[test]
fn the_tests_link_the_crates_the_server_compiled_but_for_the_budget_generator() {
    let server = compiled_features("normal,build");
    let recompiled: Vec<(String, String)> = compiled_features("normal,build,dev")
        .into_iter()
        .filter(|built| !server.contains(built))
        .filter(|(package, _)| server.iter().any(|(held, _)| held == package))
        .map(|(package, features)| {
            let name = package.split(' ').next().unwrap_or_default().to_owned();
            (name, features)
        })
        .collect();
    assert_eq!(
        recompiled,
        [("onebudgetspec-core".to_owned(), "testing".to_owned())],
        "a dev-dependency changes the features these crates compile with; drop the feature, \
         or the dependency that asks for it"
    );
}

/// The files `cargo package` would upload, which is exactly the set release-plz
/// diffs to decide a release is due — spelled the way `files_under` spells one.
fn packaged_files() -> Vec<String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let listed = std::process::Command::new(cargo)
        // `--offline` and `--locked` because the gate is offline and
        // deterministic; `just bootstrap` has fetched everything this resolves.
        // `--allow-dirty` because a working tree under review is usually dirty.
        .args([
            "package",
            "--list",
            "--offline",
            "--locked",
            "--allow-dirty",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo is on PATH");
    assert!(
        listed.status.success(),
        "cargo package --list failed:\n{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    String::from_utf8(listed.stdout)
        .expect("utf-8 file list")
        .lines()
        // `--list` prints each path the way the host spells one, so on Windows the
        // separators are backslashes — even though the tarball it is describing
        // always uses `/`, and so does the `include` glob that selected the file.
        // Normalised here rather than at the comparison, so this stays a list of
        // packaged files and not a list of Windows ones.
        .map(|line| line.replace('\\', "/"))
        .collect()
}

/// Every file under `directory`, relative to the repository root and spelled the
/// way `cargo package --list` spells one.
///
/// `AGENTS.md` is the one thing skipped: those are instructions to whoever works
/// on the tree next, they reach no artifact, and registries reject the
/// `CLAUDE.md` symlink beside the root one anyway.
fn files_under(directory: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(directory);
    let mut found = Vec::new();
    let mut pending = vec![root.clone()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|err| panic!("read {dir:?}: {err}")) {
            let path = entry.expect("read a directory entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.file_name().is_some_and(|name| name != "AGENTS.md") {
                let relative = path.strip_prefix(&root).expect("a path under the root");
                let relative = relative.to_str().expect("utf-8 path").replace('\\', "/");
                found.push(format!("{directory}/{relative}"));
            }
        }
    }
    assert!(!found.is_empty(), "{directory} holds no files");
    found
}

/// The packaged set is release-plz's only signal that a release is due: it opens
/// no release PR unless one of these files changed. This repository stamps one
/// version onto three deliverables, so anything whose bytes reach any of them has
/// to be in here — the alternative is what happened to v0.2.0 and v0.3.0, where
/// the fixes lived under `apps/dag-ui/` and no release was ever cut for them.
#[test]
fn every_file_a_published_artifact_ships_is_a_packaged_file() {
    let packaged = packaged_files();
    let mut missing = Vec::new();
    for path in ARTIFACT_TREES
        .iter()
        .flat_map(|tree| files_under(tree))
        .chain(ARTIFACT_FILES.iter().map(|path| (*path).to_owned()))
    {
        if !packaged.contains(&path) {
            missing.push(path);
        }
    }
    missing.sort();
    assert!(
        missing.is_empty(),
        "a change to these files would ship in a release but cannot cut one — \
         add them to `include` in Cargo.toml:\n  {}",
        missing.join("\n  ")
    );
}

/// Release-plz watches packaged files, so changes to the library build targets
/// must be able to cut the release whose browser view they build.
#[test]
fn workspace_library_build_targets_can_trigger_a_release() {
    let packaged = packaged_files();
    let targets: Vec<_> = files_under("packages")
        .into_iter()
        .filter(|path| path.ends_with("/project.json"))
        .collect();
    assert!(!targets.is_empty(), "no workspace library targets found");
    for target in targets {
        assert!(
            packaged.contains(&target),
            "{target} cannot trigger a release"
        );
    }
}

/// The pictures `README.md` embeds, by their path from the repository root.
///
/// Read out of the document rather than listed here: the set is whichever images the
/// README actually references, and a list beside it is a second one to keep in step.
fn readme_pictures() -> Vec<String> {
    let readme = read("README.md");
    let mut found = Vec::new();
    for line in readme.lines() {
        let Some((_, rest)) = line.split_once("](") else {
            continue;
        };
        let Some((path, _)) = rest.split_once(')') else {
            continue;
        };
        if path.ends_with(".png") {
            found.push(path.to_owned());
        }
    }
    found
}

/// Every picture the README embeds is committed here, and none of them ships.
///
/// Two decisions, and they are the same decision read from both ends.
///
/// The paths are **relative**, so each one resolves to a file of this repository and
/// the document renders from a checkout — which is also what makes the capture gate
/// mean anything, since the images a reader sees are the ones `screencomp classify`
/// hashes rather than a copy somebody uploaded somewhere.
///
/// They are deliberately **not** in `include`, which is the one place in this
/// repository where leaving something out is the considered answer rather than the
/// oversight that stranded v0.2.0 and v0.3.0. Two reasons, pointing the same way.
/// crates.io resolves a relative link in a rendered README against the repository, so
/// the pictures appear there without a megabyte and a half of PNG riding along in
/// every `cargo install` — `llmlint` ships its README and not its `docs/screenshots`
/// for exactly this reason. And `include` is release-plz's release trigger: packaging
/// them would cut a version for a re-blessed screenshot that changed no byte any
/// artifact runs, while leaving them out lets the rendered README pick up a new
/// picture from the default branch with no release at all.
#[test]
fn every_readme_picture_is_committed_here_and_none_of_them_ships() {
    let pictures = readme_pictures();
    assert!(
        pictures.len() >= 2,
        "README.md embeds no pictures; the view it documents is the one thing in this \
         repository a reader looks at rather than reads"
    );
    let packaged = packaged_files();
    for picture in &pictures {
        assert!(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(picture)
                .is_file(),
            "README.md embeds {picture}, which is not a file of this repository"
        );
        assert!(
            !packaged.contains(picture),
            "{picture} is packaged; the README's pictures are resolved from the \
             repository rather than shipped, and packaging one makes a re-blessed \
             screenshot cut a release"
        );
    }
}

fn npm_build(args: &[&str]) -> std::process::Output {
    std::process::Command::new("node")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/npm-build.mjs"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("node is on PATH")
}

#[test]
fn the_assembled_launcher_pins_every_platform_package_to_the_crate_version() {
    let out = tempfile::tempdir().expect("temp dir");
    let built = npm_build(&[
        "launcher",
        "--out",
        out.path().to_str().expect("utf-8 path"),
    ]);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let dir = PathBuf::from(String::from_utf8(built.stdout).expect("utf-8 path").trim());

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(dir.join("package.json")).expect("read manifest"))
            .expect("parse manifest");
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        manifest["version"], version,
        "the launcher carries a version of its own"
    );
    // Pinned exactly, so an install can never pair a launcher with a stale
    // binary — the failure npm's own semver resolution would otherwise allow.
    let optional = manifest["optionalDependencies"]
        .as_object()
        .expect("optionalDependencies");
    assert!(!optional.is_empty());
    for (name, pinned) in optional {
        assert_eq!(pinned, version, "{name} is not pinned to this version");
    }
}

#[test]
fn npm_build_refuses_a_target_it_has_no_platform_package_for() {
    let out = npm_build(&[
        "platform",
        "--target",
        "riscv64gc-unknown-linux-gnu",
        "--binary",
        "/dev/null",
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unknown target"), "{stderr}");
    assert!(stderr.contains("ACTION:"), "{stderr}");
}

/// Run the committed launcher as if node reported `platform`/`arch`. Only the
/// host node describes is doubled — no Intel Mac runs here — and the launcher,
/// its package resolution and its exit are the real ones.
fn launcher_on(platform: &str, arch: &str) -> std::process::Output {
    let scratch = tempfile::tempdir().expect("temp dir");
    let preload = scratch.path().join("host.cjs");
    fs::write(
        &preload,
        format!(
            "Object.defineProperty(process, 'platform', {{ value: '{platform}' }});\n\
             Object.defineProperty(process, 'arch', {{ value: '{arch}' }});\n"
        ),
    )
    .expect("write preload");
    std::process::Command::new("node")
        .arg("--require")
        .arg(&preload)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("npm/{WRAPPER}/bin/{COMMAND}.js")))
        .arg("--version")
        .output()
        .expect("node is on PATH")
}

#[test]
fn the_launcher_refuses_intel_macos_rather_than_looking_for_a_package_no_release_ships() {
    let intel = launcher_on("darwin", "x64");
    assert_eq!(intel.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&intel.stderr);
    assert!(
        stderr.contains("Intel macOS is no longer supported"),
        "{stderr}"
    );
    assert!(!stderr.contains("is not installed"), "{stderr}");
    assert!(stderr.contains("pip install"), "{stderr}");

    // The same doubled host on Apple Silicon reaches package resolution, which
    // is what proves the refusal above came from the platform and not the preload.
    let silicon = launcher_on("darwin", "arm64");
    assert_eq!(silicon.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&silicon.stderr);
    assert!(
        stderr.contains("onepipeline-api-cli-darwin-arm64 is not installed"),
        "{stderr}"
    );
}

/// The committed launcher, installed into a scratch `node_modules` beside one
/// platform package per release target, each carrying a stand-in binary that
/// prints which package it came from. Run as if node reported `platform`/`arch`,
/// what it prints is which package the launcher resolved and executed.
#[cfg(unix)]
fn launcher_resolving_on(platform: &str, arch: &str) -> std::process::Output {
    launcher_running(
        platform,
        arch,
        "#!/bin/sh\necho \"resolved {package} $*\"\n",
        0o755,
    )
}

/// The committed launcher over stand-in platform packages whose binary is the
/// script `stand_in` (`{package}` naming the package it sits in) with file mode
/// `mode`, run as if node reported `platform`/`arch` with `--version`.
#[cfg(unix)]
fn launcher_running(platform: &str, arch: &str, stand_in: &str, mode: u32) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt;
    launcher_over(platform, arch, |path, package| {
        fs::write(path, stand_in.replace("{package}", package)).expect("stand-in binary");
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("file mode");
    })
}

/// The committed launcher over stand-in platform packages whose binary path
/// `place` fills however a broken install might (or leaves empty), given the
/// path and the package it sits in, run as if node reported `platform`/`arch`
/// with `--version`.
#[cfg(unix)]
fn launcher_over(platform: &str, arch: &str, place: impl Fn(&Path, &str)) -> std::process::Output {
    let scratch = tempfile::tempdir().expect("temp dir");
    let modules = scratch.path().join("node_modules");
    let manifest: serde_json::Value =
        serde_json::from_str(&read(&format!("npm/{WRAPPER}/package.json"))).expect("manifest");
    for package in manifest["optionalDependencies"]
        .as_object()
        .expect("optional dependencies")
        .keys()
    {
        let bin = modules.join(package).join("bin");
        fs::create_dir_all(&bin).expect("platform package");
        fs::write(
            modules.join(package).join("package.json"),
            format!("{{\"name\":\"{package}\",\"version\":\"0.0.0\"}}"),
        )
        .expect("platform manifest");
        for name in [COMMAND.to_owned(), format!("{COMMAND}.exe")] {
            place(&bin.join(name), package);
        }
    }
    let launcher = modules.join(WRAPPER).join("bin");
    fs::create_dir_all(&launcher).expect("launcher package");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("npm/{WRAPPER}/bin/{COMMAND}.js")),
        launcher.join(format!("{COMMAND}.js")),
    )
    .expect("copy the committed launcher");
    // Beside it the manifest every install carries, which the launcher reads the
    // Node range it names from.
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("npm/{WRAPPER}/package.json")),
        modules.join(WRAPPER).join("package.json"),
    )
    .expect("copy the committed manifest");
    let preload = scratch.path().join("host.cjs");
    fs::write(
        &preload,
        format!(
            "Object.defineProperty(process, 'platform', {{ value: '{platform}' }});\n\
             Object.defineProperty(process, 'arch', {{ value: '{arch}' }});\n"
        ),
    )
    .expect("write preload");
    std::process::Command::new("node")
        .arg("--require")
        .arg(&preload)
        .arg(launcher.join(format!("{COMMAND}.js")))
        .arg("--version")
        .output()
        .expect("node is on PATH")
}

/// The launcher resolves and runs the platform package of every released
/// target — arm64 Linux among them again, after v0.40.0 through v0.41.0
/// refused it — and offers a platform it resolves none of the other installs.
#[cfg(unix)]
#[test]
fn the_launcher_resolves_every_released_platform_arm64_linux_included() {
    for (platform, arch) in [
        ("linux", "x64"),
        ("linux", "arm64"),
        ("darwin", "arm64"),
        ("win32", "x64"),
    ] {
        let run = launcher_resolving_on(platform, arch);
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert_eq!(
            run.status.code(),
            Some(0),
            "{platform}-{arch}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(
            stdout.trim(),
            format!("resolved onepipeline-api-cli-{platform}-{arch} --version"),
            "{platform}-{arch}"
        );
    }
    let launcher = read(&format!("npm/{WRAPPER}/bin/{COMMAND}.js"));
    assert!(
        !launcher.contains("arm64 Linux is no longer supported"),
        "the launcher still refuses arm64 Linux"
    );
}

/// Where the launcher execs the binary, the binary starts with the signal
/// dispositions a shell would give it rather than node's.
///
/// An ignored signal stays ignored across exec, and node ignores `SIGPIPE` and
/// `SIGXFSZ` at startup — so without the reset, a server writing to a closed
/// pipe or past a file-size limit would carry on where run any other way it is
/// ended. The stand-in sends itself each signal: under the default disposition
/// that ends it, and what the caller observes is that signal.
#[cfg(unix)]
#[test]
fn the_launcher_execs_the_binary_with_the_default_signal_dispositions() {
    use std::os::unix::process::ExitStatusExt;
    for (name, number) in [("PIPE", libc::SIGPIPE), ("XFSZ", libc::SIGXFSZ)] {
        let run = launcher_running(
            "linux",
            "x64",
            &format!("#!/bin/sh\nulimit -c 0\nkill -{name} $$\necho \"survived SIG{name}\"\n"),
            0o755,
        );
        assert_eq!(
            run.status.signal(),
            Some(number),
            "SIG{name} did not end the binary the launcher ran, so it inherited node's disposition: \
             {:?}, stdout {:?}",
            run.status,
            String::from_utf8_lossy(&run.stdout)
        );
    }
}

/// A platform binary the kernel refuses to run fails the command with a
/// diagnostic naming the launch and the reinstall, not a node crash report —
/// on every node `engines` admits, including the 22 and 24 lines, whose
/// `process.execve` aborts the process on a refusal rather than throwing.
#[cfg(unix)]
#[test]
fn the_launcher_reports_a_binary_it_cannot_run() {
    let run = launcher_running("linux", "x64", "#!/bin/sh\necho ran\n", 0o644);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{:?}: {stderr}", run.status);
    assert!(
        stderr.contains("onepipeline-api: failed to launch the onepipeline-api binary")
            && stderr.contains("Reinstall onepipeline-api-cli."),
        "{stderr}"
    );
    assert!(
        !stderr.contains("needs Node"),
        "a broken install was blamed on the node running it: {stderr}"
    );
    assert!(
        !stderr.contains("    at "),
        "the launcher threw instead: {stderr}"
    );
    assert!(run.stdout.is_empty(), "the stand-in ran: {:?}", run.stdout);
}

/// A platform package whose binary is missing, or is a directory, fails the
/// command with the same diagnostic: the install is broken, whatever node runs
/// it, and nothing is started.
#[cfg(unix)]
#[test]
fn the_launcher_reports_a_platform_binary_that_is_missing_or_not_a_file() {
    for (shape, run) in [
        ("missing", launcher_over("linux", "x64", |_, _| {})),
        (
            "a directory",
            launcher_over("linux", "x64", |path, _| {
                fs::create_dir(path).expect("a directory where the binary goes");
            }),
        ),
    ] {
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert_eq!(
            run.status.code(),
            Some(1),
            "{shape}: {:?}: {stderr}",
            run.status
        );
        assert!(
            stderr.contains("onepipeline-api: failed to launch the onepipeline-api binary")
                && stderr.contains("Reinstall onepipeline-api-cli.")
                && !stderr.contains("needs Node"),
            "{shape}: {stderr}"
        );
        assert!(
            !stderr.contains("    at "),
            "{shape}: the launcher threw instead: {stderr}"
        );
    }
}

/// An executable file the kernel still refuses (`ENOEXEC`: no format it
/// recognises, as a truncated download or a binary for another architecture
/// is) reaches `process.execve` itself. A node that throws for that gets the
/// launcher's diagnostic; one that aborts instead — the 22 and 24 lines — ends
/// with node's own report naming the errno. On either, nothing runs.
#[cfg(unix)]
#[test]
fn the_launcher_reports_a_binary_only_the_kernel_refuses() {
    use std::os::unix::fs::PermissionsExt;
    let throws = std::process::Command::new("node")
        .args([
            "-e",
            "try { process.execve('/') } catch { process.exit(3) }",
        ])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("node is on PATH")
        .code()
        == Some(3);
    let run = launcher_over("linux", "x64", |path, _| {
        fs::write(path, "not a program\n").expect("stand-in binary");
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("file mode");
    });
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.stdout.is_empty(), "something ran: {:?}", run.stdout);
    assert!(stderr.contains("ENOEXEC"), "{:?}: {stderr}", run.status);
    if throws {
        assert_eq!(run.status.code(), Some(1), "{:?}: {stderr}", run.status);
        assert!(
            stderr.contains("onepipeline-api: failed to launch the onepipeline-api binary")
                && stderr.contains("Reinstall onepipeline-api-cli.")
                && !stderr.contains("needs Node"),
            "{stderr}"
        );
    } else {
        assert!(
            !run.status.success(),
            "a refused exec reported success: {stderr}"
        );
    }
}

// A repository that declares no release target releases nothing as far as the
// mechanism sequencing work across repositories is concerned: a dependency
// landing here would earn a consumer no hold at all, silently. So
// `release-targets.toml` declares what this repository publishes, and the
// assertions below derive the published set from the release configuration
// *itself* — the workflow that publishes, the manifests it publishes under, and
// the script that writes the manifests it generates. A hand-written inventory is
// the thing that goes stale without saying so, which is the whole failure this
// declaration exists to stop.

/// The registries a release target may be qualified by.
const REGISTRIES: &[&str] = &["crate", "pypi", "npm"];

/// Every job `release.yml` declares, at the one indentation `jobs:` nests them
/// at.
///
/// Enumerated rather than looked for by name: a new publishing job is a new
/// artifact, and it has to reach [`published_names`] as something that fails
/// rather than as something nobody thought to look for.
fn workflow_jobs(workflow: &str) -> Vec<String> {
    workflow
        .lines()
        .skip_while(|line| *line != "jobs:")
        .filter_map(|line| {
            let id = line.strip_prefix("  ")?.strip_suffix(':')?;
            (!id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .then(|| id.to_owned())
        })
        .collect()
}

/// The lines of `release.yml` that are one job: its id, and everything nested
/// under it up to the next thing declared beside it.
fn workflow_job(workflow: &str, job: &str) -> String {
    let header = format!("  {job}:");
    let mut lines = workflow.lines().skip_while(|line| **line != *header);
    let first = lines
        .next()
        .unwrap_or_else(|| panic!("release.yml declares no `{job}` job"));
    std::iter::once(first)
        .chain(lines.take_while(|line| {
            line.strip_prefix("  ")
                .is_none_or(|rest| rest.starts_with(' ') || rest.is_empty())
        }))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The committed package directory `scripts/npm-build.mjs` assembles `mode`
/// from, read out of that mode's own function.
///
/// The directory is where the published name comes from — the manifest in it is
/// shipped verbatim — so this follows the script to it rather than restating it.
fn npm_build_source_dir(build: &str, mode: &str) -> String {
    let mut characters = mode.chars();
    let function = format!(
        "function build{}{}(",
        characters.next().expect("a mode name").to_ascii_uppercase(),
        characters.as_str()
    );
    let (_, body) = build
        .split_once(&function)
        .unwrap_or_else(|| panic!("scripts/npm-build.mjs has no `{function})`"));
    let body = body.split("\nfunction ").next().expect("a function body");
    // `const src = ...` and not merely the first `npm/` path in the body: the
    // output root is written just above it and is `npm/dist`, which is a
    // directory this reads nothing from and a package nobody publishes.
    let (_, source) = body
        .split_once("const src = join(REPO_ROOT, \"npm\", \"")
        .unwrap_or_else(|| panic!("`{function})` assembles no committed package under npm/"));
    source
        .split_once('"')
        .expect("an unterminated directory name")
        .0
        .to_owned()
}

/// The npm package name `scripts/npm-build.mjs` generates for a Rust target.
///
/// A platform package has no committed manifest, so the script's own template
/// and its target table are the only source of the name — read here rather than
/// spelled a second time.
fn npm_platform_package(build: &str, target: &str) -> String {
    let (_, entry) = build
        .split_once(&format!("\"{target}\": {{"))
        .unwrap_or_else(|| panic!("scripts/npm-build.mjs maps no {target}"));
    let entry = entry
        .split_once('}')
        .expect("an unterminated target entry")
        .0;
    let fact = |key: &str| {
        let (_, value) = entry
            .split_once(&format!("{key}: \""))
            .unwrap_or_else(|| panic!("scripts/npm-build.mjs gives {target} no {key}"));
        value.split_once('"').expect("an unterminated value").0
    };
    let (_, template) = build
        .split_once("const pkgName = `")
        .expect("scripts/npm-build.mjs names no platform package");
    template
        .split_once('`')
        .expect("an unterminated package-name template")
        .0
        .replace("${facts.platform}", fact("platform"))
        .replace("${facts.arch}", fact("arch"))
}

/// What `scripts/release.mjs` plans for one release job — `just release-<job>
/// plan` — which is the list every job's build stages and its uploads publish.
fn release_plan(job: &str) -> serde_json::Value {
    let output = std::process::Command::new("node")
        .arg("scripts/release.mjs")
        .arg(job)
        .arg("plan")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("node is on PATH");
    assert!(
        output.status.success(),
        "`release.mjs {job} plan` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("a plan is JSON")
}

/// Every name this repository publishes, registry-qualified, derived from the
/// release configuration.
///
/// Nothing here is a transcribed list. Each job in `release.yml` is one release
/// recipe, and the recipe's own plan says what it publishes to which registry;
/// a planned package counts only when the job really runs that registry's
/// upload step, and every name is held to what it publishes under:
/// `Cargo.toml` for the crate, `pyproject.toml` for the wheels, and for npm the
/// committed manifest of each package `scripts/npm-build.mjs` assembles plus
/// the per-platform names it generates for each target. A job this cannot read
/// is a panic rather than a silent omission — a new artifact has to fail here,
/// not pass unnoticed.
fn published_names() -> BTreeSet<String> {
    let workflow = read(".github/workflows/release.yml");
    let build = read("scripts/npm-build.mjs");
    let committed_npm: BTreeSet<String> = ["launcher", "ui"]
        .iter()
        .map(|mode| {
            let manifest: serde_json::Value = serde_json::from_str(&read(&format!(
                "npm/{}/package.json",
                npm_build_source_dir(&build, mode)
            )))
            .expect("parse a committed npm manifest");
            manifest["name"]
                .as_str()
                .expect("a package name")
                .to_owned()
        })
        .collect();
    let mut published = BTreeSet::new();
    for job in workflow_jobs(&workflow) {
        let recipe = match job.as_str() {
            "publish" => "publish",
            other => other.strip_prefix("build-").unwrap_or_else(|| {
                panic!(
                    "release.yml has a `{other}` job whose artifacts this gate cannot name. \
                     Teach `published_names` what it publishes and declare it in \
                     release-targets.toml — an artifact nobody declares earns a consumer no \
                     hold on the release that carries it."
                )
            }),
        };
        let block = workflow_job(&workflow, &job);
        for artifact in release_plan(recipe)["artifacts"]
            .as_array()
            .expect("a plan lists artifacts")
        {
            let registry = artifact["registry"].as_str().expect("a registry");
            // A Release asset is a file on the tag, not a name a consumer waits on.
            if registry == "github" {
                continue;
            }
            assert!(
                block.contains(&format!("just release-{recipe} upload {registry}")),
                "release.yml's `{job}` job plans {} for {registry} and never runs its upload",
                artifact["file"]
            );
            let package = artifact["package"].as_str().expect("a package name");
            match registry {
                "crate" => assert_eq!(package, manifest_name(&read("Cargo.toml"), "[package]")),
                "pypi" => assert_eq!(package, manifest_name(&read("pyproject.toml"), "[project]")),
                "npm" => match artifact["target"].as_str() {
                    Some(target) => assert_eq!(package, npm_platform_package(&build, target)),
                    None => assert!(
                        committed_npm.contains(package),
                        "{package} is planned for npm and is no committed manifest's name"
                    ),
                },
                other => {
                    panic!("release.mjs plans an upload to `{other}`, which this gate cannot name")
                }
            }
            published.insert(format!("{registry}:{package}"));
        }
    }
    assert!(
        !published.is_empty(),
        "release.yml publishes nothing, so release-targets.toml describes a repository \
         this is not"
    );
    published
}

/// Every name a declared target accounts for, mapped to the target accounting
/// for it: the target's own identifier, and each per-platform package it covers.
///
/// The schema check has already refused a malformed identifier and one two
/// entries both account for. What is left here is this repository's own half:
/// the registries `scripts/release-probe.sh` can read, because a target it
/// cannot ask about is one a consumer can never be answered for.
fn declared_coverage(declaration: &Declaration) -> BTreeMap<String, String> {
    let mut coverage: BTreeMap<String, String> = BTreeMap::new();
    for target in &declaration.targets {
        let id = target.id.as_str().to_owned();
        for accounted in std::iter::once(&target.id).chain(target.covers.iter()) {
            assert!(
                REGISTRIES.contains(&accounted.registry()),
                "`{accounted}` names the registry `{registry}`, which nothing here publishes to \
                 and scripts/release-probe.sh cannot read",
                accounted = accounted.as_str(),
                registry = accounted.registry()
            );
            coverage.insert(accounted.as_str().to_owned(), id.clone());
        }
    }
    coverage
}

/// Reconcile what the declaration says this repository publishes against what
/// the release configuration actually publishes — in both directions.
///
/// Undeclared is the damaging direction: a consumer waiting on a release of this
/// repository gets no hold on an artifact nobody declared, so its dependency
/// lands and dependent work launches against a version that never published.
/// Over-declared is the other: a target naming something this repository does
/// not publish is a wait that can never end. A separate function from the test
/// that runs it over the real tree, because a drift check nothing has ever seen
/// refuse is a check nobody knows the direction of: the two tests below hand it
/// each kind of drift.
fn reconcile(declaration: &Declaration, published: &BTreeSet<String>) -> Result<(), String> {
    let coverage = declared_coverage(declaration);
    let declared: BTreeSet<String> = coverage.keys().cloned().collect();
    let listed = |names: Vec<&String>| {
        names
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>()
            .join("\n  ")
    };

    let undeclared: Vec<&String> = published.difference(&declared).collect();
    if !undeclared.is_empty() {
        return Err(format!(
            "release.yml publishes these, and {FILE} accounts for none of them — a consumer \
             waiting on a release that carries one would be told there is nothing to wait \
             for:\n  {}",
            listed(undeclared)
        ));
    }

    let unpublished: Vec<&String> = declared.difference(published).collect();
    if !unpublished.is_empty() {
        return Err(format!(
            "{FILE} declares these, and nothing in the release configuration publishes them — a \
             consumer waiting on one waits forever:\n  {}",
            listed(unpublished)
        ));
    }

    // A name published under a retired identifier would hand a consumer a hold
    // on a package frozen at 0.1.0 (see AGENTS.md), which is worse than no hold.
    // That it is not *also* a live target is the schema's own refusal.
    for entry in &declaration.retired {
        let id = entry.id.as_str();
        if published.contains(id) {
            return Err(format!(
                "`{id}` is declared retired and the release configuration publishes it"
            ));
        }
    }
    Ok(())
}

/// The declaration and the release configuration describe the same set of
/// artifacts.
#[test]
fn every_name_this_repository_publishes_is_accounted_for_by_exactly_one_release_target() {
    if let Err(drift) = reconcile(&release_declaration::declared(), &published_names()) {
        panic!("{drift}");
    }
}

/// The undeclared direction, driven: a name the release configuration publishes
/// and the declaration does not account for.
///
/// A new release target added to scripts/release.mjs is exactly how
/// this arrives in practice — the workflow publishes it, nothing declares it,
/// and a consumer holding on the launcher that resolves it is told there is
/// nothing to wait for.
#[test]
fn a_name_this_repository_publishes_and_does_not_declare_fails_the_reconciliation() {
    let mut published = published_names();
    published.insert("npm:onepipeline-api-cli-freebsd-x64".to_owned());

    let drift = reconcile(&release_declaration::declared(), &published)
        .expect_err("a published name nothing declares reconciled");
    assert!(
        drift.contains("npm:onepipeline-api-cli-freebsd-x64"),
        "the refusal does not name the undeclared artifact: {drift}"
    );
}

/// The over-declared direction, driven: a target the declaration names and
/// nothing in the release configuration publishes.
///
/// Appended to this repository's own document rather than written beside it, so
/// what is reconciled is the real declaration plus one target — the shape a
/// retired or renamed artifact left behind in it would have.
#[test]
fn a_name_this_repository_declares_and_does_not_publish_fails_the_reconciliation() {
    let document = format!(
        "{}\n[[target]]\nid = \"npm:onepipeline-ui-nothing-publishes\"\nname = \"phantom\"\n\
         what = \"An artifact no job in the release workflow assembles.\"\n\
         published_by = \"Nothing: this target is the drift this reconciliation exists to \
         refuse.\"\n",
        read(FILE)
    );
    let declaration = release_declaration::validate(&document, FILE).expect("a valid declaration");

    let drift = reconcile(&declaration, &published_names())
        .expect_err("a declared name nothing publishes reconciled");
    assert!(
        drift.contains("npm:onepipeline-ui-nothing-publishes"),
        "the refusal does not name the unpublished artifact: {drift}"
    );
}

/// The document this repository carries is one every caller here can act on.
///
/// The pass side of `tests/support/release_declaration.rs`, over the real
/// document; the refusal side is the table below it. Conformance to the
/// *canonical* schema is `onevcs`'s reader to judge — what this holds is that
/// this repository's own machinery can read what it committed, and that the
/// short name each artifact is waited on by is one name.
#[test]
fn the_declaration_this_repository_carries_is_one_its_own_machinery_can_read() {
    let declaration = release_declaration::declared();
    assert_eq!(
        declaration.schema_version,
        release_declaration::SCHEMA_VERSION
    );

    let mut names: Vec<&str> = declaration
        .targets
        .iter()
        .map(|target| target.name.as_str())
        .collect();
    let short = names.len();
    names.sort_unstable();
    names.dedup();
    assert_eq!(
        names.len(),
        short,
        "two targets are waited on by one short name"
    );
}

/// The refusal side of the same reading, driven document by document.
///
/// A reader nobody has watched refuse is a reader nobody knows the shape of, and
/// this one is what stops a declaration this repository could not act on being
/// committed. Each row is a document that is wrong in exactly one way — a
/// required field dropped, an identifier the probe could not be handed, a short
/// name two targets both take, and the rest of what only a whole document can be
/// wrong about. What the canonical reader refuses beyond these is its own; see
/// `tests/support/release_declaration.rs`.
#[test]
fn a_declaration_no_caller_here_could_act_on_is_refused() {
    // One well-formed target, spelled out so each row below can be one edit away
    // from a document that reads.
    const TARGET: &str = "\n[[target]]\nid = \"crate:onepipeline-ui\"\nname = \"crate\"\n\
                          what = \"The read API itself.\"\n\
                          published_by = \"release.yml, the publish-crate job.\"\n";

    let refusals: Vec<(&str, String, &str)> = vec![
        (
            "no schema_version",
            TARGET.to_owned(),
            "declares no schema_version",
        ),
        (
            "a schema_version older than this reader was written against",
            format!("schema_version = 0\n{TARGET}"),
            "written against schema_version 1",
        ),
        (
            "a required field dropped",
            format!(
                "schema_version = 1\n{}",
                TARGET.replace("name = \"crate\"\n", "")
            ),
            "missing field `name`",
        ),
        (
            "an identifier that names no registry",
            format!(
                "schema_version = 1\n{}",
                TARGET.replace("crate:onepipeline-ui", "onepipeline-ui")
            ),
            "names no registry",
        ),
        (
            "an identifier with nothing on one side of its colon",
            format!(
                "schema_version = 1\n{}",
                TARGET.replace("crate:onepipeline-ui", "crate:")
            ),
            "nothing on one side of its colon",
        ),
        (
            "a short name that is not one word",
            format!(
                "schema_version = 1\n{}",
                TARGET.replace("name = \"crate\"", "name = \"the crate\"")
            ),
            "is not one word",
        ),
        (
            "a blank sentence",
            format!(
                "schema_version = 1\n{}",
                TARGET.replace("The read API itself.", "  ")
            ),
            "none of them may be blank",
        ),
        (
            "a declaration with no target at all",
            "schema_version = 1\n".to_owned(),
            "declares no [[target]]",
        ),
        (
            "two targets taking one short name",
            format!(
                "schema_version = 1\n{TARGET}{}",
                TARGET.replace("crate:onepipeline-ui", "npm:onepipeline-ui")
            ),
            "already takes",
        ),
        (
            "two targets declaring one identifier",
            format!(
                "schema_version = 1\n{TARGET}{}",
                TARGET.replace("name = \"crate\"", "name = \"crate-again\"")
            ),
            "one artifact is one target",
        ),
        (
            "a covered identifier that is a target of its own",
            format!("schema_version = 1\n{TARGET}covers = [\"crate:onepipeline-ui\"]\n"),
            "declares as a target of its own",
        ),
        (
            "one identifier two targets both cover",
            format!(
                "schema_version = 1\n{TARGET}covers = \
                 [\"npm:onepipeline-api-cli-linux-x64\"]\n{}covers = \
                 [\"npm:onepipeline-api-cli-linux-x64\"]\n",
                TARGET
                    .replace("crate:onepipeline-ui", "npm:onepipeline-api-cli")
                    .replace("name = \"crate\"", "name = \"npm-cli\"")
            ),
            "already covers",
        ),
        (
            "a retired artifact this repository still publishes",
            format!(
                "schema_version = 1\n{TARGET}\n[[retired]]\nid = \"crate:onepipeline-ui\"\n\
                 why = \"Frozen at 0.1.0.\"\n"
            ),
            "retiring what [[target]] 1 publishes",
        ),
        (
            "one artifact retired twice",
            format!(
                "schema_version = 1\n{TARGET}\n[[retired]]\nid = \"npm:onepipeline-ui-cli\"\n\
                 why = \"Frozen at 0.1.0.\"\n[[retired]]\nid = \"npm:onepipeline-ui-cli\"\n\
                 why = \"Frozen at 0.1.0, again.\"\n"
            ),
            "already records",
        ),
        (
            "a document that is not TOML at all",
            "schema_version =\n".to_owned(),
            "is not TOML",
        ),
    ];

    for (wrong, document, refusal) in refusals {
        let answer = release_declaration::validate(&document, "the document under test");
        let Err(said) = answer else {
            panic!("a declaration with {wrong} was accepted");
        };
        assert!(
            said.contains(refusal),
            "a declaration with {wrong} was refused, and the refusal does not say why:\n{said}"
        );
    }
}

/// A later schema is read as this one, with what it names beyond it ignored.
///
/// The promise the document makes to a consumer one release behind, and the
/// reason nothing in this reader refuses a key it does not know: refusing one
/// would leave a reader that could have listed every artifact this repository
/// publishes listing none of them.
#[test]
fn a_declaration_written_against_a_later_schema_is_still_read() {
    let declaration = release_declaration::validate(
        "schema_version = 2\nnot_a_key_this_check_knows = true\n\
         [[target]]\nid = \"crate:onepipeline-ui\"\nname = \"crate\"\n\
         what = \"The read API itself.\"\n\
         published_by = \"release.yml, the publish-crate job.\"\n",
        "a document from one release ahead",
    )
    .expect("a later schema was refused rather than read as this one");
    assert_eq!(declaration.targets.len(), 1);
}

/// The declaration names the probe that answers it, the probe and every manifest
/// it names are in the tree, and something drives the probe against a live
/// registry.
///
/// A declaration is only worth anything if something can ask the registry what
/// it currently serves for each name in it. `tests/e2e/release_probe.rs` drives
/// every way that probe can fail to answer, and every identifier this document
/// declares through it; the two answers only a real registry can give it are
/// driven by the sweep — which is outside the gate because the gate is offline,
/// and so is the one part of this nothing else would notice the loss of.
#[test]
fn the_declaration_names_a_probe_and_manifests_this_repository_carries() {
    let declaration = release_declaration::declared();
    let carried = |relative: &str| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(relative)
            .is_file()
    };

    let probe = declaration
        .probe
        .as_ref()
        .unwrap_or_else(|| panic!("{FILE} names no probe"))
        .as_str()
        .to_owned();
    assert!(
        carried(&probe),
        "{FILE} names `{probe}`, which this repository does not carry"
    );
    // The release's `publish` job asks it, of the registries it just published
    // to, in `just release-publish verify`.
    assert!(
        read("scripts/release.mjs").contains(&probe)
            && workflow_job(&read(".github/workflows/release.yml"), "publish")
                .contains("just release-publish verify"),
        "nothing asks a live registry what `{probe}` answers, so the version it \
         serves and the emptiness of a name it has never released are verified \
         nowhere — the gate is offline and cannot verify either"
    );

    // The other path the schema lets a declaration carry, and the reason it is
    // worth carrying: a manifest is where this target's version is read from, so
    // one naming a file this repository does not have is a version nobody can read.
    for target in &declaration.targets {
        let Some(manifest) = target.manifest.as_ref() else {
            continue;
        };
        assert!(
            carried(manifest.as_str()),
            "{FILE} reads `{name}`'s version from `{manifest}`, which this repository \
             does not carry",
            name = target.name.as_str(),
            manifest = manifest.as_str()
        );
    }
}

/// Every workspace sibling is depended on through bun's `workspace:` protocol.
///
/// `workspace:*` is the spelling that can only mean "the sibling in this
/// repository": `bun install` links it from the workspace or refuses, where a
/// bare range such as `*` is a registry range that happens to be satisfied by a
/// sibling of the same name — and one a registry package of that name would
/// satisfy just as well. These manifests spelled their siblings `*` while npm
/// installed the workspace, because npm 11 refuses the protocol with
/// `EUNSUPPORTEDPROTOCOL`; bun reads it, so that reason went with npm.
///
/// None of these manifests is published: the npm packages this repository ships
/// are assembled from `npm/` by `scripts/npm-build.mjs` and name no sibling, so
/// the protocol never reaches a registry consumer. That half is held below too.
#[test]
fn every_workspace_sibling_is_named_through_the_workspace_protocol() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest_in = |directory: &str| {
        fs::read_dir(root.join(directory))
            .unwrap_or_else(|error| panic!("read {directory}: {error}"))
            .filter_map(Result::ok)
            .map(move |entry| {
                Path::new(directory)
                    .join(entry.file_name())
                    .join("package.json")
            })
            .filter(|manifest| root.join(manifest).is_file())
            .collect::<Vec<_>>()
    };
    let parse = |manifest: &Path| -> serde_json::Value {
        let read = fs::read_to_string(root.join(manifest))
            .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
        serde_json::from_str(&read)
            .unwrap_or_else(|error| panic!("parse {}: {error}", manifest.display()))
    };
    let workspace = std::iter::once(PathBuf::from("package.json"))
        .chain(manifest_in("apps"))
        .chain(manifest_in("packages"))
        .collect::<BTreeSet<_>>();
    let siblings = workspace
        .iter()
        .filter_map(|manifest| parse(manifest)["name"].as_str().map(str::to_owned))
        .collect::<BTreeSet<_>>();
    assert!(
        siblings.len() > 2,
        "no workspace manifests were found, so this gate is watching nothing"
    );

    let mut named = 0;
    for manifest in &workspace {
        let parsed = parse(manifest);
        for field in ["dependencies", "devDependencies"] {
            let Some(declared) = parsed[field].as_object() else {
                continue;
            };
            for (name, requirement) in declared {
                if !siblings.contains(name) {
                    continue;
                }
                named += 1;
                assert_eq!(
                    requirement.as_str(),
                    Some("workspace:*"),
                    "{} depends on the workspace sibling {name} as {requirement}, which a \
                     registry package of that name would satisfy too; name it `workspace:*`",
                    manifest.display()
                );
            }
        }
    }
    assert!(
        named > 0,
        "no manifest names a sibling, so this gate is watching nothing"
    );

    for manifest in manifest_in("npm") {
        let read = fs::read_to_string(root.join(&manifest))
            .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
        assert!(
            !read.contains("workspace:"),
            "{} is published to npm and carries a `workspace:` specifier, which no npm \
             consumer can resolve",
            manifest.display()
        );
    }
}

/// Every workflow runs the Node major package.json's `engines` floor names.
///
/// `scripts/workspace-install.sh` refuses a node below `engines.node`, and the
/// workflows pin `node-version` for every job that runs Node — two spellings of
/// one floor. A workflow pinning a major the script would refuse fails in CI
/// before anything it was meant to check, and one pinning a newer major proves
/// nothing about the floor a contributor's machine is held to. Equal is the only
/// agreement, so it is held here.
#[test]
fn every_workflow_runs_the_node_major_package_json_requires() {
    let manifest: serde_json::Value =
        serde_json::from_str(&read("package.json")).expect("parse package.json");
    let floor = manifest["engines"]["node"]
        .as_str()
        .and_then(|spelled| spelled.strip_prefix(">="))
        .expect("package.json names its Node floor as `>=<major>` in engines.node");
    assert!(
        floor.parse::<u32>().is_ok(),
        "engines.node names `>={floor}`, which is not a major version"
    );

    let tool_pins = read(".github/ci-tool-versions");
    let tool_pin_major = tool_pins
        .lines()
        .find_map(|line| line.trim().strip_prefix("node="))
        .and_then(|version| version.split('.').next())
        .expect(".github/ci-tool-versions pins node")
        .to_string();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows");
    let mut pinned = 0;
    for entry in fs::read_dir(&root).expect("read .github/workflows") {
        let path = entry.expect("a workflow").path();
        let text = fs::read_to_string(&path).expect("read the workflow");
        for (number, line) in text.lines().enumerate() {
            let Some((_, value)) = line.split_once("node-version:") else {
                continue;
            };
            pinned += 1;
            // A job that reads `.github/ci-tool-versions` runs the exact release pinned
            // there, which has to be of the floor's major too.
            let spelled = value.trim().trim_matches('"');
            let major = if spelled == "${{ steps.tool-pins.outputs.node }}" {
                tool_pin_major.as_str()
            } else {
                spelled
            };
            assert_eq!(
                major,
                floor,
                "{}:{} pins Node {}, and package.json's engines.node floor is {floor}",
                path.display(),
                number + 1,
                value.trim()
            );
        }
    }
    assert!(
        pinned > 0,
        "no workflow pins node-version, so this gate is watching nothing"
    );
}

// The build script, as a module: `embed` is the decision it makes over a
// directory, and the two `env` reads in its `main` are the whole of what cargo
// adds. Driven here over real directories rather than through a `cargo build`,
// which would recompile the crate under test into the target directory every
// other test in this run is spawning the binary from.
#[allow(
    dead_code,
    reason = "the script's `main` is cargo's entry point, not this test's"
)]
#[path = "../build.rs"]
mod build_script;

/// The one directory the view is built into, read from each thing that names
/// it: the build script that embeds it, the script that publishes it as the
/// `onepipeline-ui` npm package, and the Nx target that produces it. Three
/// readers of one directory, held together so the view a host opens through
/// `--ui` is byte for byte the one the release published beside it.
#[test]
fn the_binary_embeds_the_bundle_the_frontend_package_publishes() {
    let embedded = build_script_constant("BUNDLE_DIR");
    let npm_build = read("scripts/npm-build.mjs");
    let (_, default) = npm_build
        .split_once("const bundle = resolve(args.bundle || join(REPO_ROOT, ")
        .expect(
            "scripts/npm-build.mjs defaults the bundle to a directory under the repository root",
        );
    let published: Vec<&str> = default
        .split_once("))")
        .expect("an unterminated join")
        .0
        .split(", ")
        .map(|segment| segment.trim_matches('"'))
        .collect();
    assert_eq!(
        embedded,
        published.join("/"),
        "build.rs embeds one directory and scripts/npm-build.mjs publishes another"
    );
    let nx: serde_json::Value =
        serde_json::from_str(&read("apps/dag-ui/project.json")).expect("parse the app's project");
    assert_eq!(
        nx["targets"]["build"]["outputs"],
        serde_json::json!(["{projectRoot}/dist"]),
        "dag-ui:build writes somewhere other than the directory the binary embeds"
    );
    assert_eq!(nx["sourceRoot"], "apps/dag-ui/src");
    assert!(
        embedded.starts_with("apps/dag-ui/"),
        "build.rs embeds {embedded}, which is not under the app dag-ui:build builds"
    );
}

/// A string constant of `build.rs`, by name.
fn build_script_constant(name: &str) -> String {
    let source = read("build.rs");
    let (_, rest) = source
        .split_once(&format!("const {name}: &str = \""))
        .unwrap_or_else(|| panic!("build.rs declares no `{name}`"));
    rest.split_once('"')
        .expect("an unterminated constant")
        .0
        .to_owned()
}

/// The feature that makes a missing view a build error, read from the build
/// script that reads it and held to the manifest that declares it.
fn required_feature() -> String {
    let source = read("build.rs");
    let (_, rest) = source
        .split_once("CARGO_FEATURE_")
        .expect("build.rs reads no cargo feature, so no build can refuse to ship without the view");
    let feature = rest
        .split_once('"')
        .expect("an unterminated variable name")
        .0
        .to_ascii_lowercase()
        .replace('_', "-");
    let cargo = read("Cargo.toml");
    let (_, features) = cargo
        .split_once("[features]")
        .expect("Cargo.toml declares no features");
    assert!(
        features
            .lines()
            .any(|line| line.trim_start().starts_with(&format!("{feature} = "))),
        "build.rs reads the `{feature}` feature and Cargo.toml does not declare it, so no \
         build can turn it on"
    );
    feature
}

/// Every release job that compiles the binary builds the view first and
/// compiles with the feature that refuses to build without it.
///
/// Each job compiles through its recipe's `build` phase, so the job is read for
/// the order — a view built after the compile is a view the compile did not
/// see — and the scripts the phase runs are read for the feature, which every
/// way they compile has to turn on. A job added that compiles some other way
/// fails here until it is taught.
#[test]
fn every_release_job_that_compiles_the_binary_embeds_the_view_it_built() {
    let workflow = read(".github/workflows/release.yml");
    let feature = required_feature();
    let mut compiling = Vec::new();
    for job in workflow_jobs(&workflow) {
        let block = workflow_job(&workflow, &job);
        for marker in ["cargo build", "maturin-action", "upload-rust-binary-action"] {
            assert!(
                !block.contains(marker),
                "release.yml's `{job}` job compiles with {marker} outside its recipe"
            );
        }
        let Some(os) = job.strip_prefix("build-") else {
            continue;
        };
        compiling.push(job.clone());
        let compiled = block
            .find(&format!("just release-{os} build"))
            .unwrap_or_else(|| panic!("release.yml's `{job}` job never builds its targets"));
        let built = block.find("just build").unwrap_or_else(|| {
            panic!(
                "release.yml's `{job}` job compiles the binary and never builds the browser view, \
                 so what it ships refuses `--ui`"
            )
        });
        assert!(
            built < compiled,
            "release.yml's `{job}` job builds the browser view after compiling the binary, so \
             the binary it ships embeds nothing"
        );
    }
    compiling.sort();
    assert_eq!(
        compiling,
        [
            "build-linux",
            "build-linux-arm64",
            "build-macos",
            "build-windows"
        ],
        "the set of release jobs that compile the binary has changed; every prebuilt \
         distribution has to embed the view"
    );
    // The two ways the build phase compiles: maturin on the runner, and maturin
    // inside the manylinux image.
    let spelled = format!("--features {feature}");
    // Whitespace-insensitive: a formatter may put each argument on its own line.
    let phase: String = read("scripts/release.mjs")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        phase.contains(&format!("\"--features\", \"{feature}\"")),
        "scripts/release.mjs compiles without `{spelled}`"
    );
    assert!(
        read("scripts/build-linux-wheel.sh").contains(&spelled),
        "scripts/build-linux-wheel.sh compiles without `{spelled}`"
    );
}

/// The build script's own decision, driven over real directories: a built view
/// is embedded whole, a missing one is `None` unless the feature makes it an
/// error naming the directory and what builds it.
#[test]
fn the_build_script_embeds_a_built_view_and_refuses_a_missing_one_only_when_required() {
    let out = tempfile::tempdir().expect("temp dir");
    let generated = out.path().join("embedded_ui.rs");

    // A view: an index and a hashed asset under assets/, as Vite emits them.
    let view = tempfile::tempdir().expect("temp dir");
    fs::write(view.path().join("index.html"), "<!doctype html>").expect("index");
    fs::create_dir(view.path().join("assets")).expect("assets");
    fs::write(view.path().join("assets/index-abc123.js"), "1").expect("script");
    let embedded = build_script::embed(view.path(), true, &generated).expect("embedded");
    assert_eq!(embedded, Some(2));
    let table = fs::read_to_string(&generated).expect("the generated table");
    assert!(
        table.contains("pub const EMBEDDED: Option<&[EmbeddedFile]> = Some(&["),
        "{table}"
    );
    for (path, file) in [
        ("index.html", view.path().join("index.html")),
        // Joined a component at a time: the script writes the path the
        // filesystem walk returns, which uses the platform's separator.
        (
            "assets/index-abc123.js",
            view.path().join("assets").join("index-abc123.js"),
        ),
    ] {
        assert!(
            table.contains(&format!(
                "EmbeddedFile {{ path: {path:?}, bytes: include_bytes!({:?}) }}",
                file.display().to_string()
            )),
            "{table}"
        );
    }
    // Sorted, so the same view generates the same table on every filesystem.
    assert!(
        table.find("assets/index-abc123.js") < table.find("\"index.html\""),
        "{table}"
    );

    // No view, not required: a table of nothing, and the binary refuses at run time.
    let missing = tempfile::tempdir().expect("temp dir");
    let embedded =
        build_script::embed(&missing.path().join("dist"), false, &generated).expect("tolerated");
    assert_eq!(embedded, None);
    assert_eq!(
        fs::read_to_string(&generated).expect("the generated table"),
        "/// No browser view was built when this binary was.\n\
         pub const EMBEDDED: Option<&[EmbeddedFile]> = None;\n"
    );
    // A directory with no index is no view either.
    fs::write(missing.path().join("stray.txt"), "").expect("a stray file");
    assert_eq!(
        build_script::embed(missing.path(), false, &generated).expect("tolerated"),
        None
    );

    // No view, required: the error a release build stops on.
    let refusal =
        build_script::embed(&missing.path().join("dist"), true, &generated).expect_err("refused");
    assert!(
        refusal.contains(&missing.path().join("dist").display().to_string()),
        "the refusal does not name the missing directory: {refusal}"
    );
    assert!(refusal.contains("bundled-ui"), "{refusal}");
    assert!(refusal.contains("just build"), "{refusal}");
    assert!(refusal.contains("ACTION:"), "{refusal}");
}

/// The build script's encodings, driven over a real directory: every file gzip
/// makes smaller is written and listed by its path, decoding to the file; one it
/// would make larger is left out, and is encoded as it is served like any other
/// body; and no view lists nothing.
#[test]
fn the_build_script_gzips_each_file_it_makes_smaller_and_leaves_out_the_rest() {
    use std::io::Read;
    let out = tempfile::tempdir().expect("temp dir");
    let generated = out.path().join("embedded_ui_gzip.rs");
    let dir = out.path().join("gzip");

    let view = tempfile::tempdir().expect("temp dir");
    // Too short for gzip's header and trailer to pay for themselves.
    fs::write(view.path().join("index.html"), "<p>").expect("index");
    fs::create_dir(view.path().join("assets")).expect("assets");
    let script = "console.log('a script long enough to compress');\n".repeat(64);
    fs::write(view.path().join("assets/app-abc123.js"), &script).expect("script");
    assert_eq!(
        build_script::precompress(view.path(), &dir, &generated).expect("encoded"),
        1
    );
    let table = fs::read_to_string(&generated).expect("the generated table");
    assert!(
        table.contains("const EMBEDDED_GZIP: &[(&str, &[u8])] = &["),
        "{table}"
    );
    assert!(!table.contains("\"index.html\""), "{table}");
    let listed = table
        .lines()
        .find(|line| line.contains("\"assets/app-abc123.js\""))
        .unwrap_or_else(|| panic!("the script is not listed: {table}"));
    let encoded = listed
        .split("include_bytes!(\"")
        .nth(1)
        .and_then(|rest| rest.split("\")").next())
        .unwrap_or_else(|| panic!("no encoding named: {listed}"))
        .replace("\\\\", "\\");
    let bytes = fs::read(&encoded).unwrap_or_else(|err| panic!("read {encoded}: {err}"));
    assert!(bytes.len() < script.len());
    let mut decoded = String::new();
    flate2::read::GzDecoder::new(bytes.as_slice())
        .read_to_string(&mut decoded)
        .expect("the encoding is gzip");
    assert_eq!(decoded, script);

    // No view: an empty table, which the binary compiles all the same.
    let missing = tempfile::tempdir().expect("temp dir");
    assert_eq!(
        build_script::precompress(&missing.path().join("dist"), &dir, &generated)
            .expect("tolerated"),
        0
    );
    assert_eq!(
        fs::read_to_string(&generated).expect("the generated table"),
        "/// The gzip encoding of every embedded file it makes smaller, made when this binary was\n\
         /// built, by the file's path under the bundle.\n\
         const EMBEDDED_GZIP: &[(&str, &[u8])] = &[\n];\n"
    );
}

#[test]
fn npm_packaging_refuses_bytes_other_than_the_verified_wheel_binary() {
    let root = std::env::var_os("ONEPIPELINE_NODE_SCRATCH_DIR")
        .map_or_else(std::env::temp_dir, PathBuf::from);
    let scratch = tempfile::tempdir_in(root).expect("package scratch");
    let binary = scratch.path().join("onepipeline-api");
    fs::write(&binary, b"unexpected binary bytes").expect("write changed binary");
    let sbom = scratch.path().join("onepipeline-api.cdx.json");
    fs::write(
        &sbom,
        r#"{"bomFormat":"CycloneDX","metadata":{"component":{"name":"onepipeline-ui","bom-ref":"onepipeline-ui"}},"components":[],"dependencies":[]}"#,
    )
    .expect("write the SBOM");
    let output = npm_build(&[
        "platform",
        "--target",
        "aarch64-apple-darwin",
        "--binary",
        binary.to_str().expect("binary path"),
        "--sbom",
        sbom.to_str().expect("SBOM path"),
        "--expect-sha256",
        &"0".repeat(64),
        "--out",
        scratch.path().to_str().expect("scratch path"),
    ]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("verified wheel SHA256"));
}
