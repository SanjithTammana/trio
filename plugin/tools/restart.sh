#!/bin/sh
# Stops the sandbox this folder started, rebuilds with the test driver, starts it again.
cd "$(dirname "$0")/.."
powershell -NoProfile -ExecutionPolicy Bypass -File tools/stop.ps1
powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 -Check "$@" && node tools/drive.mjs --ready
