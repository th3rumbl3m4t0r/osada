#!/bin/bash
# osada desktop's test (Round 28) in a Rocky Linux container: the RPM installed, a file on this
# computer opened in its office (desktop/test_desktop.js). Rocky 9 under Xvfb (X11); Rocky 10 has
# no X server: under a headless weston (EPEL, its libraries from CRB), the app on Wayland.
#   [EXPECT_BASIC=1] desktop/test-desktop.sh <the RPM> [9|10]   (1: the engine has Basic: checked)
set -euo pipefail
RPM=$(realpath "$1"); EL=${2:-9}; HERE=$(cd "$(dirname "$0")" && pwd)
podman run --rm -e EL="$EL" -e EXPECT_BASIC="${EXPECT_BASIC:-}" -e RPM_NAME="$(basename "$RPM")" -v "$(dirname "$RPM"):/rpm:ro,Z" -v "$HERE:/t:ro,Z" \
	docker.io/rockylinux/rockylinux:$EL bash /t/test-desktop-in.sh
