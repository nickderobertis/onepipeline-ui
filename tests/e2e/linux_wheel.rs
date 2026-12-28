//! `scripts/build-linux-wheel.sh`, driven as `just wheel-linux` drives it.
//!
//! `docker` and the image's tools are stand-ins on PATH, because the real build
//! is minutes of network-bound compile inside a manylinux image — which ci.yml's
//! `wheel` legs run for real on every pull request that reaches the crate, and
//! then install and smoke-test. Everything above that boundary is real: the
//! recipe, the script, and the in-container script it hands the image, run by
//! bash from the checkout with the environment the script gave it. The two
//! workflows are read rather than restated, so the targets and the maturin they
//! name cannot drift from what the script builds.
//!
//! llmlint: ignore-file[e2e_not_mocked] the real `docker run` of this script is a
//! manylinux image compiling the whole release binary — four to nine minutes of
//! network-bound build per target — which an offline, quick suite cannot drive.
//! It is driven for real instead by ci.yml's `wheel` legs on every pull request
//! that reaches the crate, which builds the release's target through this same recipe and
//! then install and smoke-test the wheel. Here only `docker` and the image's own
//! tools are stand-ins on PATH; the recipe, the script and the in-container
//! script it hands the image are the real ones, run by bash with the environment
//! the script gave the container. `docker_double` and `container_double` are the
//! whole of that substitution, and every journey below rests on one of them.
//!
//! llmlint: ignore-file[tests_mirror_real_usage] what this script does is ask a
//! container runtime to run a build: which image, on which platform, with which
//! prerequisites and which maturin invocation. With the runtime stood in for,
//! that request — recorded by the stand-ins — is the only place those facts can
//! be read, and they are the facts v0.16.0 got wrong (no Perl modules for
//! OpenSSL's `Configure`). Every journey still drives the user's command, `just
//! wheel-linux`, and asserts on its exit code and its stderr; the recordings are
//! read beside them, never instead. The observable outcome — a wheel that
//! installs and runs — is asserted by ci.yml's `wheel` legs against the real image.

