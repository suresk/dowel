# The toolchain that builds the test fixtures and checks dowel's output: GCC, Clang,
# GNU binutils (as, ld, readelf, objdump), musl and LLVM's lld (Chapter 20's
# scoreboard), on x86-64 Debian 12.
# fixtures/build.sh builds this image; nothing else needs it.
#
# The packages come from snapshot.debian.org at a fixed time, so a rebuild installs
# the same versions (GCC 12.2.0-14+deb12u1, Clang 14.0.6-12, binutils 2.40-2,
# musl 1.2.3-1) that made the committed fixtures. Snapshots never expire, hence
# check-valid-until=no.
FROM --platform=linux/amd64 debian:bookworm@sha256:1d04200c2ece1d4d75a2a6f8e11ebce7d86a2ae28b34bb2c9cbb3ee9f4953e75
ARG SNAPSHOT=20261208T220000Z
RUN rm -f /etc/apt/sources.list.d/debian.sources \
 && archive=http://snapshot.debian.org/archive \
 && { echo "deb [check-valid-until=no] $archive/debian/$SNAPSHOT bookworm main"; \
      echo "deb [check-valid-until=no] $archive/debian/$SNAPSHOT bookworm-updates main"; \
      echo "deb [check-valid-until=no] $archive/debian-security/$SNAPSHOT bookworm-security main"; \
    } > /etc/apt/sources.list \
 && apt-get update \
 && apt-get install -y --no-install-recommends gcc clang binutils musl-tools libc6-dev lld \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
