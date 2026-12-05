#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

case "${1:-}" in
    run) exec cargo run --release --locked ;;
    build) exec cargo build --release --locked ;;
    test) exec cargo test --locked ;;
    package)
        if [ "$#" -gt 2 ] || [ "${2:-aarch64-unknown-linux-gnu}" != aarch64-unknown-linux-gnu ]; then
            printf '%s\n' 'Bud Office packages aarch64-unknown-linux-gnu only.' >&2
            exit 2
        fi
        exec ./scripts/package.sh
        ;;
    *) printf '%s\n' 'Usage: scripts/dev.sh run|build|test|package [aarch64-unknown-linux-gnu]' >&2; exit 2 ;;
esac
