# syntax=docker/dockerfile:1
# Mot Dockerfile cho moi server: binary luon nam o /app/server.

FROM --platform=$BUILDPLATFORM rust:1.96-bookworm@sha256:a339861ae23e9abb272cea45dfafde21760d2ce6577a70f8a926153677902663 AS builder
ARG SERVER
ARG http_proxy
ARG https_proxy
ARG no_proxy
RUN test -n "$SERVER" || (echo "build-arg SERVER bat buoc" && exit 1)
# Builder chay native ($BUILDPLATFORM, khong QEMU) va cross-compile ra x86_64 musl.
# ring (TLS) co ma C. clang cross-compile duoc moi target nhung can header libc cua target:
# musl-dev:amd64 (multiarch) dat header o /usr/include/x86_64-linux-musl, dung duoc ca tren builder arm64.
# Chi can header: link van la rust-lld + crt self-contained cua Rust.
RUN dpkg --add-architecture amd64 \
 && apt-get update \
 && apt-get install -y --no-install-recommends clang musl-dev:amd64 \
 && rm -rf /var/lib/apt/lists/*
ENV CC_x86_64_unknown_linux_musl=clang
ENV CFLAGS_x86_64_unknown_linux_musl="-isystem /usr/include/x86_64-linux-musl"
# Target musl khai trong rust-toolchain.toml (rustup cai toolchain theo file do sau COPY).
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
WORKDIR /src
COPY . .
# target nam trong cache mount -> phai cp binary ra /out trong CUNG lenh RUN.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p "$SERVER" --target x86_64-unknown-linux-musl \
 && mkdir -p /out \
 && cp "target/x86_64-unknown-linux-musl/release/$SERVER" /out/server
# Skill cua server (neu co) nam trong image, khong mount (catalog skills-fs khong chan hard link).
RUN mkdir -p /out/skills && if [ -d "servers/$SERVER/skills" ]; then cp -r "servers/$SERVER/skills/." /out/skills/; fi

FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
COPY --from=builder --chown=1001:1001 /out/server /app/server
COPY --from=builder /out/skills /app/skills
USER 1001:1001
EXPOSE 8000
ENTRYPOINT ["/app/server"]