#![cfg(target_os = "linux")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::workflow::job_block;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A scratch directory under the checkout's ignored `target/`, because `--out`
/// must resolve inside the checkout.
fn scratch(name: &str) -> (Scratch, PathBuf) {
    let dir = repo_root()
        .join("target")
        .join(format!("linux-wheel-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("bin")).expect("the scratch directory is created");
    (Scratch(dir.clone()), dir)
}

fn executable(path: &Path, body: String) {
    fs::write(path, body).expect("the stand-in is written");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .expect("the stand-in is made executable");
}

/// The channel the script reads, from the same file it reads it from.
fn channel() -> String {
    fs::read_to_string(repo_root().join("rust-toolchain.toml"))
        .expect("rust-toolchain.toml is readable")
        .lines()
        .find_map(|line| {
            line.strip_prefix("channel = \"")?
                .strip_suffix('"')
                .map(str::to_string)
        })
        .expect("rust-toolchain.toml pins a channel")
}

/// A `docker` that records its arguments to `docker.log` and exits `status`.
fn docker_double(dir: &Path, status: i32) {
    executable(
        &dir.join("bin/docker"),
        format!(
            "#!/usr/bin/env bash\nprintf '%s\\n' \"$@\" > '{}'\nexit {status}\n",
            dir.join("docker.log").display()
        ),
    );
}

/// A `docker` that records its arguments as [`docker_double`] does, then runs the
/// build's in-container script as the image would — from the mounted checkout,
/// with the `-e` environment it was given — except that the image's tools are
/// stand-ins that record each call to `container.log` and succeed, bar the one
/// whose call begins with `fail_at`, which exits 1. Nothing on the host's PATH is
/// reachable from it, so no real `rustup` or `yum` can answer instead. It
/// stands in for the x86_64 image; [`container_double_for`] names another.
fn container_double(dir: &Path, fail_at: Option<&str>) {
    container_double_for(dir, fail_at, "x86_64");
}

/// [`container_double`], for the manylinux image of `arch`, whose repository
/// files are that image's own copies.
fn container_double_for(dir: &Path, fail_at: Option<&str>, arch: &str) {
    let bash = which("bash");
    let bash = bash.display();
    let fail_at = fail_at.unwrap_or("no call begins with this");
    let log = dir.join("container.log");
    let log = log.display();
    fs::create_dir_all(dir.join("container-bin")).expect("the image's tool directory");
    fs::create_dir_all(dir.join("home")).expect("the image's home directory");
    let record = |tool: &str| {
        format!(
            "#!{bash}\ncall=\"{tool} $*\"\nprintf '%s\\n' \"$call\" >> '{log}'\n\
             [[ \"$call\" != '{fail_at}'* ]] || exit 1\n"
        )
    };
    for tool in ["yum", "chmod", "rustup", "python3.12", "chown"] {
        executable(&dir.join("container-bin").join(tool), record(tool));
    }
    // `sed` is the host's own, run over a copy of the image's repository files:
    // the script's `/etc/yum.repos.d/*.repo` is read as that copy, so what the
    // build leaves yum to read is there afterwards to be read back
    // ([`configured_repositories`]). The glob is expanded here rather than taken
    // as given, because the host's bash expands it against the host's own
    // `/etc`, which is not the image's. The copies are held to each image itself
    // by tests/release/images.test.mjs.
    let repos = dir.join("image/etc/yum.repos.d");
    fs::create_dir_all(&repos).expect("the image's repository directory");
    for entry in
        fs::read_dir(repo_root().join(format!("tests/fixtures/manylinux2014_{arch}-yum.repos.d")))
            .expect("the image's repository files are checked in")
    {
        let entry = entry.expect("a repository file");
        fs::copy(entry.path(), repos.join(entry.file_name()))
            .expect("the repository file is copied");
    }
    executable(
        &dir.join("container-bin/sed"),
        format!(
            "{}args=()\nrepos=0\nfor arg in \"$@\"; do\n  case \"$arg\" in\n\
             /etc/yum.repos.d/*) repos=1 ;;\n  *) args+=(\"$arg\") ;;\n  esac\ndone\n\
             [ \"$repos\" = 0 ] || args+=('{}'/*.repo)\nexec '{}' \"${{args[@]}}\"\n",
            record("sed"),
            repos.display(),
            which("sed").display()
        ),
    );
    // The script pipes the pinned checksum into `sha256sum -c -` under
    // pipefail, so a stand-in that exits without reading it can kill the `echo`
    // with SIGPIPE and fail a step no test asked to fail. This one drains its
    // stdin through the host's `cat` before anything else, even when it is the
    // call that fails.
    let cat = which("cat");
    executable(
        &dir.join("container-bin/sha256sum"),
        record("sha256sum").replacen('\n', &format!("\n'{}' > /dev/null\n", cat.display()), 1),
    );
    // What `curl -o` downloads is the installer the script then runs, so this
    // one also leaves a recording `rustup-init` where it was asked to write.
    let chmod = which("chmod");
    let chmod = chmod.display();
    executable(
        &dir.join("container-bin/curl"),
        format!(
            "{}while [ $# -gt 0 ]; do [ \"$1\" != -o ] || out=\"$2\"; shift; done\n\
             read -r -d '' stub <<'STUB' || true\n{}\nSTUB\n\
             printf '%s\\n' \"$stub\" > \"$out\"\n'{chmod}' +x \"$out\"\n",
            record("curl"),
            record("rustup-init").trim_end()
        ),
    );
    executable(
        &dir.join("bin/docker"),
        format!(
            "#!{bash}\nprintf '%s\\n' \"$@\" > '{docker_log}'\nenvs=()\n\
             while [ $# -gt 0 ]; do\n  case \"$1\" in\n\
             -e) envs+=(\"$2\"); shift 2 ;;\n\
             -v) [[ \"$2\" != *:/io:ro ]] || mount=\"${{2%%:*}}\"; shift 2 ;;\n\
             -c) script=\"$2\"; shift 2 ;;\n\
             *) shift ;;\n  esac\ndone\ncd \"$mount\"\n\
             exec env -i HOME='{home}' PATH='{bin}' \"${{envs[@]}}\" '{bash}' -euo pipefail -c \"$script\"\n",
            docker_log = dir.join("docker.log").display(),
            home = dir.join("home").display(),
            bin = dir.join("container-bin").display(),
        ),
    );
}

fn which(tool: &str) -> PathBuf {
    std::env::split_paths(&std::env::var_os("PATH").expect("the host has a PATH"))
        .map(|candidate| candidate.join(tool))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{tool} is on this host's PATH"))
}

/// Each repository yum would read after the build — every section of the
/// image's repository files that is enabled, which yum takes a section to be
/// unless it says `enabled=0` — as its id, its `baseurl`, and whether it still
/// says `gpgcheck=1`.
fn configured_repositories(dir: &Path) -> Vec<(String, String, bool)> {
    let mut repositories = Vec::new();
    let mut files: Vec<PathBuf> = fs::read_dir(dir.join("image/etc/yum.repos.d"))
        .expect("the image's repository directory")
        .map(|entry| entry.expect("a repository file").path())
        .collect();
    files.sort();
    for file in files {
        let text = fs::read_to_string(&file).expect("a repository file reads");
        let mut section: Option<(String, Option<String>, bool, bool)> = None;
        let mut close = |section: Option<(String, Option<String>, bool, bool)>| {
            if let Some((id, baseurl, enabled, gpgcheck)) = section {
                if enabled {
                    repositories.push((
                        id.clone(),
                        baseurl.unwrap_or_else(|| panic!("{id} names a baseurl")),
                        gpgcheck,
                    ));
                }
            }
        };
        for line in text.lines().map(str::trim) {
            if let Some(id) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                close(section.take());
                section = Some((id.to_string(), None, true, false));
            } else if let Some((_, baseurl, enabled, gpgcheck)) = section.as_mut() {
                match line.split_once('=') {
                    Some(("baseurl", value)) => *baseurl = Some(value.to_string()),
                    Some(("enabled", value)) => *enabled = value != "0",
                    Some(("gpgcheck", value)) => *gpgcheck = value == "1",
                    _ => {}
                }
            }
        }
        close(section.take());
    }
    repositories
}

fn container_calls(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("container.log"))
        .expect("the container ran its tools")
        .lines()
        .map(str::to_string)
        .collect()
}

