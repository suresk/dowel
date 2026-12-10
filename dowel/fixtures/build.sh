#!/bin/sh
# Rebuilds every test fixture: the objects in obj/ and binutils' view of them in
# oracle/. The tests read only the committed results, so `cargo test` never needs
# this script or Docker; run it after changing a source in src/.
#
# Everything is built in a linux/amd64 container (the Dockerfile here), in /src,
# so no path or name from the machine that ran it ends up in a fixture.
set -eu
cd "$(dirname "$0")"
image=dowel-tools:1
docker build --quiet --platform linux/amd64 -t "$image" . >/dev/null
docker run --rm --platform linux/amd64 --network none \
    --user "$(id -u):$(id -g)" -v "$PWD":/src -w /src "$image" sh inside.sh
