FROM rust:1-bookworm

ENV DEBIAN_FRONTEND=noninteractive

RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential \
    ca-certificates \
    clang \
    cmake \
    curl \
    gcc-aarch64-linux-gnu \
    gcc-arm-linux-gnueabihf \
    git \
    libdrm-dev \
    libegl-dev \
    libegl1-mesa-dev \
    libgbm-dev \
    libgl1-mesa-dri \
    libgles-dev \
    libgles2-mesa-dev \
    libmpv-dev \
    libsqlite3-dev \
    libssl-dev \
    libturbojpeg0-dev \
    libzstd-dev \
    mesa-common-dev \
    pkg-config \
    && curl -fsSL https://deb.nodesource.com/setup_22.x | bash - \
    && apt-get install -y --no-install-recommends nodejs \
    && rm -rf /var/lib/apt/lists/*

RUN rustup component add clippy rustfmt \
    && rustup target add aarch64-unknown-linux-gnu armv7-unknown-linux-gnueabihf

WORKDIR /workspaces/zephyr
