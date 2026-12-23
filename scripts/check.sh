#!/usr/bin/env bash
# Run the same offline verification gates as the CI `check` job on Linux/macOS.
# Usage: bash scripts/check.sh [--skip-doc] [--skip-tests]
set -euo pipefail

if ! command -v cargo >/dev/null 2>&1; then
    cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
    if [ -x "$cargo_bin/cargo" ]; then
        export PATH="$cargo_bin:$PATH"
    else
        echo "error: cargo not found on PATH; install Rust or add $cargo_bin to PATH" >&2
        exit 1
    fi
fi

skip_doc=0
skip_tests=0
for arg in "$@"; do
    case "$arg" in
        --skip-doc)
            skip_doc=1
            ;;
        --skip-tests)
            skip_tests=1
            ;;
        -h|--help)
            echo "usage: scripts/check.sh [--skip-doc] [--skip-tests]"
            exit 0
            ;;
        *)
            echo "error: unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

run_step() {
    local label="$1"
    shift
    echo "==> $label"
    if "$@"; then
        return 0
    else
        local status=$?
        echo "error: $label failed with exit code $status" >&2
        exit "$status"
    fi
}

run_step "cargo fmt --check" cargo fmt --check
run_step "cargo clippy" cargo clippy --all-targets --locked -- -D warnings

if [ "$skip_doc" -eq 0 ]; then
    previous_rustdocflags="${RUSTDOCFLAGS-}"
    export RUSTDOCFLAGS="-D warnings"
    run_step "cargo doc" cargo doc --no-deps --locked
    if [ -n "$previous_rustdocflags" ]; then
        export RUSTDOCFLAGS="$previous_rustdocflags"
    else
        unset RUSTDOCFLAGS
    fi
fi

if [ "$skip_tests" -eq 0 ]; then
    run_step "cargo test" cargo test --locked
fi

echo "all verification checks passed"
