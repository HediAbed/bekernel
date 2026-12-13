FROM debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

ARG DEBIAN_SNAPSHOT=20261123T000000Z
ARG LLVM_VERSION=22.1.8
ARG LLVM_SHA256=df0e1ecf16caf3489a272a5eea4eec9b0d82878f6477fa309504f918a0006384

ENV DEBIAN_FRONTEND=noninteractive

RUN rm -f /etc/apt/sources.list.d/debian.sources /etc/apt/sources.list \
 && printf '%s\n' \
      "deb [check-valid-until=no] http://snapshot.debian.org/archive/debian/${DEBIAN_SNAPSHOT}/ trixie main" \
      "deb [check-valid-until=no] http://snapshot.debian.org/archive/debian-security/${DEBIAN_SNAPSHOT}/ trixie-security main" \
      > /etc/apt/sources.list.d/snapshot.list \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      bc bison bzip2 ca-certificates cmake curl e2fsprogs file flex g++ gawk gcc git gzip \
      libelf-dev libssl-dev m4 make ninja-build patch perl pkg-config python3 tar xz-utils zstd \
 && rm -rf /var/lib/apt/lists/*

RUN curl -fL --retry 3 -o /tmp/llvm.tar.xz \
      "https://github.com/llvm/llvm-project/releases/download/llvmorg-${LLVM_VERSION}/LLVM-${LLVM_VERSION}-Linux-X64.tar.xz" \
 && echo "${LLVM_SHA256}  /tmp/llvm.tar.xz" | sha256sum -c - \
 && mkdir -p /opt/llvm \
 && tar -xJf /tmp/llvm.tar.xz -C /opt/llvm --strip-components=1 \
 && rm /tmp/llvm.tar.xz

ENV PATH=/opt/llvm/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
ENV HOME=/work/.home \
    GIT_CONFIG_GLOBAL=/work/.home/gitconfig

WORKDIR /work

ARG RUST_DATE=2026-03-26
ARG RUST_DIST=https://static.rust-lang.org/dist
ARG RUSTC_SHA256=6cd63f6fa9a920a921d71658f43aeefaf683a07bb3131fd8c8f61970d2bd967f
ARG CARGO_SHA256=c5867ee8f73bc68a7d1534d85d4c9eb95614746364077a060504e0bc7229ea3f
ARG RUST_STD_SHA256=dab8ff16edc518149de56957e2763e7c4c0bd57f39e66d92b0fc0608ba4f7c6c
ARG RUST_SRC_SHA256=4608984548ccc44f68ecb32a31c67539f4c6b20a592296221b87911910b5fa3e

RUN set -e; \
    install_component() { \
      name="$1"; sha="$2"; \
      curl -fL --retry 3 -o "/tmp/$name.tar.xz" "${RUST_DIST}/${RUST_DATE}/$name.tar.xz"; \
      echo "$sha  /tmp/$name.tar.xz" | sha256sum -c -; \
      mkdir "/tmp/$name"; \
      tar -xJf "/tmp/$name.tar.xz" -C "/tmp/$name" --strip-components=1; \
      "/tmp/$name/install.sh" --prefix=/opt/rust --disable-ldconfig --without=rust-docs; \
      rm -rf "/tmp/$name" "/tmp/$name.tar.xz"; \
    }; \
    install_component rustc-nightly-x86_64-unknown-linux-gnu "$RUSTC_SHA256"; \
    install_component cargo-nightly-x86_64-unknown-linux-gnu "$CARGO_SHA256"; \
    install_component rust-std-nightly-x86_64-unknown-linux-gnu "$RUST_STD_SHA256"; \
    install_component rust-src-nightly "$RUST_SRC_SHA256"

ENV PATH=/opt/rust/bin:/opt/llvm/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    CARGO_HOME=/work/.home/cargo
