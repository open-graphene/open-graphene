"""Fails when the source of the pure part uses the system clock, sleeping, threads, sockets, a
runtime, OS randomness or global mutable state.

The pure part is what a chain's API compiles with the `session` feature off: the chain API's
source minus the modules gated behind `session` (or `test`), the bindings, graphene-core,
graphene-primitives and graphene-fc minus its modules gated behind `signing`. A module counts as
gated only when its `mod` line is preceded by such a `#[cfg(...)]` line; the check reads those
lines itself, so moving a gate shows up here.

It is a textual check, so it can be fooled: see the README of graphene-chain-api ("How the rule is
kept") for how, and keep its list of forbidden words in step with that README.

Usage: python3 check_pure_source.py <open-graphene-packages/rust>
"""

import pathlib
import re
import sys

FORBIDDEN = {
    "the system clock": r"\bSystemTime\b|\bInstant::now\b|\btime::Instant\b|\bUNIX_EPOCH\b|\bnow_utc\b|\bUtc::now\b|\bLocal::now\b|Date::now",
    "sleeping or threads": r"\bthread::|\bstd::thread\b|\bsleep\b|\bspawn\b",
    "sockets or a runtime": r"\bstd::net\b|\bTcpStream\b|\bTcpListener\b|\bUdpSocket\b|\btokio\b|\btungstenite\b|\breqwest\b|\bhyper\b",
    "OS randomness": r"\bgetrandom\b|\brand::|\bOsRng\b|\bthread_rng\b",
    "global mutable state": r"\bstatic\s+mut\b|\bOnceLock\b|\bOnceCell\b|\bLazyLock\b|\blazy_static\b|\bthread_local!|\bMutex\b|\bRwLock\b|\bAtomic[A-Z]\w*\b",
    "the environment or files": r"\bstd::env\b|\bstd::fs\b|\bstd::process\b",
}

# A module behind one of these is not part of the pure build.
IMPURE_GATES = re.compile(
    r'#\[cfg\((feature = "session"|feature = "signing"|test|all\(test[^)]*\))\)\]'
)
MOD_LINE = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?mod\s+(\w+)\s*;")
# Test modules sit at the end of a file; everything from their gate on is test code.
TEST_MODULE_START = re.compile(r"^#\[cfg\((test|all\(test[^)]*\))\)\]\s*$")


def module_files(source_dir: pathlib.Path, root_file: pathlib.Path) -> list[pathlib.Path]:
    """The files the pure build compiles, following `mod` lines from `root_file`."""
    files = [root_file]
    lines = root_file.read_text().splitlines()

    for index, line in enumerate(lines):
        declared = MOD_LINE.match(line)
        if not declared:
            continue

        previous_line = lines[index - 1].strip() if index > 0 else ""
        if IMPURE_GATES.fullmatch(previous_line):
            continue

        name = declared.group(3)
        own_dir = root_file.parent if root_file.name in ("lib.rs", "mod.rs") else root_file.with_suffix("")
        as_file = own_dir / f"{name}.rs"
        as_dir = own_dir / name / "mod.rs"
        module_root = as_file if as_file.exists() else as_dir
        if not module_root.exists():
            raise SystemExit(f"{root_file}: cannot find module {name}")
        files.extend(module_files(source_dir, module_root))

    return files


def code_without_tests_and_comments(path: pathlib.Path) -> list[tuple[int, str]]:
    kept = []
    for number, line in enumerate(path.read_text().splitlines(), start=1):
        if TEST_MODULE_START.match(line):
            break
        code = line.split("//", 1)[0]
        kept.append((number, code))
    return kept


def main() -> None:
    rust_dir = pathlib.Path(sys.argv[1])
    roots = [
        rust_dir / "graphene-chain-api/src/lib.rs",
        rust_dir / "graphene-core/src/lib.rs",
        rust_dir / "graphene-primitives/src/lib.rs",
        rust_dir / "graphene-fc/src/lib.rs",
    ]
    roots += sorted(rust_dir.glob("graphene-chain-*/graphene-chain-*-bindings/src/lib.rs"))

    files = []
    for root in roots:
        files.extend(module_files(root.parent, root))

    findings = []
    for path in sorted(set(files)):
        for number, code in code_without_tests_and_comments(path):
            for what, pattern in FORBIDDEN.items():
                if re.search(pattern, code):
                    findings.append(f"{path.relative_to(rust_dir)}:{number}: {what}: {code.strip()}")

    if findings:
        print("The pure part uses what it must not:", file=sys.stderr)
        print("\n".join(findings), file=sys.stderr)
        raise SystemExit(1)

    print(f"pure source is clean: {len(set(files))} files checked")


if __name__ == "__main__":
    main()