fn host_owner() -> String {
    let id = |flag: &str| {
        let output = Command::new("id").arg(flag).output().expect("id runs");
        String::from_utf8(output.stdout)
            .expect("id prints text")
            .trim()
            .to_string()
    };
    format!("{}:{}", id("-u"), id("-g"))
}

fn run(dir: &Path, path: &std::ffi::OsStr, args: &[&str]) -> Output {
    let output = Command::new("just")
        .current_dir(repo_root())
        .arg("wheel-linux")
        .args(args)
        .env("PATH", path)
        .output()
        .expect("just runs");
    logged(output, dir)
}

/// Echoes a run's outcome, so a failing assertion reads beside what produced it.
fn logged(output: Output, dir: &Path) -> Output {
    eprintln!(
        "[{}] exit {:?}\nstdout:\n{}\nstderr:\n{}",
        dir.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn path_with_double(dir: &Path) -> std::ffi::OsString {
    let host = std::env::var_os("PATH").expect("the host has a PATH");
    let mut dirs = vec![dir.join("bin")];
    dirs.extend(std::env::split_paths(&host));
    std::env::join_paths(dirs).expect("the PATH joins")
}

fn out_arg(dir: &Path) -> String {
    dir.join("dist")
        .strip_prefix(repo_root())
        .expect("the scratch directory is inside the checkout")
        .display()
        .to_string()
}

/// Each Linux target the release builds, with the runner its job runs on — read
/// from the Linux recipes' own plans (`just release-linux plan` and `just
/// release-linux-arm64 plan`).
fn release_linux_legs() -> Vec<(String, String)> {
    let mut legs = Vec::new();
    for job in ["linux", "linux-arm64"] {
        let output = Command::new("node")
            .args(["scripts/release.mjs", job, "plan"])
            .current_dir(repo_root())
            .output()
            .expect("node is on PATH");
        assert!(output.status.success(), "the {job} release plan reads");
        let plan: serde_json::Value = serde_json::from_slice(&output.stdout).expect("a JSON plan");
        let runner = plan["runner"].as_str().expect("a runner").to_owned();
        let targets = plan["targets"].as_array().expect("targets");
        assert!(!targets.is_empty(), "the {job} job builds a Linux target");
        legs.extend(targets.iter().map(|target| {
            (
                target.as_str().expect("a triple").to_owned(),
                runner.clone(),
            )
        }));
    }
    legs
}

/// The one maturin the justfile pins for every release build, which
/// `just release-python-tools` installs for the jobs that run it on the runner.
fn release_maturin_version() -> String {
    let text = fs::read_to_string(repo_root().join("justfile")).expect("the justfile");
    text.lines()
        .find_map(|line| line.strip_prefix("maturin-version := \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .expect("the justfile pins maturin-version")
        .to_string()
}

#[test]
fn every_linux_target_the_release_builds_is_handed_to_its_own_manylinux_image() {
    assert_eq!(
        release_linux_legs(),
        [
            ("x86_64-unknown-linux-gnu", "ubuntu-24.04"),
            ("aarch64-unknown-linux-gnu", "ubuntu-24.04-arm"),
        ]
        .map(|(target, runner)| (target.to_string(), runner.to_string())),
        "the release's Linux targets, each on a runner of its own architecture"
    );
    let maturin = release_maturin_version();
    for (target, _) in &release_linux_legs() {
        let arch = target.split('-').next().expect("a triple names its arch");
        let (_scratch, dir) = scratch(target);
        container_double_for(&dir, None, arch);
        let out = out_arg(&dir);
        let output = run(&dir, &path_with_double(&dir), &[target, &out]);
        assert!(output.status.success(), "{target}: the build succeeds");
        let invocation = fs::read_to_string(dir.join("docker.log")).expect("docker was run");
        // Each image on its own architecture's platform, which the release's
        // runner for that target is natively.
        let platform = match arch {
            "x86_64" => "linux/amd64",
            "aarch64" => "linux/arm64",
            other => panic!("{target}: no platform is expected for {other}"),
        };
        let args: Vec<&str> = invocation.lines().collect();
        for expected in [
            platform,
            &format!("quay.io/pypa/manylinux2014_{arch}")[..],
            &format!("MATURIN_VERSION={maturin}")[..],
            &format!("CHANNEL={}", channel())[..],
            "RUSTFLAGS=-D warnings",
        ] {
            assert!(
                args.contains(&expected),
                "{target}: docker got {expected}; it got {args:?}"
            );
        }
        // jemalloc's build script stops on an archive that is not there. `/io` is
        // the checkout, as the container mounts it.
        let archive = args
            .iter()
            .find_map(|arg| arg.strip_prefix("JEMALLOC_OVERRIDE=/io/"))
            .unwrap_or_else(|| panic!("{target}: no jemalloc archive is named: {args:?}"));
        assert_eq!(
            fs::read(repo_root().join(archive)).expect("the archive is checked in"),
            b"!<arch>\n",
            "{target}: the archive is empty"
        );
        let calls = container_calls(&dir);
        let cargo_target = format!("target/wheel-{target}");
        for expected in [
            // What v0.16.0's image lacked: OpenSSL's vendored `Configure` stops
            // on `Can't locate IPC/Cmd.pm` without it.
            "yum install -y -q perl-IPC-Cmd perl-Time-Piece".to_string(),
            "rustup-init -y -q --profile minimal --default-toolchain none".to_string(),
            format!("python3.12 -m pip install -q maturin=={maturin}"),
            // `bundled-ui`: the binary every prebuilt distribution ships embeds
            // the browser view, and refuses to build without it (build.rs).
            format!(
                "python3.12 -m maturin build --release --locked --features bundled-ui \
                 --target {target} --compatibility manylinux2014 --out {out}"
            ),
            format!("chown -R {} {cargo_target} {out}", host_owner()),
        ] {
            assert!(
                calls.contains(&expected),
                "{target}: the container ran `{expected}`; it ran {calls:?}"
            );
        }
        // vault.centos.org refused the repositories' metadata, so every
        // repository yum reads — the SCLo one the image installs its compilers
        // from included — is kernel.org's copy of the same 7.9.2009 tree,
        // still signature-checked, and set before yum installs anything. The
        // aarch64 image reads the vault's `altarch` tree, which kernel.org
        // mirrors under the same name.
        let mirror = match arch {
            "x86_64" => "https://archive.kernel.org/centos-vault/7.9.2009/",
            _ => "https://archive.kernel.org/centos-vault/altarch/7.9.2009/",
        };
        assert_eq!(
            configured_repositories(&dir),
            [
                ("base", "os/$basearch/"),
                ("updates", "updates/$basearch/"),
                ("extras", "extras/$basearch/"),
                ("centos-sclo-rh", "sclo/$basearch/rh/"),
            ]
            .map(|(id, path)| (id.to_string(), format!("{mirror}{path}"), true)),
            "{target}: the repositories yum reads"
        );
        let sed = calls
            .iter()
            .position(|call| call.starts_with("sed "))
            .unwrap_or_else(|| {
                panic!("{target}: the repositories were rewritten; it ran {calls:?}")
            });
        let yum = calls
            .iter()
            .position(|call| call.starts_with("yum install"))
            .expect("yum ran");
        assert!(sed < yum, "{target}: the mirror is set before yum installs");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains(&format!("built the {target} wheel")),
            "{target}: success names the wheel it built"
        );
    }
}

#[test]
fn a_container_step_that_fails_is_named_with_its_action_and_its_files_are_still_handed_back() {
    let rustup =
        "check that static.rust-lang.org serves rustup 1.29.1 for x86_64-unknown-linux-gnu \
                  with the SHA-256 this script pins";
    let toolchain = format!(
        "check that {}, rust-toolchain.toml's channel, is a published release",
        channel()
    );
    for (fail_at, step, action) in [
        (
            "sed",
            "pointing yum at the CentOS 7 vault mirror",
            "check that the image still names vault.centos.org in /etc/yum.repos.d",
        ),
        (
            "yum",
            "installing OpenSSL's Perl prerequisites with yum",
            "check that https://archive.kernel.org/centos-vault/ serves the os, updates, \
             extras and sclo/<arch>/rh repositories for 7.9.2009 (under altarch/ for aarch64)",
        ),
        ("curl", "installing rustup 1.29.1", rustup),
        ("sha256sum", "installing rustup 1.29.1", rustup),
        ("chmod", "installing rustup 1.29.1", rustup),
        ("rustup-init", "installing rustup 1.29.1", rustup),
        ("rustup toolchain install", "installing Rust", &toolchain),
        ("python3.12 -m pip", "installing maturin", "check that PyPI serves maturin"),
        (
            "python3.12 -m maturin",
            "compiling the wheel",
            "fix the compile error above; 'just wheel-linux x86_64-unknown-linux-gnu' reproduces it",
        ),
    ] {
        let (_scratch, dir) = scratch("failed-step");
        container_double(&dir, Some(fail_at));
        let out = out_arg(&dir);
        let output = run(
            &dir,
            &path_with_double(&dir),
            &["x86_64-unknown-linux-gnu", &out],
        );
        assert_eq!(output.status.code(), Some(1), "{fail_at}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(&format!("the build stopped {step}")), "{stderr}");
        assert!(stderr.contains(&format!("ACTION: {action}")), "{stderr}");
        let calls = container_calls(&dir);
        assert!(
            calls.last().is_some_and(|call| call.starts_with("chown -R ")),
            "{fail_at}: the files are handed back after the failure; the container ran {calls:?}"
        );
    }
}

#[test]
fn a_hand_back_that_fails_fails_a_build_that_compiled() {
    let (_scratch, dir) = scratch("failed-hand-back");
    container_double(&dir, Some("chown"));
    let out = out_arg(&dir);
    let output = run(
        &dir,
        &path_with_double(&dir),
        &["x86_64-unknown-linux-gnu", &out],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("could not return target/wheel-x86_64-unknown-linux-gnu"),
        "{stderr}"
    );
    assert!(stderr.contains("ACTION: chown -R "), "{stderr}");
    assert!(!stderr.contains("the build stopped"), "{stderr}");
}

/// The acceptance this module exists for: a pull request builds the release's
/// Linux wheel through the one definition the release uses, on its runner.
#[test]
fn the_pull_request_check_builds_the_release_x86_64_linux_leg_through_the_recipe() {
    // Linux arm64 is left out of pull-request CI by the user's decision, so the
    // pull request builds the release's x86_64 Linux leg alone; release.yml's
    // `build-linux-arm64` job builds the arm64 one on every release.
    let x86_64: Vec<(String, String)> = release_linux_legs()
        .into_iter()
        .filter(|(target, _)| target == "x86_64-unknown-linux-gnu")
        .collect();
    assert_eq!(
        x86_64,
        vec![(
            "x86_64-unknown-linux-gnu".to_owned(),
            "ubuntu-24.04".to_owned()
        )],
        "release.yml builds one x86_64 Linux wheel leg, on ubuntu-24.04"
    );
    // `test-linux` runs on the release's runner and reaches the wheel through
    // its recipe's `wheel-smoke` target (scripts/ci-job.sh).
    let block = job_block("ci.yml", "test-linux");
    assert!(
        block.contains("runs-on: ubuntu-24.04"),
        "ci.yml's test-linux runs on the release's x86_64 runner:\n{block}"
    );
    assert!(
        block.contains("run: just ci-test-linux"),
        "ci.yml's test-linux runs its recipe:\n{block}"
    );
    let job = fs::read_to_string(repo_root().join("scripts/ci-job.sh")).expect("ci-job.sh");
    let affected = job
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("targets=\"$targets,wheel"))
        .expect("test-linux's affected tier adds its wheel to the targets both tiers run");
    assert!(
        affected
            .split([',', '"'])
            .any(|target| target == "wheel-smoke"),
        "test-linux's affected tier builds the wheel: {affected}"
    );
    // What the leg built is installed and smoke-tested, from the directory it
    // built into.
    let justfile = fs::read_to_string(repo_root().join("justfile")).expect("the justfile");
    let recipe = justfile
        .split("\n_crate-wheel-smoke:\n")
        .nth(1)
        .and_then(|rest| rest.split("\n\n").next())
        .expect("the justfile's _crate-wheel-smoke recipe");
    let built = recipe
        .find("just wheel-linux x86_64-unknown-linux-gnu .tools/wheel-smoke")
        .expect("the wheel is built through the recipe");
    let installed = recipe
        .find("pip install --quiet --no-index .tools/wheel-smoke/*.whl")
        .expect("the wheel-smoke installs the wheel it built, and only that");
    let smoked = recipe
        .find("bash scripts/smoke-published.sh")
        .expect("the wheel-smoke smoke-tests the installed binary");
    assert!(
        built < installed && installed < smoked,
        "the wheel-smoke builds, then installs, then smoke-tests"
    );
    // rust-cache saves `target` and walks every directory in it as cargo
    // output: the virtualenv the smoke installed into made each save error.
    // Only the removal of where it used to build may name `target/`.
    let in_target: Vec<_> = recipe
        .lines()
        .filter(|line| line.contains("target/") && !line.trim_start().starts_with("@rm -rf"))
        .collect();
    assert!(
        in_target.is_empty(),
        "the wheel-smoke writes under target/, which rust-cache saves: {in_target:?}"
    );
    assert!(
        recipe.contains("--expect-version"),
        "the smoke test holds the installed binary to this tree's version"
    );
    // The release reaches the same script through its own recipes' build phase.
    let release = job_block("release.yml", "build-linux");
    assert!(
        release.contains("run: just release-linux build"),
        "release.yml's build-linux job builds through its recipe"
    );
    let release_arm64 = job_block("release.yml", "build-linux-arm64");
    assert!(
        release_arm64.contains("run: just release-linux-arm64 build"),
        "release.yml's build-linux-arm64 job builds through its recipe"
    );
    let phase = fs::read_to_string(repo_root().join("scripts/release.mjs")).expect("release.mjs");
    assert!(
        phase.contains("\"wheel-linux\""),
        "the release's Linux build phase compiles through `just wheel-linux`"
    );
    // Both release jobs build the browser view before the wheel; in the pull
    // request, `dag-ui:build` is a dependency of the wheel-smoke target.
    for (name, block, wheel) in [
        (
            "release.yml build-linux",
            &release,
            "just release-linux build",
        ),
        (
            "release.yml build-linux-arm64",
            &release_arm64,
            "just release-linux-arm64 build",
        ),
    ] {
        let built = block.find("run: just build").expect("the view is built");
        let wheel = block.find(wheel).expect("the wheel is built");
        assert!(
            built < wheel,
            "{name} builds the browser view before the wheel"
        );
    }
}

#[test]
fn an_undefined_target_is_refused_before_docker_is_reached() {
    let (_scratch, dir) = scratch("undefined-target");
    docker_double(&dir, 0);
    let output = run(
        &dir,
        &path_with_double(&dir),
        &["riscv64gc-unknown-linux-gnu"],
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("no manylinux build is defined for riscv64gc-unknown-linux-gnu"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: run 'build-linux-wheel.sh --target"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn an_out_directory_that_leaves_the_checkout_is_refused() {
    let (_scratch, dir) = scratch("escaping-out");
    docker_double(&dir, 0);
    let elsewhere =
        std::env::temp_dir().join(format!("linux-wheel-elsewhere-{}", std::process::id()));
    fs::create_dir_all(&elsewhere).expect("a directory outside the checkout");
    let _elsewhere = Scratch(elsewhere.clone());
    std::os::unix::fs::symlink(&elsewhere, dir.join("dist")).expect("the escaping symlink");
    let absolute = dir.join("dist").display().to_string();
    for (out, says) in [
        (out_arg(&dir), "outside the repository"),
        (absolute, "is absolute"),
    ] {
        let output = script(
            &["--target", "x86_64-unknown-linux-gnu", "--out", &out],
            &dir,
        );
        assert_eq!(output.status.code(), Some(2), "{out}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(says), "{out}: {stderr}");
    }
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn docker_that_cannot_run_the_image_exits_one_naming_it() {
    let (_scratch, dir) = scratch("failed-build");
    docker_double(&dir, 101);
    let output = run(&dir, &path_with_double(&dir), &["x86_64-unknown-linux-gnu"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "the x86_64-unknown-linux-gnu wheel did not build in \
             quay.io/pypa/manylinux2014_x86_64 (docker exited 101)"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: follow the ACTION above"),
        "{stderr}"
    );
}

/// `ci-test-linux` runs `wheel-smoke` beside the release journeys, and both
/// build this target into the one `target/wheel-<target>`: two containers
/// compiling there at once replaced the binary maturin was reading.
#[test]
fn two_builds_of_one_target_take_turns_in_its_build_directory() {
    let (_scratch, dir) = scratch("concurrent");
    let spans = dir.join("spans.log");
    executable(
        &dir.join("bin/docker"),
        format!(
            "#!/usr/bin/env bash\necho start >> '{spans}'\nsleep 2\necho end >> '{spans}'\n",
            spans = spans.display()
        ),
    );
    let path = path_with_double(&dir);
    let rel = out_arg(&dir);
    let builds: Vec<_> = ["a", "b"]
        .map(|name| {
            Command::new("just")
                .current_dir(repo_root())
                .args([
                    "wheel-linux",
                    "x86_64-unknown-linux-gnu",
                    &format!("{rel}-{name}"),
                ])
                .env("PATH", &path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("just runs")
        })
        .into_iter()
        .map(|child| logged(child.wait_with_output().expect("the build exits"), &dir))
        .collect();
    for output in &builds {
        assert!(output.status.success(), "each build succeeds");
    }
    assert_eq!(
        fs::read_to_string(&spans)
            .expect("docker ran")
            .lines()
            .collect::<Vec<_>>(),
        ["start", "end", "start", "end"],
        "the second container starts only once the first has exited"
    );
}

#[test]
fn a_host_without_docker_is_told_to_install_it() {
    let (_scratch, dir) = scratch("no-docker");
    let bin = dir.join("bin");
    for tool in [
        "just", "bash", "awk", "dirname", "realpath", "sed", "id", "mkdir",
    ] {
        std::os::unix::fs::symlink(which(tool), bin.join(tool)).expect("the tool is linked");
    }
    let output = run(&dir, bin.as_os_str(), &["x86_64-unknown-linux-gnu"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("docker not found"), "{stderr}");
    assert!(
        stderr.contains("ACTION: install Docker, then re-run"),
        "{stderr}"
    );
}

fn script(args: &[&str], dir: &Path) -> Output {
    let output = Command::new("bash")
        .current_dir(repo_root())
        .arg("scripts/build-linux-wheel.sh")
        .args(args)
        .env("PATH", path_with_double(dir))
        .output()
        .expect("the script runs");
    logged(output, dir)
}

#[test]
fn a_malformed_invocation_is_refused_with_the_usage() {
    let (_scratch, dir) = scratch("malformed");
    docker_double(&dir, 0);
    for (args, says) in [
        (&["--target"][..], "--target needs a value"),
        (
            &["--target", "x86_64-unknown-linux-gnu", "--out"][..],
            "--out needs a value",
        ),
        (&["--bogus"][..], "unknown argument: --bogus"),
        (&[][..], "--target is required"),
    ] {
        let output = script(args, &dir);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(says), "{args:?}: {stderr}");
        assert!(
            stderr.contains("ACTION: run 'build-linux-wheel.sh --target"),
            "{stderr}"
        );
    }
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

/// A copy of the script at the root of a scratch checkout of its own, whose
/// `rust-toolchain.toml` pins `channel` and whose browser view is built: the
/// script reads the checkout it sits in, so this is how a checkout other than
/// this one is put in front of it.
fn checkout_with_channel(dir: &Path, channel: &str) -> PathBuf {
    let checkout = dir.join("checkout");
    fs::create_dir_all(checkout.join("scripts")).expect("the scratch checkout");
    fs::create_dir_all(checkout.join("apps/dag-ui/dist")).expect("the view's directory");
    fs::write(
        checkout.join("apps/dag-ui/dist/index.html"),
        "<!doctype html>",
    )
    .expect("the view's index");
    fs::copy(
        repo_root().join("scripts/build-linux-wheel.sh"),
        checkout.join("scripts/build-linux-wheel.sh"),
    )
    .expect("the script is copied");
    fs::write(
        checkout.join("rust-toolchain.toml"),
        format!("[toolchain]\nchannel = \"{channel}\"\n"),
    )
    .expect("the toolchain file is written");
    checkout
}

fn script_in(checkout: &Path, dir: &Path) -> Output {
    let output = Command::new("bash")
        .current_dir(checkout)
        .args([
            "scripts/build-linux-wheel.sh",
            "--target",
            "x86_64-unknown-linux-gnu",
        ])
        .env("PATH", path_with_double(dir))
        .output()
        .expect("the script runs");
    logged(output, dir)
}

#[test]
fn a_checkout_whose_browser_view_is_not_built_is_told_to_build_it() {
    let (_scratch, dir) = scratch("unbuilt-view");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());
    fs::remove_dir_all(checkout.join("apps/dag-ui/dist")).expect("the view is removed");
    let output = script_in(&checkout, &dir);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("the browser view is not built at"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: run 'just build', then re-run"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn a_toolchain_channel_that_is_not_one_exact_release_is_refused() {
    let (_scratch, dir) = scratch("inexact-channel");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, "stable");
    let output = script_in(&checkout, &dir);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("rust-toolchain.toml's channel is 'stable', not one exact release"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: restore its single [toolchain] channel"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn a_missing_toolchain_file_is_named() {
    let (_scratch, dir) = scratch("missing-toolchain");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());
    fs::remove_file(checkout.join("rust-toolchain.toml")).expect("the toolchain file is removed");
    let output = script_in(&checkout, &dir);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("cannot read"), "{stderr}");
    assert!(
        stderr.contains("ACTION: restore rust-toolchain.toml at the repository root"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn a_build_directory_that_cannot_be_created_is_named() {
    let (_scratch, dir) = scratch("uncreatable");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());
    fs::write(checkout.join("target"), "").expect("the obstructing file");
    let output = script_in(&checkout, &dir);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("could not create"), "{stderr}");
    assert!(
        stderr.contains("target/wheel-x86_64-unknown-linux-gnu"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: remove whatever file stands on either path"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn the_image_keeps_its_toolchain_and_crates_in_the_checkout_for_the_next_build() {
    let (_scratch, dir) = scratch("container-home");
    container_double(&dir, None);
    let checkout = checkout_with_channel(&dir, &channel());
    let checkout = checkout
        .canonicalize()
        .expect("the scratch checkout resolves");
    let output = script_in(&checkout, &dir);
    assert!(output.status.success(), "the build succeeds");
    let kept = checkout.join(".tools/wheel-container-x86_64-unknown-linux-gnu");
    let invocation = fs::read_to_string(dir.join("docker.log")).expect("docker was run");
    let args: Vec<&str> = invocation.lines().collect();
    // Where the image's root keeps them, so the compiler sees the paths a fresh
    // container gives it.
    for (host, image) in [("cargo", "/root/.cargo"), ("rustup", "/root/.rustup")] {
        let mount = format!("{}:{image}", kept.join(host).display());
        assert!(
            args.windows(2).any(|pair| pair == ["-v", &mount[..]]),
            "docker mounts {mount}; it got {args:?}"
        );
        assert!(
            kept.join(host).is_dir(),
            "{host} is created before the container runs"
        );
    }
    let home = dir.join("home");
    let hand_back = format!(
        "chown -R {} {} {}",
        host_owner(),
        home.join(".cargo").display(),
        home.join(".rustup").display()
    );
    assert!(
        container_calls(&dir).contains(&hand_back),
        "the kept directories are handed back: `{hand_back}`; it ran {:?}",
        container_calls(&dir)
    );
}

#[test]
fn a_toolchain_directory_that_cannot_be_created_is_named() {
    let (_scratch, dir) = scratch("uncreatable-home");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());
    fs::write(checkout.join(".tools"), "").expect("the obstructing file");
    let output = script_in(&checkout, &dir);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("could not create")
            && stderr.contains(".tools/wheel-container-x86_64-unknown-linux-gnu"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: remove whatever file stands on that path"),
        "{stderr}"
    );
    assert!(!dir.join("docker.log").exists(), "docker was not run");
}

#[test]
fn a_kept_toolchain_that_cannot_be_handed_back_fails_a_build_that_compiled() {
    let (_scratch, dir) = scratch("failed-toolchain-hand-back");
    let kept = format!(
        "chown -R {} {}",
        host_owner(),
        dir.join("home/.cargo").display()
    );
    container_double(&dir, Some(&kept));
    let out = out_arg(&dir);
    let output = run(
        &dir,
        &path_with_double(&dir),
        &["x86_64-unknown-linux-gnu", &out],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("could not return target/wheel-x86_64-unknown-linux-gnu"),
        "the build's own files were handed back: {stderr}"
    );
    assert!(
        stderr.contains(".tools/wheel-container-x86_64-unknown-linux-gnu")
            && stderr.contains("could not return"),
        "{stderr}"
    );
    assert!(
        stderr.contains("ACTION: chown -R ")
            && stderr.contains("or remove it, before building here again"),
        "{stderr}"
    );
    assert!(!stderr.contains("the build stopped"), "{stderr}");
}

/// The script in `checkout`, as [`script_in`] runs it, with
/// `WHEEL_BUILD_CPU_SHARES` set to `shares` or, given none, unset whatever the
/// suite's own environment holds (test-linux exports it to every tier).
fn script_with_shares(checkout: &Path, dir: &Path, shares: Option<&str>) -> Output {
    let mut command = Command::new("bash");
    command
        .current_dir(checkout)
        .args([
            "scripts/build-linux-wheel.sh",
            "--target",
            "x86_64-unknown-linux-gnu",
        ])
        .env("PATH", path_with_double(dir));
    match shares {
        Some(shares) => command.env("WHEEL_BUILD_CPU_SHARES", shares),
        None => command.env_remove("WHEEL_BUILD_CPU_SHARES"),
    };
    logged(command.output().expect("the script runs"), dir)
}

#[test]
fn a_cpu_weight_reaches_the_container_and_its_absence_leaves_dockers_default() {
    let (_scratch, dir) = scratch("cpu-shares");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());

    let output = script_with_shares(&checkout, &dir, Some("8192"));
    assert!(output.status.success(), "the build succeeds");
    let invocation = fs::read_to_string(dir.join("docker.log")).expect("docker was run");
    let args: Vec<&str> = invocation.lines().collect();
    assert!(
        args.windows(2).any(|pair| pair == ["--cpu-shares", "8192"]),
        "docker is given the weight; it got {args:?}"
    );
    // Where the caller's cgroup sits decides whether the weight competes with
    // the work beside the build, so its one success line names it.
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains(
            "built the x86_64-unknown-linux-gnu wheel into dist/ at --cpu-shares 8192, beside a caller in cgroup "
        ),
        "{stdout}"
    );

    fs::remove_file(dir.join("docker.log")).expect("the first call's record");
    let output = script_with_shares(&checkout, &dir, None);
    assert!(output.status.success(), "the build succeeds");
    let invocation = fs::read_to_string(dir.join("docker.log")).expect("docker was run");
    assert!(
        !invocation.lines().any(|arg| arg == "--cpu-shares"),
        "an unset weight reaches docker: {invocation}"
    );
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line == "built the x86_64-unknown-linux-gnu wheel into dist/"),
        "an unset weight is logged"
    );
}

#[test]
fn a_cpu_weight_docker_would_refuse_is_refused_before_docker_is_reached() {
    let (_scratch, dir) = scratch("bad-cpu-shares");
    docker_double(&dir, 0);
    let checkout = checkout_with_channel(&dir, &channel());
    for shares in ["", "1", "262145", "4k", "08192", "-5"] {
        let output = script_with_shares(&checkout, &dir, Some(shares));
        assert_eq!(output.status.code(), Some(2), "{shares:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!(
                "WHEEL_BUILD_CPU_SHARES is '{shares}', not an integer from 2 to 262144"
            )),
            "{shares:?}: {stderr}"
        );
        assert!(
            stderr.contains("ACTION: run 'build-linux-wheel.sh --target"),
            "{stderr}"
        );
        assert!(!dir.join("docker.log").exists(), "docker was not run");
    }
    for shares in ["2", "262144"] {
        let output = script_with_shares(&checkout, &dir, Some(shares));
        assert!(output.status.success(), "{shares} is in Docker's range");
    }
}
