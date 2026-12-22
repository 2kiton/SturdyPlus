#!/bin/bash
# Runs a cargo command inside the Windows 11 virtual machine in Parallels, on
# this project, to build and test the Windows version without leaving the Mac.
#
#     scripts/vm_cargo.sh test          # run the tests on Windows
#     scripts/vm_cargo.sh build         # build the Windows program
#     scripts/vm_cargo.sh run           # build it and start it
#
# The VM sees your Mac's home folder as drive Z:, so it reads this project
# straight from the Mac. What it builds goes in C:\sturdy-target inside the
# VM, as building on a shared folder is slow.
#
# Needs: the VM running, with Parallels Tools, Rust (rustup.rs) and
# Microsoft's C++ build tools installed in it. The VM's name can be changed
# with STURDY_VM.

set -euo pipefail

VM="${STURDY_VM:-Windows 11}"

# Run from the project folder, wherever this script was started from.
cd "$(dirname "$0")/.."

# The project's path as Windows sees it: the part after the home folder, on
# drive Z:, with backslashes.
case "$PWD/" in
    "$HOME"/*) ;;
    *) echo "The project must be inside your home folder for the VM to see it." >&2; exit 1 ;;
esac
RELATIVE="${PWD#"$HOME"/}"
WINDOWS_PATH="Z:\\${RELATIVE//\//\\}"

# `--current-user` runs it as your Windows user, so it finds your Rust.
prlctl exec "$VM" --current-user cmd /c \
    "cd /d \"$WINDOWS_PATH\" && set CARGO_TARGET_DIR=C:\\sturdy-target&& %USERPROFILE%\\.cargo\\bin\\cargo.exe $*"
