#!/bin/bash
# Builds Trio's programs for Linux inside an old system (glibc 2.28, the oldest a JetBrains IDE still runs on). Built on a new
# one they would ask for a newer system than the IDE does. GitHub runs this; by hand:
#   docker run --rm -v "$PWD:/src" -w /src -e OWNER=$(id -u) quay.io/pypa/manylinux_2_28_x86_64 bash tools/linux.sh x86_64-unknown-linux-gnu
set -euo pipefail
target=$1
dnf install -qy clang-devel >/dev/null
curl -sSf https://sh.rustup.rs | sh -s -- -qy --profile minimal
export PATH="$HOME/.cargo/bin:$PATH"
# No libz of the system's: not every computer has one.
export LIBZ_SYS_STATIC=1
(cd service && cargo build --release --locked --target "$target" --target-dir ../old/service)
(cd hear && cargo build --release --locked --target "$target" --target-dir ../old/hear)
mkdir -p old/programs
cp "old/service/$target/release/trio" "old/hear/$target/release/trio-hear" old/programs/
chown -R "${OWNER:-0}" old
