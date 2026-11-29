#!/usr/bin/env bash
# Builds the release package: a binary that runs on Ubuntu 20.04 and newer (needs glibc >= 2.31),
# packed together with the example programs and the licenses into
# dist/gologo-<version>-linux-x86_64.tar.gz (it unpacks to a folder gologo-<version>/).
#
# One-time setup (no sudo needed):
#   cargo install --locked cargo-zigbuild
#   pip install ziglang          # provides `zig` (a venv is fine; put `zig` on your PATH)
# (Python 3 is also used, to collect the licenses of the libraries.)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

# Rust puts source file paths into panic messages. Replace this machine's folder names (home
# folder, user name, project folder) so they don't end up inside the executable you hand out.
# (Of overlapping prefixes the last one wins, so the most specific come last.)
cargo_home=$(cd "${CARGO_HOME:-$HOME/.cargo}" && pwd -P)
export RUSTFLAGS="${RUSTFLAGS:-} \
  --remap-path-prefix=$(cd ~ && pwd -P)=/home/user \
  --remap-path-prefix=$cargo_home=/cargo \
  --remap-path-prefix=$(pwd -P)=/gologo"

cargo zigbuild --release --target x86_64-unknown-linux-gnu.2.31 -p gologo

bin=target/x86_64-unknown-linux-gnu/release/gologo
glibc=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
echo "built $bin ($(du -h "$bin" | cut -f1)); needs glibc up to ${glibc#GLIBC_}"

# a last look: nothing personal inside?
if strings -a "$bin" | grep -qF -e "$(cd ~ && pwd -P)" -e "${USER:-no-such-user}"; then
  echo "WARNING: the executable still contains this machine's home folder or user name" >&2
fi

# The package: the program, the examples (the app's Open dialog finds them next to it) and licenses.
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
name="gologo-$version"
rm -rf "dist/$name" "dist/$name-linux-x86_64.tar.gz"
mkdir -p "dist/$name"
cp "$bin" "dist/$name/gologo"
cp -r animation-examples "dist/$name/animation-examples"
cp LICENSE "dist/$name/LICENSE"
python3 -I tools/third_party_licenses.py "dist/$name/THIRD-PARTY-LICENSES.txt"

# (--owner/--group: don't record this machine's user name in the archive)
tar -C dist --owner=0 --group=0 --numeric-owner -czf "dist/$name-linux-x86_64.tar.gz" "$name"
echo "wrote dist/$name-linux-x86_64.tar.gz ($(du -h "dist/$name-linux-x86_64.tar.gz" | cut -f1))"
echo "to try it without unpacking: dist/$name/gologo"
